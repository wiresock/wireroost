//! What `GET /health` and `GET /metrics` ask of the database and of its disk.
//! Everything here only reads, so it works on a full disk.

use super::*;

/// With less than this free on the disk itself it counts as full: the write
/// of an acknowledgement, a few pages of the write-ahead log, may then fail.
pub(super) const FULL_BELOW: u64 = 1024 * 1024;

/// The state of the disk in one word, as `GET /health` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disk {
    /// New messages are taken.
    Ok,
    /// Below the free-space threshold: new messages are refused, everything
    /// else works.
    Low,
    /// Next to nothing is free: acknowledgements may not be recorded either.
    Full,
}

impl Disk {
    pub fn word(self) -> &'static str {
        match self {
            Disk::Ok => "ok",
            Disk::Low => "low",
            Disk::Full => "full",
        }
    }
}

impl Space {
    /// A disk that does not tell its free space is `Ok`: messages are taken
    /// then (see `Storage::space`).
    pub fn disk_state(&self) -> Disk {
        match self.disk {
            Some(free) if free < FULL_BELOW => Disk::Full,
            _ if self.low => Disk::Low,
            _ => Disk::Ok,
        }
    }
}

impl Storage {
    /// The state of the disk without asking the database, which does not
    /// answer: the space inside its file is not counted.
    pub fn disk_state_alone(&self) -> Disk {
        free_bytes(&self.dir).map_or(Disk::Ok, |free| {
            Space::of(free, 0, self.min_free).disk_state()
        })
    }
}

/// Whether the database answers: the messages can be read.
pub fn answers(conn: &Connection) -> rusqlite::Result<()> {
    conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM messages)")?
        .query_row([], |_| Ok(()))
}

/// The gauges of `GET /metrics` that come from the database.
#[derive(Debug, PartialEq, Eq)]
pub struct Gauges {
    /// Among the newest `REQUESTS_BUDGET` requests.
    pub unanswered_requests: u64,
    /// The database file, with the pages in it that are free for reuse and
    /// without the write-ahead log.
    pub database_bytes: u64,
    /// The files of messages, as `attachment_total_mb` counts them.
    pub attachment_bytes: u64,
}

/// How many of the requests from the ID ?1 on have no answer. The conditions
/// are those of `REQUESTS_SQL`. No text is read: a request can hold a
/// megabyte of it.
pub(super) const UNANSWERED_SQL: &str = "SELECT COUNT(*) FROM messages m
     WHERE m.kind = 'request' AND m.id >= ?1
       AND NOT EXISTS (
           SELECT 1 FROM messages r
           WHERE r.reply_to = m.id AND r.sender <> m.sender
             AND (m.recipient IS NULL OR r.sender = m.recipient))";

/// The same for a database without the index of replies (see
/// `REQUESTS_SQL_UNINDEXED`).
pub(super) const UNANSWERED_SQL_UNINDEXED: &str = "WITH answered (id) AS (
         SELECT r.reply_to FROM messages r JOIN messages q ON q.id = r.reply_to
         WHERE r.reply_to IS NOT NULL AND q.kind = 'request' AND r.sender <> q.sender
           AND (q.recipient IS NULL OR r.sender = q.recipient))
     SELECT COUNT(*) FROM messages m
     WHERE m.kind = 'request' AND m.id >= ?1
       AND m.id NOT IN (SELECT id FROM answered)";

/// The requests without an answer among the newest `budget` requests.
pub(super) fn unanswered_requests(conn: &Connection, budget: usize) -> rusqlite::Result<u64> {
    let oldest: Option<i64> = conn
        .prepare_cached(
            "SELECT MIN(id) FROM (SELECT id FROM messages
             WHERE kind = 'request' ORDER BY id DESC LIMIT ?1)",
        )?
        .query_row([budget as i64], |r| r.get(0))?;
    let Some(oldest) = oldest else {
        return Ok(0);
    };
    let sql = if replies_are_indexed(conn)? {
        UNANSWERED_SQL
    } else {
        UNANSWERED_SQL_UNINDEXED
    };
    conn.prepare_cached(sql)?
        .query_row([oldest], |r| r.get::<_, i64>(0))
        .map(|n| n.max(0) as u64)
}

pub fn gauges(conn: &Connection) -> rusqlite::Result<Gauges> {
    let pragma = |name: &str| -> rusqlite::Result<u64> {
        conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0))
            .map(|n| n.max(0) as u64)
    };
    Ok(Gauges {
        unanswered_requests: unanswered_requests(conn, REQUESTS_BUDGET)?,
        database_bytes: pragma("page_count")?.saturating_mul(pragma("page_size")?),
        attachment_bytes: attachments::kept_bytes(conn)?,
    })
}
