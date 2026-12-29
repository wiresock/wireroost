//! The files of messages in the database (A9).

use super::*;
use crate::db::attachments::ATTACHMENT_PART;
use crate::util::sha256_hex;

const TOTAL: u64 = 64 * 1024 * 1024;

fn file(name: &str, data: &[u8]) -> NewAttachment {
    NewAttachment {
        name: name.into(),
        sha256: sha256_hex(data),
        data: data.to_vec(),
        total_limit: TOTAL,
        sender_limit: TOTAL,
    }
}

/// Bytes that are not text and do not compress to nothing.
fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 + i / 251) as u8).collect()
}

impl TestDb {
    fn with_file(&self, chat: &str, sender: &str, name: &str, data: &[u8]) -> NewMessage {
        let mut m = self.message(chat, sender, "see the file");
        m.attachment = Some(file(name, data));
        m
    }

    fn files(&mut self, chat: &str) -> Vec<Attachment> {
        let (list, more) = attachments(&mut self.conn, chat, None, 50).unwrap();
        assert!(!more);
        list.into_iter().map(|a| a.file).collect()
    }

    /// A whole file, read the way a download reads it.
    fn download(&mut self, chat: &str, id: i64) -> Result<Vec<u8>, ApiError> {
        let (file, mut data) = attachment(&mut self.conn, chat, id)?;
        while (data.len() as i64) < file.size {
            let part = attachment_part(&self.conn, id, data.len() as u64)?.expect("it is there");
            assert!(!part.is_empty() && part.len() <= ATTACHMENT_PART);
            data.extend(part);
        }
        assert_eq!(data.len() as i64, file.size);
        assert_eq!(sha256_hex(&data), file.sha256);
        Ok(data)
    }
}

fn refused(result: Result<PostOutcome, ApiError>) -> ApiError {
    match result {
        Err(e) => e,
        Ok(_) => panic!("accepted"),
    }
}

#[test]
fn a_file_goes_with_its_message_everywhere() {
    let mut db = TestDb::open(Synchronous::Normal);
    let plain = db.send(db.message("c", LAB, "no file"));
    let data = bytes(2 * ATTACHMENT_PART + 5);
    let id = db.send(db.with_file("c", BUILDER, "logs.zip", &data));
    db.send(db.with_file("other", BUILDER, "o.bin", b"other"));

    let files = db.files("c");
    assert_eq!(files.len(), 1);
    let f = files[0].clone();
    assert_eq!((f.name.as_str(), f.size), ("logs.zip", data.len() as i64));
    assert_eq!(f.sha256, sha256_hex(&data));
    assert_eq!(f.url, format!("/c/c/attachments/{}", f.id));
    assert!(!f.expired);
    assert!(db.download("c", f.id).unwrap() == data);

    // In every form a message is read in: the page of new messages, the
    // history from each side, one message, both exports.
    let expected = serde_json::json!([{
        "id": f.id, "name": "logs.zip", "size": f.size, "sha256": f.sha256, "url": f.url,
    }]);
    let line = format!(
        "[attachment {}: {} bytes, sha256={}, name=\"logs.zip\". To save it: download c {}]\n",
        f.id, f.size, f.sha256, f.id
    );
    let mut pages = vec![db.new_for("c", "mac/reviewer", StartAt::Start)];
    for bound in [
        HistoryBound::Tail,
        HistoryBound::After(0),
        HistoryBound::Before(id + 1),
    ] {
        pages.push(history(&mut db.conn, "c", bound, 50, PAGE_BUDGET, Format::Json).unwrap());
    }
    for page in pages {
        let page: serde_json::Value = serde_json::from_str(&page.to_json()).unwrap();
        let messages = page["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert!(messages[0].get("attachments").is_none(), "{}", messages[0]);
        assert_eq!(messages[1]["attachments"], expected);
    }
    let text = history(
        &mut db.conn,
        "c",
        HistoryBound::Tail,
        50,
        PAGE_BUDGET,
        Format::Text,
    )
    .unwrap()
    .to_text();
    assert!(text.ends_with(&format!("  see the file\n{line}")), "{text}");
    let whole = whole_message(&mut db.conn, "c", id, Format::Json).unwrap();
    let whole: serde_json::Value = serde_json::from_str(&whole).unwrap();
    assert_eq!(whole["attachments"], expected);
    let without = whole_message(&mut db.conn, "c", plain, Format::Text).unwrap();
    assert!(!without.contains("attachment"), "{without}");

    let jsonl = export_chat(&mut db.conn, "c", ExportFormat::Jsonl, "now").unwrap();
    let last: serde_json::Value = serde_json::from_str(jsonl.lines().last().unwrap()).unwrap();
    assert_eq!(last["attachments"], expected);
    let markdown = export_chat(&mut db.conn, "c", ExportFormat::Markdown, "now").unwrap();
    assert!(
        markdown.ends_with(&format!(
            "```text\nsee the file\n```\n\nAttachments:\n\n- `logs.zip` ({} bytes, SHA-256 `{}`)\n",
            f.size, f.sha256
        )),
        "{markdown}"
    );
    assert_eq!(markdown.matches("Attachments:").count(), 1);
}

/// A long text with a file: the preview, the note about the cut and the file
/// still fit into the smallest page there is.
#[test]
fn a_cut_message_keeps_its_file_within_the_smallest_page() {
    let mut db = TestDb::open(Synchronous::Normal);
    let mut m = db.with_file(
        "c",
        BUILDER,
        &"ж".repeat(crate::attachment::MAX_NAME / 2),
        b"x",
    );
    // Six bytes of JSON for each byte of text.
    m.body = "\u{1}".repeat(100_000);
    db.send(m);
    for format in [Format::Json, Format::Text] {
        let page = history(
            &mut db.conn,
            "c",
            HistoryBound::Tail,
            50,
            MIN_PAGE_BUDGET,
            format,
        )
        .unwrap();
        assert!(page.truncated);
        let size = match format {
            Format::Json => page.to_json().len(),
            Format::Text => page.to_text().len(),
        };
        assert!(size <= MIN_PAGE_BUDGET, "{size}");
        assert!(page.items[0].contains("attachment"), "{format:?}");
    }
}

#[test]
fn the_list_goes_back_page_by_page() {
    let mut db = TestDb::open(Synchronous::Normal);
    assert_eq!(
        attachments(&mut db.conn, "c", None, 50)
            .err()
            .unwrap()
            .status,
        StatusCode::NOT_FOUND
    );
    db.send(db.message("c", LAB, "one"));
    assert!(db.files("c").is_empty());
    for i in 0..5 {
        db.send(db.with_file("c", BUILDER, &format!("{i}.bin"), b"x"));
        db.send(db.with_file("d", BUILDER, "d.bin", b"x"));
    }
    let mut names = Vec::new();
    let mut before = None;
    loop {
        let (list, more) = attachments(&mut db.conn, "c", before, 2).unwrap();
        assert!(list.len() == 2 || !more);
        before = list.last().map(|a| a.file.id);
        names.extend(list.into_iter().map(|a| (a.file.name, a.from)));
        if !more {
            break;
        }
    }
    let expected: Vec<_> = (0..5)
        .rev()
        .map(|i| (format!("{i}.bin"), BUILDER.to_owned()))
        .collect();
    assert_eq!(names, expected);
}

/// Every table as it is, for "nothing was written".
fn everything(db: &TestDb) -> String {
    let mut all = every_row(&db.conn);
    all.push(rows(&db.conn, "SELECT * FROM attachments ORDER BY id"));
    format!("{all:?}")
}

#[test]
fn a_file_over_the_total_limit_is_refused_and_nothing_is_written() {
    let mut db = TestDb::open(Synchronous::Normal);
    let limited = |db: &TestDb, name: &str, size: usize| {
        let mut m = db.with_file("c", BUILDER, name, &bytes(size));
        m.attachment.as_mut().unwrap().total_limit = 1000;
        m
    };
    db.send(limited(&db, "a.bin", 600));
    let before = everything(&db);
    let m = limited(&db, "b.bin", 401);
    let e = refused(post(&mut db.conn, m));
    assert_eq!(e.status, StatusCode::INSUFFICIENT_STORAGE);
    assert!(e.message.contains("attachment_total_mb"), "{}", e.message);
    assert_eq!(everything(&db), before);
    // Exactly to the limit; a message without a file is not in question.
    db.send(limited(&db, "b.bin", 400));
    db.send(db.message("c", BUILDER, "text"));
    // An expired file no longer counts, a deleted chat gives its room back.
    let m = limited(&db, "c.bin", 1);
    let e = refused(post(&mut db.conn, m));
    assert_eq!(e.status, StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(expire_attachments(&mut db.conn, "9999", 1).unwrap(), 1);
    db.send(limited(&db, "c.bin", 1));
    delete_chat(&mut db.conn, "c").unwrap();
    db.send(limited(&db, "d.bin", 1000));
}

/// One participant fills its part and not the server: the others go on.
#[test]
fn a_file_over_the_limit_of_its_sender_is_refused_and_the_others_go_on() {
    let mut db = TestDb::open(Synchronous::Normal);
    let limited = |db: &TestDb, chat: &str, sender: &str, size: usize| {
        let mut m = db.with_file(chat, sender, "a.bin", &bytes(size));
        let file = m.attachment.as_mut().unwrap();
        (file.total_limit, file.sender_limit) = (1000, 500);
        m
    };
    // The sum is over all chats.
    db.send(limited(&db, "c", BUILDER, 200));
    db.send(limited(&db, "other", BUILDER, 200));
    let before = everything(&db);
    let m = limited(&db, "third", BUILDER, 101);
    let e = refused(post(&mut db.conn, m));
    assert_eq!(e.status, StatusCode::INSUFFICIENT_STORAGE);
    assert!(
        e.message.contains(&format!("'{BUILDER}' sent"))
            && e.message.contains("half of attachment_total_mb"),
        "{}",
        e.message
    );
    assert_eq!(everything(&db), before);
    // Exactly to the limit; then the others still have their part.
    db.send(limited(&db, "third", BUILDER, 100));
    db.send(limited(&db, "c", LAB, 500));
    // All together are at the limit of the server now, and that is what is said.
    let m = limited(&db, "c", BUILDER, 1);
    let e = refused(post(&mut db.conn, m));
    assert!(
        e.message.contains("the files on this server take"),
        "{}",
        e.message
    );
    // A deleted chat gives the room back, an expired file too.
    delete_chat(&mut db.conn, "third").unwrap();
    db.send(limited(&db, "c", BUILDER, 100));
    assert_eq!(expire_attachments(&mut db.conn, "9999", 9).unwrap(), 4);
    db.send(limited(&db, "c", BUILDER, 500));
}

#[test]
fn room_for_a_file_is_counted_twice_and_above_the_threshold() {
    const MB: u64 = 1024 * 1024;
    let space = |disk: u64, reusable: u64, min: u64| Space::of(disk * MB, reusable * MB, min * MB);
    // 200 MB must stay; a file of 4 MB takes 8 for a moment.
    assert!(space(208, 0, 200).has_room_for(4 * MB, 200 * MB));
    assert!(!space(207, 0, 200).has_room_for(4 * MB, 200 * MB));
    // Pages inside the database count, but the log needs its part on the disk.
    assert!(space(100, 300, 200).has_room_for(4 * MB, 200 * MB));
    assert!(space(10, 300, 200).has_room_for(4 * MB, 200 * MB));
    assert!(!space(9, 300, 200).has_room_for(4 * MB, 200 * MB));
    assert!(!space(7, 300, 0).has_room_for(4 * MB, 0));
    let silent = Space {
        usable: None,
        reusable: 0,
        disk: None,
        low: false,
    };
    assert!(silent.has_room_for(4 * MB, 200 * MB));
}

#[test]
fn a_file_without_room_on_the_disk_is_refused_and_nothing_is_written() {
    let mut db = TestDb::open(Synchronous::Normal);
    db.send(db.message("c", LAB, "one"));
    let before = everything(&db);
    // The disk has room above the threshold for the file once and not twice:
    // a message still goes, this file does not. The file is far larger than
    // the server takes, so that what other programs write and delete on this
    // disk meanwhile makes no difference; its bytes are never read.
    const LARGE: usize = 256 * 1024 * 1024;
    let free = free_bytes(&db.dir).unwrap();
    let mut m = db.with_file("c", BUILDER, "a.bin", b"a");
    m.attachment.as_mut().unwrap().data = vec![0; LARGE];
    m.storage = Arc::new(Storage {
        dir: db.dir.clone(),
        min_free: free - LARGE as u64,
    });
    let e = refused(post(&mut db.conn, m));
    assert_eq!(e.status, StatusCode::INSUFFICIENT_STORAGE);
    assert!(e.message.contains("for this file"), "{}", e.message);
    assert_eq!(everything(&db), before);

    // The disk fills up in the middle of the write itself.
    let pages = db.count("PRAGMA page_count") + 20;
    db.count(&format!("PRAGMA max_page_count = {pages}"));
    let m = db.with_file("c", BUILDER, "a.bin", &bytes(1024 * 1024));
    assert_eq!(
        refused(post(&mut db.conn, m)).status,
        StatusCode::INSUFFICIENT_STORAGE
    );
    assert_eq!(everything(&db), before);
    db.send(db.message("c", LAB, "a message without a file still goes"));
}

#[test]
fn a_repeat_is_the_same_message_with_the_same_file() {
    let mut db = TestDb::open(Synchronous::Normal);
    let keyed = |db: &TestDb, name: &str, data: &[u8]| {
        let mut m = db.with_file("c", BUILDER, name, data);
        m.idempotency_key = Some("k".into());
        m
    };
    let id = db.send(keyed(&db, "a.bin", b"one"));
    let before = everything(&db);
    let repeated = |db: &mut TestDb, m: NewMessage| matches!(post(&mut db.conn, m), Ok(PostOutcome::Repeat(same)) if same == id);
    let m = keyed(&db, "a.bin", b"one");
    assert!(repeated(&mut db, m));
    // Also when there is no room for a new one.
    let mut m = keyed(&db, "a.bin", b"one");
    m.attachment.as_mut().unwrap().total_limit = 0;
    m.storage = Arc::new(Storage {
        dir: db.dir.clone(),
        min_free: u64::MAX,
    });
    assert!(repeated(&mut db, m));
    // Other bytes, another name, or no file: the key is taken.
    let mut no_file = keyed(&db, "a.bin", b"one");
    no_file.attachment = None;
    for m in [
        keyed(&db, "a.bin", b"two"),
        keyed(&db, "b.bin", b"one"),
        no_file,
    ] {
        assert_eq!(refused(post(&mut db.conn, m)).status, StatusCode::CONFLICT);
    }
    assert_eq!(everything(&db), before);
    // A message without a file, repeated with one.
    let mut plain = db.message("c", BUILDER, "see the file");
    plain.idempotency_key = Some("p".into());
    db.send(plain);
    let mut m = keyed(&db, "a.bin", b"one");
    m.idempotency_key = Some("p".into());
    assert_eq!(refused(post(&mut db.conn, m)).status, StatusCode::CONFLICT);
    // The file has expired since: still the same message.
    assert_eq!(expire_attachments(&mut db.conn, "9999", 50).unwrap(), 1);
    let m = keyed(&db, "a.bin", b"one");
    assert!(repeated(&mut db, m));
}

#[test]
fn files_go_with_their_chat_and_ids_are_not_given_again() {
    let mut db = TestDb::open(Synchronous::Normal);
    db.send(db.with_file("c", BUILDER, "a.bin", &bytes(300_000)));
    db.send(db.with_file("d", BUILDER, "b.bin", b"stays"));
    db.send(db.with_file("c", BUILDER, "c.bin", b"goes"));
    let gone = db.files("c");
    assert_eq!(gone.len(), 2);
    assert_eq!(delete_chat(&mut db.conn, "c").unwrap(), 2);
    assert_eq!(db.count("SELECT COUNT(*) FROM attachments"), 1);
    let kept = db.files("d")[0].id;
    assert_eq!(db.download("d", kept).unwrap(), b"stays");
    for f in &gone {
        assert_eq!(
            db.download("c", f.id).unwrap_err().status,
            StatusCode::NOT_FOUND
        );
        // A download that was under way.
        // Not an error: a download under way learns that the file is gone.
        assert!(attachment_part(&db.conn, f.id, 0).unwrap().is_none());
    }
    // The chat made again under the same name does not get the old files.
    db.send(db.with_file("c", BUILDER, "new.bin", b"new"));
    let new = db.files("c");
    assert_eq!(new.len(), 1);
    assert!(gone.iter().all(|f| f.id < new[0].id));
    // A file is found only in its own chat.
    assert_eq!(
        db.download("c", kept).unwrap_err().status,
        StatusCode::NOT_FOUND
    );
}

#[test]
fn an_expired_file_leaves_its_name_and_its_hash() {
    let mut db = TestDb::open(Synchronous::Normal);
    for (name, ts) in [
        ("b.bin", "2026-12-02T00:00:00Z"),
        ("a.bin", "2026-12-01T00:00:00Z"),
        ("c.bin", "2026-12-03T00:00:00Z"),
    ] {
        db.send(db.with_file("c", BUILDER, name, &bytes(50_000)));
        db.conn
            .execute("UPDATE attachments SET ts = ?1 WHERE name = ?2", [ts, name])
            .unwrap();
    }
    let free = db.count("PRAGMA freelist_count");
    // The oldest first, as many as are asked for, and only the older ones.
    assert_eq!(
        expire_attachments(&mut db.conn, "2026-12-03T00:00:00Z", 1).unwrap(),
        1
    );
    let expired = |db: &mut TestDb| -> Vec<String> {
        let mut names: Vec<_> = db
            .files("c")
            .into_iter()
            .filter(|f| f.expired)
            .map(|f| f.name)
            .collect();
        names.sort();
        names
    };
    assert_eq!(expired(&mut db), ["a.bin"]);
    assert_eq!(
        expire_attachments(&mut db.conn, "2026-12-03T00:00:00Z", 50).unwrap(),
        1
    );
    assert_eq!(
        expire_attachments(&mut db.conn, "2026-12-03T00:00:00Z", 50).unwrap(),
        0
    );
    assert_eq!(expired(&mut db), ["a.bin", "b.bin"]);
    assert!(
        db.count("PRAGMA freelist_count") >= free + 2 * 50_000 / 4096,
        "the room is given back"
    );
    let a = db.files("c").into_iter().find(|f| f.expired).unwrap();
    assert_eq!((a.size, a.sha256.len()), (50_000, 64));
    let e = db.download("c", a.id).unwrap_err();
    assert_eq!(e.status, StatusCode::GONE);
    let text = whole_message(&mut db.conn, "c", 1, Format::Text).unwrap();
    assert!(
        text.ends_with("name=\"b.bin\". It is no longer on the server]\n"),
        "{text}"
    );
    let markdown = export_chat(&mut db.conn, "c", ExportFormat::Markdown, "now").unwrap();
    assert_eq!(markdown.matches(", no longer on the server)").count(), 2);
}

#[test]
fn a_database_of_version_1_is_upgraded_and_no_row_changes() {
    let mut db = populated();
    db.conn.execute_batch(TO_V1).unwrap();
    let before = every_row(&db.conn);
    let id = read_identity(&db.conn).unwrap().installation_id;
    assert_eq!(classify(&db.conn), Ok(None));
    assert_eq!(db.restart(&no_fault), Ok(false));
    assert_eq!(Some(assert_stamped(&db.conn)), id, "the same installation");
    assert_eq!(every_row(&db.conn), before);
    db.send(db.with_file("c", BUILDER, "a.bin", b"a"));
    assert_eq!(db.files("c").len(), 1);
    // The tables of an upgraded database are those of a new one.
    let new = TestDb::open(Synchronous::Normal);
    assert_eq!(definitions(&db.conn), definitions(&new.conn));
}

/// On a full disk an older database works as before the upgrade; it is
/// upgraded once there is room.
#[test]
fn the_upgrade_waits_for_room() {
    let mut db = populated();
    db.conn.execute_batch(TO_V1).unwrap();
    db.conn.execute_batch("VACUUM;").unwrap();
    let before = every_row(&db.conn);
    assert_eq!(db.restart(&no_growth), Ok(true), "the upgrade waits");
    assert_eq!(read_identity(&db.conn).unwrap().schema_version, 1);
    assert!(
        !has_attachments_table(&db.conn).unwrap(),
        "nothing half-done"
    );
    assert_eq!(
        pragma(&db.conn, "application_id"),
        WIREROOST_APPLICATION_ID as i64
    );

    // Everything that reads works, and a file is refused as for a full disk.
    assert_eq!(db.history_len("c"), 2);
    assert!(db.files("c").is_empty());
    assert_eq!(
        db.download("c", 1).unwrap_err().status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(expire_attachments(&mut db.conn, "9999", 50).unwrap(), 0);
    let m = db.with_file("c", LAB, "a.bin", b"a");
    let e = refused(post(&mut db.conn, m));
    assert_eq!(e.status, StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(every_row(&db.conn), before);
    assert!(export_chat(&mut db.conn, "c", ExportFormat::Jsonl, "now").is_ok());
    // A key used before the upgrade is known, with and without a file.
    assert_eq!(delete_chat(&mut db.conn, "d").unwrap(), 1);

    let _ = db.count("PRAGMA max_page_count = 1073741823");
    assert!(finish_startup(&mut db.conn));
    assert_stamped(&db.conn);
    db.send(db.with_file("c", LAB, "a.bin", b"a"));
}

/// Deleted by hand from a database that stays at the current version.
#[test]
fn a_deleted_table_is_made_again() {
    let mut db = populated();
    let id = assert_stamped(&db.conn);
    db.conn.execute_batch("DROP TABLE attachments").unwrap();
    assert_eq!(db.restart(&no_fault), Ok(false));
    assert_eq!(assert_stamped(&db.conn), id);
    db.send(db.with_file("c", LAB, "a.bin", b"a"));
}

#[test]
fn a_table_of_attachments_in_another_shape_is_refused() {
    let with = |definition: &str| {
        format!("DROP TABLE attachments; CREATE TABLE attachments ({definition});")
    };
    let columns = "message_id INTEGER, chat TEXT, name TEXT, size INTEGER, sha256 TEXT, \
                   ts TEXT, stored INTEGER";
    for (change, why) in [
        (
            with(&format!("id INTEGER PRIMARY KEY, {columns}, data BLOB")),
            "attachments.id is not AUTOINCREMENT",
        ),
        (
            with(&format!("id INT PRIMARY KEY, {columns}, data BLOB")),
            "attachments.id is not the INTEGER PRIMARY KEY",
        ),
        (
            with(&format!("id INTEGER PRIMARY KEY AUTOINCREMENT, {columns}")),
            "attachments has no column data",
        ),
        (
            with(&format!(
                "id INTEGER PRIMARY KEY AUTOINCREMENT, {columns}, data TEXT"
            )),
            "attachments.data is declared",
        ),
        (
            "CREATE UNIQUE INDEX one_name ON attachments (name);".to_owned(),
            "unique index one_name",
        ),
        (
            "DROP INDEX attachments_chat; CREATE INDEX attachments_chat ON messages (chat);"
                .to_owned(),
            "attachments_chat is not an index of the table attachments",
        ),
    ] {
        let mut db = populated();
        rollback_journal(&db);
        refused_unchanged(&mut db, &change, &[why]);
    }
}

#[test]
fn a_backup_holds_the_files() {
    let mut db = populated();
    let data = bytes(700_000);
    db.send(db.with_file("c", BUILDER, "a.bin", &data));
    db.send(db.with_file("c", BUILDER, "old.bin", b"old"));
    db.conn
        .execute(
            "UPDATE attachments SET ts = '2000' WHERE name = 'old.bin'",
            [],
        )
        .unwrap();
    assert_eq!(expire_attachments(&mut db.conn, "2001", 50).unwrap(), 1);
    let out = db.dir.join("copy.db");
    backup_file(&db.path(), &out).unwrap();
    let line = check_db(&out, true).unwrap();
    assert!(
        line.contains("messages in 2 chats, 1 attachments)"),
        "{line}"
    );
    // Restored: the server starts on the copy and gives the same bytes.
    let (conn, unfinished) = open_database(&out, Synchronous::Normal, &no_fault).unwrap();
    assert!(!unfinished);
    let files = db.files("c");
    let old = std::mem::replace(&mut db.conn, conn);
    assert_eq!(db.files("c"), files);
    let a = files.iter().find(|f| f.name == "a.bin").unwrap();
    assert!(db.download("c", a.id).unwrap() == data);
    drop(old);
}

#[test]
fn check_tells_what_a_start_will_do_to_the_database() {
    let mut db = populated();
    let path = db.path();
    let mut remark = |change: &str| {
        db.conn.execute_batch(change).unwrap();
        rollback_journal(&db);
        let sha = file_sha(&path);
        let said = schema_remark(&path);
        assert_eq!(file_sha(&path), sha);
        db.restart(&no_fault).ok();
        said
    };
    assert_eq!(remark(""), None);
    let said = remark(TO_V1).unwrap();
    assert!(
        said.contains("from schema version 1 to 2") && said.contains("backup"),
        "{said}"
    );
    assert_eq!(remark(""), None, "the restart upgraded it");
    let missing = db.dir.join("missing.db");
    assert_eq!(schema_remark(&missing), None);
    assert!(!missing.exists());
    let newer = db.dir.join("newer.db");
    changed_copy(&path, &newer, "PRAGMA user_version = 3;");
    assert!(schema_remark(&newer).unwrap().contains("schema version 3"));
}

/// The version is that of the last transaction, also when it is only in the
/// write-ahead log, as it is while a server runs.
#[test]
fn check_reads_the_version_next_to_a_running_server() {
    let old = Some("from schema version 1 to 2");
    let db = populated();
    let path = db.path();
    let log = with_suffix(&path, "-wal");
    let look = |db: &TestDb, in_log: bool, says: Option<&str>| {
        let before = (file_sha(&path), file_sha(&log));
        let said = schema_remark(&path);
        assert_eq!((file_sha(&path), file_sha(&log)), before);
        assert_ne!(std::fs::metadata(&log).unwrap().len(), 0);
        assert_eq!(first_page_in_log(&log).unwrap().is_some(), in_log);
        match says {
            Some(words) => assert!(said.as_deref().unwrap_or("").contains(words), "{said:?}"),
            None => assert_eq!(said, None),
        }
        // SQLite itself sees the same.
        let version = rows(&db.conn, "PRAGMA user_version");
        assert_eq!(format!("{version:?}").contains('1'), says == old);
    };
    db.conn
        .execute_batch("PRAGMA wal_autocheckpoint = 0; PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();
    // The change to version 1 is in the log alone; the file has version 2.
    db.conn.execute_batch(TO_V1).unwrap();
    look(&db, true, old);
    // Not what a transaction that was not finished wrote.
    db.conn
        .execute_batch(
            "PRAGMA cache_size = 1; PRAGMA cache_spill = 1; BEGIN; PRAGMA user_version = 3;
             CREATE TABLE filler (x); INSERT INTO filler
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 300)
             SELECT randomblob(3000) FROM n;",
        )
        .unwrap();
    assert!(
        std::fs::metadata(&log).unwrap().len() > 500_000,
        "the transaction has spilled into the log"
    );
    let said = schema_remark(&path);
    assert!(said.unwrap().contains("from schema version 1 to 2"));
    db.conn.execute_batch("ROLLBACK;").unwrap();
    // Version 1 is in the file, and the log begins anew over the old one:
    // 0.3.3 at work. Its first transaction does not touch the first page.
    db.conn
        .execute_batch("PRAGMA wal_checkpoint(RESTART); UPDATE cursors SET skipped = skipped + 1;")
        .unwrap();
    look(&db, false, old);
    // The upgrade is in the log alone.
    db.conn
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();
    db.conn.execute_batch("PRAGMA user_version = 2;").unwrap();
    look(&db, true, None);
}

#[test]
fn the_queries_use_the_indexes() {
    let mut db = TestDb::open(Synchronous::Normal);
    db.send(db.with_file("c", LAB, "a.bin", b"a"));
    for (sql, index) in [
        (
            crate::db::attachments::KEPT,
            "COVERING INDEX attachments_stored",
        ),
        (
            &crate::db::attachments::KEPT_OF_ONE.replace("?1", "'a'"),
            "SEARCH a USING INDEX attachments_stored (stored=?)",
        ),
        (
            &crate::db::attachments::KEPT_OF_ONE.replace("?1", "'a'"),
            "SEARCH m USING INTEGER PRIMARY KEY",
        ),
        (
            "SELECT id FROM attachments WHERE stored = 1 AND ts < 'x' ORDER BY ts LIMIT 5",
            "COVERING INDEX attachments_stored",
        ),
        (
            "SELECT name FROM attachments WHERE message_id = 1 ORDER BY id",
            "INDEX attachments_message",
        ),
        (
            "SELECT name FROM attachments WHERE chat = 'c' AND id < 9 ORDER BY id DESC",
            "INDEX attachments_chat",
        ),
    ] {
        let plan = rows(&db.conn, &format!("EXPLAIN QUERY PLAN {sql}"));
        let plan = format!("{plan:?}");
        assert!(
            plan.contains(index) && !plan.contains("TEMP B-TREE"),
            "{sql}: {plan}"
        );
    }
}
