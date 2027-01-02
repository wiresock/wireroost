//! What `/health` and `/metrics` ask of the database.

use super::*;
use crate::db::attachments::kept_bytes;
use crate::db::monitor::{
    FULL_BELOW, UNANSWERED_SQL, UNANSWERED_SQL_UNINDEXED, unanswered_requests,
};

const MB: u64 = 1024 * 1024;

#[test]
fn the_disk_is_ok_low_or_full() {
    let state = |free, reusable, min_free| Space::of(free, reusable, min_free).disk_state();
    let threshold = 200 * MB;
    assert_eq!(state(threshold, 0, threshold), Disk::Ok);
    assert_eq!(state(threshold - 1, 0, threshold), Disk::Low);
    // What deleted chats left inside the file counts, as for a message.
    assert_eq!(state(50 * MB, 150 * MB, threshold), Disk::Ok);
    assert_eq!(state(FULL_BELOW, 300 * MB, threshold), Disk::Low);
    assert_eq!(state(FULL_BELOW - 1, 300 * MB, threshold), Disk::Full);
    // Without a threshold messages are taken to the last byte.
    assert_eq!(state(FULL_BELOW, 0, 0), Disk::Ok);
    assert_eq!(state(0, 0, 0), Disk::Full);
    let silent = Space {
        usable: None,
        reusable: 0,
        disk: None,
        low: false,
    };
    assert_eq!(silent.disk_state(), Disk::Ok);
}

#[test]
fn the_database_answers_while_it_has_its_messages() {
    let db = TestDb::open(Synchronous::Normal);
    assert!(answers(&db.conn).is_ok(), "an empty one too");
    db.conn.execute_batch("DROP TABLE messages").unwrap();
    assert!(answers(&db.conn).is_err());
}

/// The count is that of the list of `GET /requests`, with the index of
/// replies and without it, and a budget limits how far back it goes.
#[test]
fn unanswered_requests_are_those_of_the_list() {
    let mut db = TestDb::open(Synchronous::Normal);
    assert_eq!(unanswered_requests(&db.conn, 10), Ok(0));
    let to_lab = db.send(request_to(&db, "a", BUILDER, Some(LAB), "answered"));
    let other = db.send(request_to(&db, "a", BUILDER, Some(LAB), "by another"));
    let own = db.send(request_to(&db, "b", BUILDER, None, "by its sender"));
    let any = db.send(request_to(&db, "b", BUILDER, None, "by anyone"));
    db.send(request_to(&db, "b", LAB, Some(BUILDER), "not at all"));
    db.send(db.message("b", LAB, "no request"));
    db.send(reply(&db, "a", LAB, Some(to_lab)));
    db.send(reply(&db, "a", "mac/reviewer", Some(other)));
    db.send(reply(&db, "b", BUILDER, Some(own)));
    db.send(reply(&db, "b", "mac/reviewer", Some(any)));
    for indexed in [true, false] {
        if !indexed {
            db.conn
                .execute_batch("DROP INDEX messages_requests; DROP INDEX messages_replies;")
                .unwrap();
        }
        let listed = requests(&mut db.conn, &all_requests()).unwrap().0.len();
        assert_eq!(listed, 3);
        assert_eq!(unanswered_requests(&db.conn, 10), Ok(3), "{indexed}");
        // The newest two: one was answered by somebody else.
        assert_eq!(unanswered_requests(&db.conn, 2), Ok(1), "{indexed}");
    }
}

#[test]
fn unanswered_requests_use_the_indexes() {
    let db = TestDb::open(Synchronous::Normal);
    let plan = |sql: &str| -> String {
        let mut st = db
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let rows = st.query_map([1], |r| r.get::<_, String>(3)).unwrap();
        rows.map(Result::unwrap).collect::<Vec<_>>().join("\n")
    };
    let indexed = plan(UNANSWERED_SQL);
    assert!(
        indexed.contains("SEARCH m USING INDEX messages_requests")
            || indexed.contains("SEARCH m USING COVERING INDEX messages_requests"),
        "{indexed}"
    );
    assert!(
        indexed.contains("SEARCH r USING INDEX messages_replies"),
        "{indexed}"
    );
    // One pass over the replies, not one for each request.
    let unindexed = plan(UNANSWERED_SQL_UNINDEXED);
    assert!(!unindexed.contains("CORRELATED"), "{unindexed}");
}

#[test]
fn gauges_measure_the_file_and_the_attachments() {
    let mut db = TestDb::open(Synchronous::Normal);
    let before = gauges(&db.conn).unwrap();
    assert_eq!(
        (before.unanswered_requests, before.attachment_bytes),
        (0, 0)
    );
    assert!(before.database_bytes > 0 && before.database_bytes.is_multiple_of(1024));
    let mut m = db.message("c", LAB, "see the file");
    m.attachment = Some(NewAttachment {
        name: "a.bin".into(),
        sha256: crate::util::sha256_hex(&[7; 300_000]),
        data: vec![7; 300_000],
        total_limit: MB,
        sender_limit: MB,
    });
    db.send(m);
    let after = gauges(&db.conn).unwrap();
    assert_eq!(after.attachment_bytes, 300_000);
    assert!(after.database_bytes >= 300_000, "{after:?}");
    // A database that could not be upgraded yet has no such table.
    db.conn.execute_batch("DROP TABLE attachments").unwrap();
    assert_eq!(kept_bytes(&db.conn), Ok(0));
}
