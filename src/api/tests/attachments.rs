//! The files of messages over HTTP (A9).

use super::*;

/// An upload with these bytes as its body, and more headers.
fn upload_with(
    uri: &str,
    token: &str,
    headers: &[(&str, &str)],
    body: impl Into<Body>,
) -> axum::http::Request<Body> {
    let mut request = axum::http::Request::builder()
        .method("POST")
        .uri(uri)
        .header(AUTHORIZATION, bearer(token));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.body(body.into()).unwrap()
}

async fn upload(
    svc: &Svc,
    uri: &str,
    token: &str,
    body: impl Into<Body>,
) -> (StatusCode, serde_json::Value) {
    let resp = svc.call(upload_with(uri, token, &[], body)).await.unwrap();
    (resp.status(), json_of_any(resp).await)
}

async fn error_text(svc: &Svc, req: axum::http::Request<Body>) -> (StatusCode, String) {
    error_of(svc.call(req).await.unwrap()).await
}

async fn get_bytes(svc: &Svc, uri: &str, token: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
    let resp = svc.call(request("GET", uri, token, "")).await.unwrap();
    let (parts, body) = resp.into_parts();
    let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    (parts.status, parts.headers, body.to_vec())
}

/// How many rows the tables have that an upload writes to.
async fn written(app: &App) -> (i64, i64) {
    app.db
        .call(|conn| {
            Ok(conn.query_row(
                "SELECT (SELECT COUNT(*) FROM messages), (SELECT COUNT(*) FROM attachments)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .await
        .unwrap()
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 + i / 255) as u8).collect()
}

#[tokio::test]
async fn a_file_is_sent_listed_and_downloaded() {
    let (svc, _, dir) = service_with_settings("files", "", Duration::ZERO);
    let data = pattern(700_000);
    let text = "The logs of the run.\nSee line 40.";
    let mut body = text.as_bytes().to_vec();
    body.extend_from_slice(&data);
    let asked = sent(&svc, "/c/lab?type=request", LAB, "logs, please").await;
    let (status, answer) = upload(
        &svc,
        &format!(
            "/c/lab/attachments?name=run%201.zip&text_bytes={}&to=lab/tester&type=result&reply_to={asked}&ack={asked}",
            text.len()
        ),
        BUILDER,
        body,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");
    let id = answer["id"].as_i64().unwrap();
    let file = answer["attachment"].clone();
    let n = file["id"].as_i64().unwrap();
    let url = format!("/c/lab/attachments/{n}");
    assert_eq!(
        file,
        json!({
            "id": n, "name": "run 1.zip", "size": data.len(), "sha256": sha256_hex(&data),
            "url": url,
        })
    );

    // The message has its fields, its text and its file.
    let page = json_of(
        svc.call(request("GET", "/c/lab/new", LAB, ""))
            .await
            .unwrap(),
    )
    .await;
    let m = &page["messages"][0];
    assert_eq!(
        (&m["id"], &m["text"], &m["to"], &m["type"], &m["reply_to"]),
        (
            &json!(id),
            &json!(text),
            &json!("lab/tester"),
            &json!("result"),
            &json!(asked)
        )
    );
    assert_eq!(m["attachments"], json!([file]));

    let list = json_of(
        svc.call(request("GET", "/c/lab/attachments", LAB, ""))
            .await
            .unwrap(),
    )
    .await;
    let mut listed = file.clone();
    listed["message"] = json!(id);
    listed["from"] = json!("win/builder");
    listed["ts"] = m["ts"].clone();
    assert_eq!(list, json!({ "attachments": [listed], "has_more": false }));

    let (status, headers, got) = get_bytes(&svc, &url, LAB).await;
    assert_eq!(status, StatusCode::OK);
    assert!(got == data);
    for (name, value) in [
        ("content-type", "application/octet-stream"),
        ("content-length", "700000"),
        (
            "content-disposition",
            "attachment; filename=\"run 1.zip\"; filename*=UTF-8''run%201.zip",
        ),
        ("x-content-type-options", "nosniff"),
        ("cache-control", "no-store"),
        ("content-security-policy", "default-src 'none'; sandbox"),
        ("x-wireroost-sha256", &sha256_hex(&data)),
    ] {
        assert_eq!(headers[name], value, "{name}");
    }
    // HEAD has the headers and no body.
    let resp = svc.call(request("HEAD", &url, LAB, "")).await.unwrap();
    assert_eq!(resp.headers()[CONTENT_LENGTH], "700000");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_answers_about_files_are_plain_text_when_asked() {
    let (svc, _, dir) = service_with_settings("files-text", "", Duration::ZERO);
    let uri = "/c/lab/attachments?name=a%22%0Ab.txt&format=text";
    let send = || upload_with(uri, BUILDER, &[("idempotency-key", "k")], "file");
    let sha = sha256_hex(b"file");
    let line = format!("[attachment 1: 4 bytes, sha256={sha}, name=\"a__b.txt\"");
    let (status, _, got) = whole_answer(svc.call(send()).await.unwrap()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        String::from_utf8(got).unwrap(),
        format!("Sent #1 in lab.\n{line}]\n")
    );
    let (status, _, got) = whole_answer(svc.call(send()).await.unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        String::from_utf8(got).unwrap(),
        format!("Already sent as #1 in lab: the same Idempotency-Key, no new message.\n{line}]\n")
    );
    let page = text_answer(&svc, "GET", "/c/lab?format=text", LAB).await;
    assert!(
        page.ends_with(&format!(
            "\n  Attached: a__b.txt\n{line}. To save it: download lab 1]\n"
        )),
        "{page}"
    );
    sent(&svc, "/c/empty", LAB, "x").await;
    let none = text_answer(&svc, "GET", "/c/empty/attachments?format=text", LAB).await;
    assert_eq!(none, "No attachments.\n");
    upload(&svc, "/c/lab/attachments?name=b", BUILDER, "2").await;
    let list = text_answer(&svc, "GET", "/c/lab/attachments?format=text&limit=1", LAB).await;
    let mut lines = list.lines();
    let first = lines.next().unwrap();
    assert!(
        first.starts_with("attachment=2 message=#3 from=win/builder ts=")
            && first.ends_with(&format!(" size=1 sha256={} name=\"b\"", sha256_hex(b"2"))),
        "{first}"
    );
    assert_eq!(
        lines.next(),
        Some("[There are older attachments: attachments lab --before 2]")
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Whoever may not use a chat cannot send a file there, see which files it
/// has, or get one, whether it exists or not; and a file is not found
/// through a chat that is open to them.
#[tokio::test]
async fn files_follow_the_access_to_their_chat() {
    let (svc, app, dir) = service_with_settings("files-access", "", Duration::ZERO);
    let (_, answer) = upload(&svc, "/c/secret/attachments?name=s.bin", LAB, "secret").await;
    let id = answer["attachment"]["id"].as_i64().unwrap();
    upload(&svc, "/c/open/attachments?name=o.bin", LAB, "open").await;
    app.set_participants(&[lab(), scoped("win/builder", BUILDER, &["open"])]);
    let before = written(&app).await;
    for chat in ["secret", "nowhere"] {
        for (method, uri) in [
            ("POST", format!("/c/{chat}/attachments?name=a")),
            ("GET", format!("/c/{chat}/attachments")),
            ("GET", format!("/c/{chat}/attachments/{id}")),
        ] {
            let resp = svc.call(request(method, &uri, BUILDER, "x")).await.unwrap();
            assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{method} {uri}");
            assert_eq!(json_of_any(resp).await, no_access(chat));
        }
    }
    let (status, _, _) = get_bytes(&svc, &format!("/c/open/attachments/{id}"), BUILDER).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(written(&app).await, before);
    // Without a token, or with one nobody has.
    for uri in ["/c/open/attachments", "/c/open/attachments/1"] {
        assert_eq!(
            status_of(&svc, "GET", uri, "nobody").await,
            StatusCode::UNAUTHORIZED
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The access is looked at again when the body has come: it can take a while.
#[tokio::test]
async fn access_taken_away_during_an_upload_counts() {
    let (svc, app, dir) = service_with_settings("files-revoked", "", Duration::ZERO);
    let (body, gate) = slow_body(b"first ", b"second");
    let req = upload_with("/c/lab/attachments?name=a", BUILDER, &[], body);
    let call = {
        let svc = svc.clone();
        tokio::spawn(async move { svc.call(req).await.unwrap() })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    app.set_participants(&[lab(), scoped("win/builder", BUILDER, &["other"])]);
    gate.send(()).unwrap();
    assert_eq!(soon(call).await.status(), StatusCode::FORBIDDEN);
    assert_eq!(written(&app).await, (0, 0));
    let _ = std::fs::remove_dir_all(dir);
}

/// A body in two pieces, without a length; the second comes once the gate opens.
fn slow_body(
    first: &'static [u8],
    second: &'static [u8],
) -> (Body, tokio::sync::oneshot::Sender<()>) {
    struct Pieces {
        first: Option<Bytes>,
        gate: Option<tokio::sync::oneshot::Receiver<()>>,
        second: Option<Bytes>,
    }
    impl hyper::body::Body for Pieces {
        type Data = Bytes;
        type Error = std::io::Error;
        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> Poll<Option<Result<hyper::body::Frame<Bytes>, std::io::Error>>> {
            if let Some(piece) = self.first.take() {
                return Poll::Ready(Some(Ok(hyper::body::Frame::data(piece))));
            }
            if let Some(gate) = self.gate.as_mut() {
                std::task::ready!(std::pin::Pin::new(gate).poll(cx)).ok();
                self.gate = None;
            }
            Poll::Ready(self.second.take().map(|p| Ok(hyper::body::Frame::data(p))))
        }
    }
    let (open, gate) = tokio::sync::oneshot::channel();
    let body = Body::new(Pieces {
        first: Some(Bytes::from_static(first)),
        gate: Some(gate),
        second: Some(Bytes::from_static(second)),
    });
    (body, open)
}

#[tokio::test]
async fn a_file_over_the_size_limit_is_413_and_nothing_is_written() {
    let settings = "attachment_max_mb = 1\nattachment_total_mb = 2";
    let (svc, app, dir) = service_with_settings("files-size", settings, Duration::ZERO);
    const MIB: usize = 1024 * 1024;
    let uri = "/c/lab/attachments?name=a";
    // By the length the client names, before a byte of the body is read.
    let (body, _gate) = slow_body(b"never read", b"");
    let headers = [("content-length", "1048577"), ("expect", "100-continue")];
    let refused = tokio::time::timeout(
        Duration::from_secs(5),
        error_text(&svc, upload_with(uri, LAB, &headers, body)),
    );
    let (status, text) = refused.await.expect("an answer at once");
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(
        text.contains("larger than 1 MiB") && text.contains("attachment_max_mb"),
        "{text}"
    );
    // By what comes, with the length and without; the text is not counted.
    for n in [MIB + 1, 3 * MIB] {
        let (status, _) = upload(&svc, uri, LAB, pattern(n)).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    }
    let (status, _) = upload(&svc, &format!("{uri}&text_bytes=2"), LAB, pattern(MIB + 3)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(written(&app).await, (0, 0));
    let mut body = b"ab".to_vec();
    body.extend(pattern(MIB));
    let (status, answer) = upload(&svc, &format!("{uri}&text_bytes=2"), LAB, body).await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");

    // One participant takes half of the room for files at most, the others go on.
    let before = written(&app).await;
    let (status, answer) = upload(&svc, uri, LAB, "x").await;
    assert_eq!(status, StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(
        answer["error"],
        "the files that 'lab/tester' sent take 1.0 MiB of the 1.0 MiB that one participant may \
         take on this server (half of attachment_total_mb), and this one of 0.0 MiB does not fit: \
         nothing was stored. Room appears when the owner deletes a chat with these files or raises \
         the limit"
    );
    assert_eq!(written(&app).await, before);

    // The limit for all the files together.
    let (status, _) = upload(&svc, uri, BUILDER, pattern(MIB)).await;
    assert_eq!(status, StatusCode::CREATED);
    let before = written(&app).await;
    let (status, answer) = upload(&svc, uri, LAB, "x").await;
    assert_eq!(status, StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(
        answer["error"],
        "the files on this server take 2.0 MiB of the 2.0 MiB they may take together \
         (attachment_total_mb), and this one of 0.0 MiB does not fit: nothing was stored. Room \
         appears when the owner deletes a chat with files or raises the limit"
    );
    assert_eq!(written(&app).await, before);
    assert_eq!(
        status_of(&svc, "DELETE", "/c/lab", LAB).await,
        StatusCode::OK
    );
    assert_eq!(written(&app).await, (0, 0));
    let (status, _) = upload(&svc, uri, LAB, "x").await;
    assert_eq!(status, StatusCode::CREATED);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn bad_uploads_are_refused_and_nothing_is_written() {
    let (svc, app, dir) = service_with_settings("files-bad", "", Duration::ZERO);
    let long = format!("name={}", "a".repeat(5000));
    for (query, body, status, said) in [
        ("", "x", 400, "name: the name of the file"),
        ("name=", "x", 400, "name: the name of the file"),
        (long.as_str(), "x", 400, "name: the name of the file"),
        ("name=a", "", 400, "the file is empty"),
        ("name=a&text_bytes=2", "ab", 400, "the file is empty"),
        ("name=a&text_bytes=3", "ab", 400, "text_bytes"),
        ("name=a&text_bytes=-1", "ab", 400, "text_bytes"),
        ("name=a&text_bytes=1048577", "ab", 400, "text_bytes"),
        ("name=a&text_bytes=2", "  x", 400, "empty message"),
        ("name=a&type=nonsense", "x", 400, "type:"),
        ("name=a&to=nobody", "x", 400, "'nobody'"),
        ("name=a&reply_to=7", "x", 400, "reply_to"),
        ("name=a&ack=7", "x", 400, "ack"),
        ("name=a&format=xml", "x", 400, "format:"),
        ("name=a&from=lab/tester", "x", 400, "from"),
    ] {
        let req = request(
            "POST",
            &format!("/c/lab/attachments?{query}"),
            LAB,
            Box::leak(body.to_owned().into_boxed_str()),
        );
        let (got, text) = error_text(&svc, req).await;
        assert_eq!(got.as_u16(), status, "{query}: {text}");
        assert!(text.contains(said), "{query}: {text}");
    }
    // A text that is not UTF-8; the file may be anything.
    let (status, _) = upload(
        &svc,
        "/c/lab/attachments?name=a&text_bytes=2",
        LAB,
        vec![0xff, 0xfe, 1],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    for chat in ["Bad", "-x"] {
        let (status, _) = upload(&svc, &format!("/c/{chat}/attachments?name=a"), LAB, "x").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(written(&app).await, (0, 0));
    for (uri, status) in [
        ("/c/lab/attachments", 404),
        ("/c/lab/attachments/1", 404),
        ("/c/lab/attachments/x", 400),
        ("/c/lab/attachments/1?format=text", 400),
        ("/c/lab/attachments?limit=51", 400),
        ("/c/lab/attachments?before=x", 400),
    ] {
        assert_eq!(
            status_of(&svc, "GET", uri, LAB).await.as_u16(),
            status,
            "{uri}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A name in the header of a download is one line of ASCII, whatever was sent.
#[tokio::test]
async fn a_hostile_name_is_harmless_in_every_answer() {
    let (svc, _, dir) = service_with_settings("files-names", "", Duration::ZERO);
    for (raw, kept) in [
        ("..%2F..%2Fetc%2Fpasswd", "passwd"),
        ("a%0D%0ASet-Cookie%3A%20x%3D1", "a__Set-Cookie_ x=1"),
        ("%22%3E%3Cscript%3E.html", "___script_.html"),
        ("x%E2%80%AEgpj.exe", "x_gpj.exe"),
        ("%D0%BE%D1%82%D1%87%D1%91%D1%82.txt", "отчёт.txt"),
    ] {
        let uri = format!("/c/lab/attachments?name={raw}");
        let (status, answer) = upload(&svc, &uri, LAB, "x").await;
        assert_eq!(status, StatusCode::CREATED, "{raw}: {answer}");
        assert_eq!(answer["attachment"]["name"], kept);
        let url = answer["attachment"]["url"].as_str().unwrap();
        let (_, headers, _) = get_bytes(&svc, url, LAB).await;
        assert!(headers.get(SET_COOKIE).is_none());
        let value = headers[CONTENT_DISPOSITION].to_str().unwrap();
        assert!(
            value.starts_with("attachment; filename=\"") && value.matches('"').count() == 2,
            "{value}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_server_can_take_no_files() {
    let (svc, app, dir) =
        service_with_settings("files-off", "attachment_max_mb = 0", Duration::ZERO);
    let (status, answer) = upload(&svc, "/c/lab/attachments?name=a", LAB, "x").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(answer["error"].as_str().unwrap().contains("takes no files"));
    assert_eq!(written(&app).await, (0, 0));
    let chats = json_of(svc.call(request("GET", "/chats", LAB, "")).await.unwrap()).await;
    assert_eq!(chats["storage"]["attachment_max_mb"], 0);
    let _ = std::fs::remove_dir_all(dir);
    let (svc, _, dir) = service_with_settings("files-on", "", Duration::ZERO);
    let chats = json_of(svc.call(request("GET", "/chats", LAB, "")).await.unwrap()).await;
    assert_eq!(chats["storage"]["attachment_max_mb"], 4);
    let _ = std::fs::remove_dir_all(dir);
}

/// A download is read a part at a time. When the chat is deleted half-way,
/// the answer is cut off and does not pass for a whole file.
#[tokio::test]
async fn a_download_comes_in_parts_and_a_deleted_file_cuts_it_off() {
    let (svc, _, dir) = service_with_settings("files-parts", "", Duration::ZERO);
    let data = pattern(1_000_000);
    let (_, answer) = upload(&svc, "/c/lab/attachments?name=a", LAB, data.clone()).await;
    let url = answer["attachment"]["url"].as_str().unwrap();
    let resp = svc.call(request("GET", url, LAB, "")).await.unwrap();
    let frames = frames_of(resp.into_body()).await;
    assert_eq!(frames.len(), 4);
    assert!(frames.concat() == data);

    let resp = svc.call(request("GET", url, LAB, "")).await.unwrap();
    let mut body = resp.into_body();
    assert!(next_frame(&mut body).await.unwrap().is_ok());
    assert_eq!(
        status_of(&svc, "DELETE", "/c/lab", LAB).await,
        StatusCode::OK
    );
    assert!(next_frame(&mut body).await.unwrap().is_err());
    assert!(next_frame(&mut body).await.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_wait_ends_on_a_message_with_a_file() {
    let (svc, app, dir) = service_with_settings("files-wait", "", Duration::ZERO);
    let wait = {
        let svc = svc.clone();
        tokio::spawn(async move {
            json_of(
                svc.call(request("GET", "/c/lab/new?wait=20", LAB, ""))
                    .await
                    .unwrap(),
            )
            .await
        })
    };
    until_waits(&app, 1).await;
    upload(&svc, "/c/lab/attachments?name=a.bin", BUILDER, "x").await;
    let page = soon(wait).await;
    assert_eq!(page["messages"][0]["attachments"][0]["name"], "a.bin");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn old_files_are_removed_and_their_messages_stay() {
    let settings = "attachment_max_age_days = 7";
    let (svc, app, dir) = service_with_settings("files-old", settings, Duration::ZERO);
    for i in 0..40 {
        upload(&svc, &format!("/c/lab/attachments?name={i}"), LAB, "x").await;
    }
    // Forty are eight days old, one is six.
    let age = |days: i64| format_ts(now_unix() - days * 86_400);
    let (old, recent) = (age(8), age(6));
    upload(&svc, "/c/lab/attachments?name=recent", LAB, "x").await;
    app.db
        .call(move |conn| {
            conn.execute("UPDATE attachments SET ts = ?1 WHERE id <= 40", [old])?;
            conn.execute("UPDATE attachments SET ts = ?1 WHERE id > 40", [recent])?;
            Ok(())
        })
        .await
        .unwrap();
    // More than one batch, by the task that a server runs, which ends with it.
    let task = tokio::spawn(keep_expiring(Arc::downgrade(&app)));
    let mut status = StatusCode::OK;
    for _ in 0..100 {
        status = status_of(&svc, "GET", "/c/lab/attachments/40", LAB).await;
        if status == StatusCode::GONE {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(status, StatusCode::GONE);
    app.expire_attachments().await;
    for (id, status) in [(1, StatusCode::GONE), (41, StatusCode::OK)] {
        let uri = format!("/c/lab/attachments/{id}");
        assert_eq!(status_of(&svc, "GET", &uri, LAB).await, status);
    }
    assert_eq!(written(&app).await, (41, 41));
    task.abort();
    let _ = std::fs::remove_dir_all(dir);
}

/// The web session: a file is sent only from the page of the server, and no
/// other page can make the browser download one.
#[tokio::test]
async fn files_with_the_cookie_only_from_the_page() {
    let (svc, app, dir) = service_with_settings("files-session", "", Duration::ZERO);
    let cookie = signed_in(&svc).await;
    let with = |origin: (&'static str, &'static str)| {
        axum::http::Request::builder()
            .method("POST")
            .uri("/c/lab/attachments?name=a")
            .header(HOST, PI)
            .header("cookie", &cookie)
            .header(origin.0, origin.1)
            .body(Body::from("x"))
            .unwrap()
    };
    let resp = svc.call(with(FOREIGN)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(written(&app).await, (0, 0));
    let resp = svc.call(with(PAGE)).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    for (site, status) in [("same-origin", 200), ("cross-site", 403)] {
        let req = axum::http::Request::builder()
            .uri("/c/lab/attachments/1")
            .header(HOST, PI)
            .header("cookie", &cookie)
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap();
        assert_eq!(svc.call(req).await.unwrap().status().as_u16(), status);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Keeps the database thread busy until the sender it returns is dropped.
async fn busy_database(app: &App) -> std::sync::mpsc::Sender<()> {
    let (end, ended) = std::sync::mpsc::channel::<()>();
    let (begin, begun) = tokio::sync::oneshot::channel();
    let db = app.db.clone();
    tokio::spawn(async move {
        db.call(move |_| {
            begin.send(()).ok();
            ended.recv().ok();
            Ok(())
        })
        .await
        .unwrap();
    });
    begun.await.unwrap();
    end
}

/// Waits until something holds.
async fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..400 {
        if holds() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("did not happen in time: {what}");
}

/// A client that hangs up ends its request, not the work that was handed on:
/// the bytes of its file still wait for the database. They keep their turns
/// until they are gone, so hanging up again and again does not fill the
/// memory of the server.
#[tokio::test]
async fn an_upload_keeps_its_turn_while_its_bytes_wait_for_the_database() {
    let settings = "read_timeout_secs = 1";
    let (svc, app, dir) = service_with_settings("files-hung-up", settings, Duration::ZERO);
    let busy = busy_database(&app).await;
    for (i, token) in [LAB, BUILDER, LAB, BUILDER].into_iter().enumerate() {
        let req = upload_with("/c/lab/attachments?name=a", token, &[], pattern(1000));
        let svc = svc.clone();
        let call = tokio::spawn(async move { svc.call(req).await.map(|_| ()) });
        until("the file is queued", || app.db.queued() == i + 1).await;
        call.abort();
        assert!(call.await.unwrap_err().is_cancelled());
        assert_eq!(app.uploads.free(), 3 - i, "after {} hung up", i + 1);
    }
    // No turn is left for a fifth, whoever it is, and nothing more is queued.
    for token in [LAB, BUILDER] {
        let req = upload_with("/c/lab/attachments?name=b", token, &[], pattern(1000));
        let (status, text) = error_text(&svc, req).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{text}");
    }
    assert_eq!(app.db.queued(), 4);
    // The database goes on: what was handed over is stored, and the turns are free.
    drop(busy);
    until("the turns are free again", || app.uploads.free() == 4).await;
    assert_eq!(written(&app).await, (4, 4));
    let (status, answer) = upload(&svc, "/c/lab/attachments?name=c", LAB, pattern(10)).await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A participant has eight downloads under way at most, and a download is
/// under way until its last bytes have been taken: the memory for them does
/// not grow with the number of clients that stopped reading.
#[tokio::test]
async fn downloads_that_nobody_reads_are_limited() {
    let settings = "read_timeout_secs = 1";
    let (svc, app, dir) = service_with_settings("files-stalled", settings, Duration::ZERO);
    let data = pattern(300_000);
    let (_, answer) = upload(&svc, "/c/lab/attachments?name=a", LAB, data.clone()).await;
    let url = answer["attachment"]["url"].as_str().unwrap();
    assert_eq!(app.downloads.free(), 32);
    let mut stalled = Vec::new();
    for _ in 0..8 {
        stalled.push(svc.call(request("GET", url, LAB, "")).await.unwrap());
    }
    assert_eq!(app.downloads.free(), 24);
    let (status, text) = error_text(&svc, request("GET", url, LAB, "")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        text,
        "participant 'lab/tester' is downloading 8 files already, which is the most at a time: \
         try again when one of them has ended"
    );
    let (status, _, got) = get_bytes(&svc, url, BUILDER).await;
    assert!(status == StatusCode::OK && got == data);

    // The body has ended, and its bytes wait for the client.
    let frames = frames_of(stalled.pop().unwrap().into_body()).await;
    assert!(frames.concat() == data);
    assert_eq!(app.downloads.free(), 24);
    // One that waits for a turn begins when they are gone.
    let next = {
        let (svc, req) = (svc.clone(), request("GET", url, LAB, ""));
        tokio::spawn(async move { svc.call(req).await.unwrap() })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!next.is_finished());
    drop(frames);
    assert_eq!(soon(next).await.status(), StatusCode::OK);
    drop(stalled);
    until("the turns are free again", || app.downloads.free() == 32).await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Uploads of one participant that never end leave turns to the others.
#[tokio::test]
async fn hung_uploads_of_one_participant_do_not_stop_the_others() {
    let settings = "read_timeout_secs = 1";
    let (svc, app, dir) = service_with_settings("files-hung", settings, Duration::ZERO);
    let mut gates = Vec::new();
    let mut calls = Vec::new();
    for _ in 0..4 {
        let (body, gate) = slow_body(b"first ", b"second");
        gates.push(gate);
        let req = upload_with("/c/lab/attachments?name=hung", BUILDER, &[], body);
        let svc = svc.clone();
        calls.push(tokio::spawn(async move { svc.call(req).await.unwrap() }));
    }
    until("two of them have a turn", || app.uploads.free() == 2).await;
    let theirs = upload(&svc, "/c/lab/attachments?name=mine", LAB, pattern(10));
    let (status, answer) = tokio::time::timeout(Duration::from_secs(1), theirs)
        .await
        .expect("no wait for the turns of somebody else");
    assert_eq!(status, StatusCode::CREATED, "{answer}");
    // The other two of the same participant are told why.
    gates.drain(2..).for_each(drop);
    for call in calls.drain(2..) {
        let (status, text) = error_of(call.await.unwrap()).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            text,
            "participant 'win/builder' is sending 2 files already, which is the most at a time: \
             try again when one of them has ended"
        );
    }
    // A turn ends with its request, and nothing is kept of who had one.
    for gate in gates {
        gate.send(()).unwrap();
    }
    for call in calls {
        assert_eq!(call.await.unwrap().status(), StatusCode::CREATED);
    }
    assert_eq!(app.uploads.free(), 4);
    let _ = std::fs::remove_dir_all(dir);
}
