//! The files that messages carry (A9).
//!
//! A file is a row of `attachments` with its bytes in the row, in the same
//! database as the message it came with. So a message and its file are
//! written in one transaction and deleted in one, and a backup, which is a
//! copy of the database, has the files as they were at the same moment. It
//! is a way for small files only: everything here goes through the one
//! database thread, and each file is written twice, to the write-ahead log
//! and then to the database.
//!
//! The table came with schema version 2. A database from before it that
//! starts on a full disk works without the table until there is room (see
//! `stamp_schema_version`), so everything that reads looks whether it is
//! there.

use super::*;
use crate::attachment::MIB;
use rusqlite::MAIN_DB;

/// `stored` is 1 while the bytes are kept in `data`. Once a file is older
/// than the configuration allows, its bytes go (`data` is NULL and `stored`
/// is 0) and the row stays with the message: its name, size and SHA-256 are
/// still a part of what was said. `chat` and `ts` are those of the message.
pub(super) const ATTACHMENTS_TABLE: &str = "CREATE TABLE IF NOT EXISTS attachments (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    message_id INTEGER NOT NULL,
    chat       TEXT NOT NULL,
    name       TEXT NOT NULL,
    size       INTEGER NOT NULL,
    sha256     TEXT NOT NULL,
    ts         TEXT NOT NULL,
    stored     INTEGER NOT NULL,
    data       BLOB
);
CREATE INDEX IF NOT EXISTS attachments_message ON attachments (message_id);
CREATE INDEX IF NOT EXISTS attachments_chat ON attachments (chat, id);
-- The sum of the sizes and the search for old files read this alone.
CREATE INDEX IF NOT EXISTS attachments_stored ON attachments (stored, ts, size);";

/// Whether the table is there; its indexes were made with it.
pub(super) fn has_attachments_table(conn: &Connection) -> rusqlite::Result<bool> {
    has_table(conn, "attachments")
}

/// A file that comes with a new message.
pub struct NewAttachment {
    /// The name it is kept under (`attachment::safe_name`).
    pub name: String,
    pub sha256: String,
    pub data: Vec<u8>,
    /// The most that all the files may take together, in bytes.
    pub total_limit: u64,
    /// How many of them may come from one participant (`Limits::total_of_one`).
    pub sender_limit: u64,
}

/// A file as the answers name it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Attachment {
    pub id: i64,
    pub name: String,
    pub size: i64,
    pub sha256: String,
    /// The file was older than the server keeps files: it is not there any more.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub expired: bool,
    /// Where it is downloaded from.
    pub url: String,
}

impl Attachment {
    fn read(r: &rusqlite::Row<'_>, chat: &str) -> rusqlite::Result<Attachment> {
        let id = r.get(0)?;
        Ok(Attachment {
            id,
            name: r.get(1)?,
            size: r.get(2)?,
            sha256: r.get(3)?,
            expired: r.get::<_, i64>(4)? == 0,
            url: format!("/c/{chat}/attachments/{id}"),
        })
    }
}

/// The columns `Attachment::read` takes.
const COLUMNS: &str = "a.id, a.name, a.size, a.sha256, a.stored";

/// The files of one message.
fn of_message(conn: &Connection, chat: &str, message: i64) -> rusqlite::Result<Vec<Attachment>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM attachments a WHERE a.message_id = ?1 ORDER BY a.id"
    ))?;
    stmt.query_map([message], |r| Attachment::read(r, chat))?
        .collect()
}

/// The files of a message that was just written or is repeated.
pub fn attachments_of(
    conn: &mut Connection,
    chat: &str,
    message: i64,
) -> Result<Vec<Attachment>, ApiError> {
    if !has_attachments_table(conn)? {
        return Ok(Vec::new());
    }
    Ok(of_message(conn, chat, message)?)
}

/// Gives each message of a page its files.
pub(super) fn add_attachments(conn: &Connection, rows: &mut [Row]) -> rusqlite::Result<()> {
    if rows.is_empty() || !has_attachments_table(conn)? {
        return Ok(());
    }
    for row in rows {
        row.attachments = of_message(conn, &row.chat, row.id)?;
    }
    Ok(())
}

/// Whether the message saved under an `Idempotency-Key` carries what the
/// repeated request brings: the same file under the same name, or none. The
/// name and the SHA-256 stay when the file itself has expired.
pub(super) fn same_attachment(
    conn: &Connection,
    message: i64,
    brought: Option<&NewAttachment>,
) -> rusqlite::Result<bool> {
    if !has_attachments_table(conn)? {
        return Ok(brought.is_none());
    }
    let saved = conn
        .query_row(
            "SELECT name, sha256 FROM attachments WHERE message_id = ?1 ORDER BY id",
            [message],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    Ok(match (saved, brought) {
        (None, None) => true,
        (Some((name, sha256)), Some(new)) => name == new.name && sha256 == new.sha256,
        _ => false,
    })
}

/// Bytes as MiB with one digit after the point, for a message to a person.
fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / MIB as f64)
}

/// How many bytes the files on the server take.
pub(super) const KEPT: &str = "SELECT COALESCE(SUM(size), 0) FROM attachments WHERE stored = 1";

/// The same as a number; 0 without the table.
pub(super) fn kept_bytes(conn: &Connection) -> rusqlite::Result<u64> {
    if !has_attachments_table(conn)? {
        return Ok(0);
    }
    let kept: i64 = conn.query_row(KEPT, [], |r| r.get(0))?;
    Ok(kept.max(0) as u64)
}

/// How many of them came from one participant. `CROSS JOIN` has SQLite go
/// through the files and look up the message of each, not the other way
/// round: there are far fewer files than messages.
pub(super) const KEPT_OF_ONE: &str = "SELECT COALESCE(SUM(a.size), 0)
     FROM attachments a CROSS JOIN messages m ON m.id = a.message_id
     WHERE a.stored = 1 AND m.sender = ?1";

/// Decides whether a new file of `sender` may be stored. Called in the transaction of
/// its message, before anything is written.
///
/// The file goes to the write-ahead log and then to the database file, so
/// the disk has to take it twice, on top of what a message needs
/// (`Space::has_room_for`).
pub(super) fn check_room(
    conn: &Connection,
    storage: &Storage,
    space: &Space,
    sender: &str,
    new: &NewAttachment,
) -> Result<(), ApiError> {
    let refused = |why: String| Err(ApiError::new(StatusCode::INSUFFICIENT_STORAGE, why));
    let size = new.data.len() as u64;
    if !has_attachments_table(conn)? || !space.has_room_for(size, storage.min_free) {
        return refused(
            "not enough free space on the server disk for this file: nothing was stored, \
             messages without a file may still be accepted"
                .into(),
        );
    }
    let kept = kept_bytes(conn)?;
    if kept.saturating_add(size) > new.total_limit {
        return refused(format!(
            "the files on this server take {} of the {} they may take together \
             (attachment_total_mb), and this one of {} does not fit: nothing was stored. Room \
             appears when the owner deletes a chat with files or raises the limit",
            mib(kept),
            mib(new.total_limit),
            mib(size)
        ));
    }
    // Nobody can go over the limit of one participant while all the files
    // together are within it, so the sum by sender is seldom needed.
    if kept.saturating_add(size) > new.sender_limit {
        let theirs = conn.query_row(KEPT_OF_ONE, [sender], |r| r.get::<_, i64>(0))?;
        let theirs = theirs.max(0) as u64;
        if theirs.saturating_add(size) > new.sender_limit {
            return refused(format!(
                "the files that '{sender}' sent take {} of the {} that one participant may take \
                 on this server (half of attachment_total_mb), and this one of {} does not fit: \
                 nothing was stored. Room appears when the owner deletes a chat with these files \
                 or raises the limit",
                mib(theirs),
                mib(new.sender_limit),
                mib(size)
            ));
        }
    }
    Ok(())
}

/// Writes the file of the message `message`, in its transaction.
pub(super) fn insert(
    conn: &Connection,
    chat: &str,
    message: i64,
    ts: &str,
    new: &NewAttachment,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO attachments (message_id, chat, name, size, sha256, ts, stored, data)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)",
        params![
            message,
            chat,
            new.name,
            new.data.len() as i64,
            new.sha256,
            ts,
            new.data
        ],
    )?;
    Ok(())
}

/// Deletes the files of a chat, in the transaction that deletes the chat.
pub(super) fn delete_of_chat(conn: &Connection, chat: &str) -> rusqlite::Result<()> {
    if has_attachments_table(conn)? {
        conn.execute("DELETE FROM attachments WHERE chat = ?1", [chat])?;
    }
    Ok(())
}

/// A file in the list of the files of a chat.
#[derive(Serialize)]
pub struct ListedAttachment {
    #[serde(flatten)]
    pub file: Attachment,
    /// The message it came with, who sent it and when.
    pub message: i64,
    pub from: String,
    pub ts: String,
}

/// The files of a chat, newest first, `limit` of them, from before the ID
/// `before`; and whether there are older ones.
pub fn attachments(
    conn: &mut Connection,
    chat: &str,
    before: Option<i64>,
    limit: usize,
) -> Result<(Vec<ListedAttachment>, bool), ApiError> {
    if last_id_of(conn, chat)?.is_none() {
        return Err(ApiError::not_found(format!("chat '{chat}' does not exist")));
    }
    if !has_attachments_table(conn)? {
        return Ok((Vec::new(), false));
    }
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS}, a.message_id, m.sender, a.ts
         FROM attachments a JOIN messages m ON m.id = a.message_id
         WHERE a.chat = ?1 AND a.id < ?2 ORDER BY a.id DESC LIMIT ?3"
    ))?;
    let mut list = stmt
        .query_map(
            params![chat, before.unwrap_or(i64::MAX), limit as i64 + 1],
            |r| {
                Ok(ListedAttachment {
                    file: Attachment::read(r, chat)?,
                    message: r.get(5)?,
                    from: r.get(6)?,
                    ts: r.get(7)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = list.len() > limit;
    list.truncate(limit);
    Ok((list, more))
}

/// How much of a file one read takes: a download holds this much in memory,
/// and the database thread serves other requests between the reads.
pub(super) const ATTACHMENT_PART: usize = 256 * 1024;

/// Begins the download of a file: what it is, and its first part. `404` when
/// the chat has no such file, `410` when it was there and has expired.
pub fn attachment(
    conn: &mut Connection,
    chat: &str,
    id: i64,
) -> Result<(Attachment, Vec<u8>), ApiError> {
    // In one transaction, so that the file cannot expire in between.
    let tx = conn.transaction()?;
    let found = if has_attachments_table(&tx)? {
        tx.query_row(
            &format!("SELECT {COLUMNS} FROM attachments a WHERE a.chat = ?1 AND a.id = ?2"),
            params![chat, id],
            |r| Attachment::read(r, chat),
        )
        .optional()?
    } else {
        None
    };
    let Some(file) = found else {
        return Err(ApiError::not_found(format!(
            "chat '{chat}' has no attachment {id}"
        )));
    };
    if file.expired {
        return Err(ApiError::new(
            StatusCode::GONE,
            format!(
                "attachment {id} is no longer on the server, which keeps files for a limited \
                 time: ask its sender to send it again"
            ),
        ));
    }
    // The row was there a moment ago, in this very transaction.
    let part = attachment_part(&tx, id, 0)?.unwrap_or_default();
    Ok((file, part))
}

/// The part of a file that begins at `offset`: `ATTACHMENT_PART` bytes, or
/// what is left. `None` when the file is not there any more, because its chat
/// was deleted or it has expired: IDs are never given again, so it cannot be
/// another file.
pub fn attachment_part(
    conn: &Connection,
    id: i64,
    offset: u64,
) -> Result<Option<Vec<u8>>, ApiError> {
    use std::io::{Read, Seek, SeekFrom};
    let there = conn
        .prepare_cached("SELECT 1 FROM attachments WHERE id = ?1 AND stored = 1")?
        .exists([id])?;
    if !there {
        return Ok(None);
    }
    let mut data = conn.blob_open(MAIN_DB, "attachments", "data", id, true)?;
    let mut part = Vec::new();
    data.seek(SeekFrom::Start(offset))
        .and_then(|_| {
            data.by_ref()
                .take(ATTACHMENT_PART as u64)
                .read_to_end(&mut part)
        })
        .map_err(|e| {
            tracing::error!(error = %e, "could not read an attachment");
            ApiError::unavailable("temporary storage error, try again later")
        })?;
    Ok(Some(part))
}

/// Removes the bytes of the files that came before `before`, the oldest
/// first, at most `limit` of them; returns how many. The rows stay, with the
/// name, the size and the SHA-256.
pub fn expire_attachments(
    conn: &mut Connection,
    before: &str,
    limit: usize,
) -> Result<usize, ApiError> {
    if !has_attachments_table(conn)? {
        return Ok(0);
    }
    Ok(conn.execute(
        "UPDATE attachments SET data = NULL, stored = 0
         WHERE id IN (SELECT id FROM attachments WHERE stored = 1 AND ts < ?1
                      ORDER BY ts LIMIT ?2)",
        params![before, limit as i64],
    )?)
}
