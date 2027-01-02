//! `GET /health` and `GET /metrics`.

use super::*;
use crate::db::Disk;

fn bare(method: &str, uri: &str) -> axum::http::Request<Body> {
    axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap()
}

async fn answer(svc: &Svc, req: axum::http::Request<Body>) -> (StatusCode, serde_json::Value) {
    let resp = svc.call(req).await.unwrap();
    assert_eq!(resp.headers()[CONTENT_TYPE], "application/json");
    assert_eq!(resp.headers()[CACHE_CONTROL], "no-store");
    (resp.status(), json_of_any(resp).await)
}

fn healthy() -> serde_json::Value {
    json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "schema": db::CURRENT_SCHEMA_VERSION,
        "disk": "ok",
    })
}

/// A threshold that the disk of no test machine is below.
const ROOMY: &str = "min_free_mb = 0";

#[tokio::test]
async fn health_needs_no_token_and_says_four_things() {
    let (svc, app, dir) = service_with_settings("health", ROOMY, Duration::ZERO);
    sent(&svc, "/c/secret-chat", LAB, "a secret text").await;
    assert_eq!(
        answer(&svc, bare("GET", "/health")).await,
        (StatusCode::OK, healthy())
    );
    // A token that nobody has does not matter, and a good one is not noted.
    for token in ["no-such-token", BUILDER] {
        let got = answer(&svc, request("GET", "/health", token, "")).await;
        assert_eq!(got, (StatusCode::OK, healthy()));
    }
    let presence = app.presence.lock().unwrap().clone();
    assert!(!presence.contains_key("win/builder"));
    assert_eq!(
        answer(&svc, bare("GET", "/health?verbose=1")).await.0,
        StatusCode::BAD_REQUEST
    );
    let head = svc.call(bare("HEAD", "/health")).await.unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn health_tells_a_disk_below_the_threshold() {
    // A million terabytes.
    let (svc, _, dir) =
        service_with_settings("health-low", "min_free_mb = 1000000000000", Duration::ZERO);
    let (status, body) = answer(&svc, bare("GET", "/health")).await;
    assert_eq!(status, StatusCode::OK, "the server works");
    assert_eq!(body["disk"], "low");
    assert_eq!(body["status"], "ok");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn health_is_503_when_the_database_fails() {
    let (svc, app, dir) = service_with_settings("health-db", ROOMY, Duration::ZERO);
    app.db
        .call(|conn| Ok(conn.execute_batch("DROP TABLE messages")?))
        .await
        .unwrap();
    let mut expected = healthy();
    expected["status"] = "unavailable".into();
    assert_eq!(
        answer(&svc, bare("GET", "/health")).await,
        (StatusCode::SERVICE_UNAVAILABLE, expected),
        "nothing about what failed"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Keeps the database thread busy until the sender is used or dropped.
async fn stuck(app: &App) -> std::sync::mpsc::Sender<()> {
    let (release, held) = std::sync::mpsc::channel::<()>();
    let (began, begun) = tokio::sync::oneshot::channel();
    let db = app.db.clone();
    tokio::spawn(async move {
        db.call(move |_| {
            let _ = began.send(());
            let _ = held.recv();
            Ok(())
        })
        .await
    });
    begun.await.unwrap();
    release
}

/// Until an answer of `GET /health` is no longer given again.
async fn until_asked_anew() {
    tokio::time::sleep(Duration::from_millis(1100)).await;
}

/// A database thread that is stuck gets one question, not one from each of
/// those who ask, and they all get an answer in time.
#[tokio::test(flavor = "multi_thread")]
async fn health_of_a_stuck_database_is_bounded() {
    let (svc, app, dir) = service_with_settings("health-stuck", ROOMY, Duration::ZERO);
    let release = stuck(&app).await;
    let before = app.db.queued();
    let started = Instant::now();
    let asked: Vec<_> = (0..20)
        .map(|_| {
            let svc = svc.clone();
            tokio::spawn(async move { svc.call(bare("GET", "/health")).await.unwrap().status() })
        })
        .collect();
    for status in asked {
        assert_eq!(status.await.unwrap(), StatusCode::SERVICE_UNAVAILABLE);
    }
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "one wait for all"
    );
    assert_eq!(app.db.queued(), before + 1);
    drop(release);
    until_asked_anew().await;
    assert_eq!(answer(&svc, bare("GET", "/health")).await.0, StatusCode::OK);
    let _ = std::fs::remove_dir_all(dir);
}

/// However long it is stuck and is asked, the question before is still the one
/// it has: nothing piles up behind it.
#[tokio::test(flavor = "multi_thread")]
async fn health_checks_of_a_stuck_database_do_not_pile_up() {
    let (_, app, dir) = service_with_settings("health-pile", ROOMY, Duration::ZERO);
    let soon = Duration::from_millis(20);
    let before = app.db.queued();
    let release = stuck(&app).await;
    for _ in 0..3 {
        let found = app.health(soon).await;
        assert_eq!((found.answers, found.disk), (false, Disk::Ok));
        assert_eq!(app.db.queued(), before + 1);
        until_asked_anew().await;
    }
    // The answer that comes during a check is the answer of that check.
    let waiting = app.clone();
    let check = tokio::spawn(async move { waiting.health(Duration::from_secs(30)).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(release);
    assert!(check.await.unwrap().answers);
    assert_eq!(app.db.queued(), before);

    // One that came after the last check is old by the next: here the database
    // answers, and then it breaks.
    until_asked_anew().await;
    let release = stuck(&app).await;
    assert!(!app.health(soon).await.answers);
    drop(release);
    app.db
        .call(|conn| Ok(conn.execute_batch("DROP TABLE messages")?))
        .await
        .unwrap();
    until_asked_anew().await;
    assert!(!app.health(Duration::from_secs(30)).await.answers);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn metrics_are_off_unless_the_configuration_has_them() {
    let (svc, dir) = service("metrics-off", Duration::ZERO);
    for token in [LAB, BUILDER, "no-such-token"] {
        let got = error_of(
            svc.call(request("GET", "/metrics", token, ""))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(got, (StatusCode::NOT_FOUND, "not found".to_owned()));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The samples of the exposition by what stands before the value; every
/// metric has its help and its type before them.
async fn samples(svc: &Svc) -> HashMap<String, u64> {
    let resp = svc.call(request("GET", "/metrics", LAB, "")).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()[CONTENT_TYPE],
        "text/plain; version=0.0.4; charset=utf-8"
    );
    assert_eq!(resp.headers()[CACHE_CONTROL], "no-store");
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(text.ends_with('\n'));
    for name in ["lab/tester", "win/builder", "secret-chat"] {
        assert!(!text.contains(name), "{text}");
    }
    let mut found = HashMap::new();
    let mut described = String::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("# HELP ") {
            described = rest.split(' ').next().unwrap().to_owned();
        } else if let Some(rest) = line.strip_prefix("# TYPE ") {
            let (name, kind) = rest.split_once(' ').unwrap();
            assert_eq!(name, described);
            assert_eq!(kind == "counter", name.ends_with("_total"), "{line}");
            assert!(["counter", "gauge"].contains(&kind), "{line}");
        } else {
            let (name, value) = line.split_once(' ').unwrap();
            assert_eq!(name.split('{').next().unwrap(), described);
            let name = name.strip_prefix(&format!("{COMMAND}_")).unwrap();
            found.insert(name.to_owned(), value.parse().unwrap());
        }
    }
    found
}

#[tokio::test]
async fn metrics_count_what_happened() {
    let settings = "metrics = true\nattachment_total_mb = 8";
    let (svc, app, dir) = service_with_settings("metrics", settings, Duration::ZERO);
    let first = samples(&svc).await;
    for zero in [
        "messages_sent_total",
        "acks_total",
        "open_waits",
        "unanswered_requests",
        "attachments_size_bytes",
        "http_responses_total{class=\"4xx\"}",
    ] {
        assert_eq!(first[zero], 0, "{zero}");
    }
    assert_eq!(first["attachments_limit_bytes"], 8 * 1024 * 1024);
    assert!(first["database_size_bytes"] > 0 && first["disk_free_bytes"] > 0);

    let asked = sent(&svc, "/c/secret-chat?type=request", BUILDER, "please").await;
    // The same message again is not a second one.
    for status in [StatusCode::CREATED, StatusCode::OK] {
        let mut repeated = request("POST", "/c/secret-chat", BUILDER, "once");
        let headers = repeated.headers_mut();
        headers.insert("idempotency-key", HeaderValue::from_static("k"));
        assert_eq!(svc.call(repeated).await.unwrap().status(), status);
    }
    let with_ack = format!("/c/secret-chat?ack={asked}");
    sent(&svc, &with_ack, LAB, "seen").await;
    let ack = format!("/c/secret-chat/ack?id={asked}");
    assert_eq!(status_of(&svc, "POST", &ack, LAB).await, StatusCode::OK);
    assert_eq!(
        status_of(&svc, "POST", "/c/secret-chat/ack?id=999", LAB).await,
        StatusCode::BAD_REQUEST
    );
    let file = request(
        "POST",
        "/c/secret-chat/attachments?name=a.log",
        LAB,
        "12345",
    );
    assert_eq!(svc.call(file).await.unwrap().status(), StatusCode::CREATED);
    let waiting = svc.call(request("GET", "/c/empty/new?wait=30", LAB, ""));
    let waiting = tokio::spawn(waiting);
    until_waits(&app, 1).await;

    let then = samples(&svc).await;
    assert_eq!(then["messages_sent_total"], 4);
    assert_eq!(then["acks_total"], 2);
    assert_eq!(then["open_waits"], 1);
    assert_eq!(then["unanswered_requests"], 1);
    assert_eq!(then["attachments_size_bytes"], 5);
    assert_eq!(then["http_responses_total{class=\"4xx\"}"], 1);
    assert_eq!(then["http_responses_total{class=\"5xx\"}"], 0);
    // The first reading, four messages with one repeat, an acknowledgement, a file.
    assert_eq!(then["http_responses_total{class=\"2xx\"}"], 7);
    waiting.abort();

    for (token, status) in [
        ("no-such-token", StatusCode::UNAUTHORIZED),
        (BUILDER, StatusCode::FORBIDDEN),
    ] {
        assert_eq!(status_of(&svc, "GET", "/metrics", token).await, status);
        // Before the parameters are looked at.
        assert_eq!(status_of(&svc, "GET", "/metrics?x=1", token).await, status);
    }
    assert_eq!(
        status_of(&svc, "GET", "/metrics?x=1", LAB).await,
        StatusCode::BAD_REQUEST
    );
    let _ = std::fs::remove_dir_all(dir);
}
