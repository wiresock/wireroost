//! Storage. A dedicated thread owns the SQLite connection; handlers
//! send it short operations through a bounded queue and await the reply
//! asynchronously, so blocking SQLite calls do not occupy Tokio threads.

use crate::config::{StartAt, Synchronous};
use crate::error::{ApiError, is_disk_full};
use crate::names::{COMMAND, PRODUCT};
use crate::text::{self, Format};
use crate::util::{ChatScope, free_bytes, now_ts, random_hex, truncate_utf8};
use axum::http::StatusCode;
use rusqlite::config::DbConfig;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::Serialize;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::{mpsc, oneshot};

mod attachments;
mod monitor;
use attachments::{ATTACHMENTS_TABLE, add_attachments, has_attachments_table, same_attachment};
pub use attachments::{
    Attachment, ListedAttachment, NewAttachment, attachment, attachment_part, attachments,
    attachments_of, expire_attachments,
};
pub use monitor::{Disk, Gauges, answers, gauges};

/// Limit of a serialized page of history or new messages.
pub const PAGE_BUDGET: usize = 64 * 1024;
/// The smallest page limit that can be requested with `max_bytes`.
/// The preview of a large message (2 KiB of text, up to six bytes per byte in
/// JSON, up to three as plain text) always fits into such a page together with
/// the other fields.
pub const MIN_PAGE_BUDGET: usize = 16 * 1024;
/// Reserve for the envelope `{"messages":[...],"skipped":{...},"last_id":...,"has_more":...}`
/// of a JSON page, and for the last line of a plain-text page of the history.
const ENVELOPE_RESERVE: usize = 192;
/// Preview of a large message.
pub const PREVIEW_BYTES: usize = 2 * 1024;
/// Body of one message.
pub const MAX_BODY: usize = 1024 * 1024;

type Job = Box<dyn FnOnce(&mut Connection) + Send + 'static>;

#[derive(Clone)]
pub struct Db {
    tx: mpsc::Sender<Job>,
    /// Participants whose stored status is to be deleted. A reload of the
    /// configuration runs outside Tokio and cannot wait for the queue, so it
    /// leaves the names here; the database thread deletes them before its
    /// next job, so the delete comes before any status written after it.
    forgotten: Arc<Mutex<Vec<String>>>,
    /// The schema version and the installation ID as they are in the database.
    /// Read at start-up, and again when the upkeep stamps a database that
    /// start-up could not stamp for lack of space.
    identity: Arc<Mutex<Identity>>,
    /// The database path as the configuration gives it: a backup copy is
    /// made next to the file it leads to.
    path: PathBuf,
}

impl Db {
    /// Opens the database and starts the thread that owns the connection.
    ///
    /// The thread ends, and SQLite closes the database, once every copy of the
    /// returned `Db` is dropped. The second value lets the caller wait for
    /// that: a server that exits earlier leaves the WAL not folded back into
    /// the database file.
    pub fn open(
        path: &Path,
        sync: Synchronous,
    ) -> Result<(Db, std::thread::JoinHandle<()>), String> {
        Db::start(path, sync, &|_, _| Ok(()), UPKEEP_RETRY)
    }

    /// `open` with the upkeep retried every `retry`: for tests.
    #[cfg(test)]
    pub fn open_retrying_every(
        path: &Path,
        sync: Synchronous,
        retry: std::time::Duration,
    ) -> Result<(Db, std::thread::JoinHandle<()>), String> {
        Db::start(path, sync, &|_, _| Ok(()), retry)
    }

    fn start(
        path: &Path,
        sync: Synchronous,
        prepare: Prepare<'_>,
        retry: std::time::Duration,
    ) -> Result<(Db, std::thread::JoinHandle<()>), String> {
        let (conn, unfinished) = open_database(path, sync, prepare)?;
        let removed = remove_backup_leftovers(path);
        if removed > 0 {
            tracing::info!(
                removed,
                "removed backup copies that an earlier run left next to the database"
            );
        }
        let identity =
            Arc::new(Mutex::new(read_identity(&conn).map_err(|e| {
                format!("could not read the database {}: {e}", path.display())
            })?));
        let (tx, rx) = mpsc::channel::<Job>(64);
        let forgotten = Arc::new(Mutex::new(Vec::new()));
        // Only a clock: the thread waits for the next job or for the next
        // retry of the upkeep, whichever comes first.
        let clock = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|e| format!("could not start the database thread: {e}"))?;
        let worker = Worker {
            conn,
            unfinished,
            forgotten: forgotten.clone(),
            identity: identity.clone(),
            retry,
            last_try: std::time::Instant::now(),
        };
        let thread = std::thread::Builder::new()
            .name(concat!(command_name!(), "-sqlite").into())
            .spawn(move || worker.run(rx, clock))
            .map_err(|e| format!("could not start the database thread: {e}"))?;
        Ok((
            Db {
                tx,
                forgotten,
                identity,
                path: path.to_path_buf(),
            },
            thread,
        ))
    }

    /// The database path as the configuration gives it.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The schema version and the installation ID of the database. Takes
    /// nothing from the queue: it is what start-up read, updated by the
    /// upkeep.
    pub fn identity(&self) -> Identity {
        self.identity
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Deletes the stored statuses of participants who were removed. Does not
    /// wait: the database thread does it before its next job. Works outside
    /// Tokio as well.
    pub fn forget_statuses(&self, names: Vec<String>) {
        if names.is_empty() {
            return;
        }
        self.forgotten
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(names);
        // Wakes the thread up. A full queue needs no wake-up: jobs are coming.
        let _ = self.tx.try_send(Box::new(|_| {}));
    }

    /// Completes when the database thread has ended while this `Db` is still
    /// there to ask: the thread panicked. A thread that stops in the orderly
    /// way does so after the last `Db` is dropped.
    pub async fn stopped(&self) {
        // The thread owns the receiving side of the queue, and gives it up
        // when it ends, however it ends.
        self.tx.closed().await;
    }

    /// How many operations wait for the database thread: for unit tests only.
    #[cfg(test)]
    pub fn queued(&self) -> usize {
        self.tx.max_capacity() - self.tx.capacity()
    }

    /// Runs an operation on the database thread.
    pub async fn call<T, F>(&self, f: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, ApiError> + Send + 'static,
    {
        let (otx, orx) = oneshot::channel();
        let job: Job = Box::new(move |conn| {
            let _ = otx.send(f(conn));
        });
        self.tx
            .send(job)
            .await
            .map_err(|_| ApiError::unavailable("the storage is stopped"))?;
        orx.await
            .map_err(|_| ApiError::unavailable("the storage did not answer"))?
    }
}

/// The database thread: the connection and the upkeep that waits for room.
struct Worker {
    conn: Connection,
    /// Start-up left some upkeep undone for lack of space (see `finish_startup`).
    unfinished: bool,
    forgotten: Arc<Mutex<Vec<String>>>,
    identity: Arc<Mutex<Identity>>,
    retry: std::time::Duration,
    last_try: std::time::Instant,
}

impl Worker {
    /// Runs the jobs until every `Db` is dropped. While some upkeep or a
    /// status waits for room, it is retried every `retry`, whether jobs come
    /// or not: a server that is only polled for `/agents`, which never reaches
    /// the database, still writes them once the disk has room.
    fn run(mut self, mut rx: mpsc::Receiver<Job>, clock: tokio::runtime::Runtime) {
        loop {
            let next = if self.waiting_for_room() {
                let at = self.last_try + self.retry;
                let due = tokio::time::Instant::from_std(at);
                match clock.block_on(async { tokio::time::timeout_at(due, rx.recv()).await }) {
                    Ok(job) => job,
                    Err(_) => {
                        self.upkeep();
                        continue;
                    }
                }
            } else {
                clock.block_on(rx.recv())
            };
            let Some(job) = next else { break };
            forget_now(&mut self.conn, &self.forgotten);
            job(&mut self.conn);
            if self.last_try.elapsed() >= self.retry && self.waiting_for_room() {
                self.upkeep();
            }
        }
        // A graceful stop: a removal that came after the last request, and the
        // statuses still kept in memory, get one more chance to reach the disk.
        forget_now(&mut self.conn, &self.forgotten);
        flush_statuses(&mut self.conn);
    }

    fn waiting_for_room(&self) -> bool {
        self.unfinished || has_pending_statuses(&self.conn).unwrap_or(false)
    }

    fn upkeep(&mut self) {
        self.last_try = std::time::Instant::now();
        if self.unfinished {
            self.unfinished = !finish_startup(&mut self.conn);
            // The upkeep may have stamped the schema version and stored the
            // installation ID.
            if let Ok(identity) = read_identity(&self.conn) {
                *self.identity.lock().unwrap_or_else(PoisonError::into_inner) = identity;
            }
            if !self.unfinished {
                tracing::info!("the database preparation postponed at startup is done");
            }
        }
        flush_statuses(&mut self.conn);
    }
}

/// How long a statement of the server waits for another process that holds
/// the database.
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// After a checkpoint the WAL keeps no more than this on disk.
const WAL_SIZE_LIMIT: i64 = 16 * 1024 * 1024;

/// How often the upkeep that start-up had to skip on a full disk, and the
/// statuses kept in memory, are retried (see `Worker`).
const UPKEEP_RETRY: std::time::Duration = std::time::Duration::from_secs(60);

/// How a connection is opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Access {
    /// The usual way: SQLite keeps its WAL index in a `-shm` file next to the
    /// database, so other programs can read the database while the server runs.
    Shared,
    /// For a disk with no room for the `-shm` file: SQLite keeps the WAL index
    /// in memory instead. The price is that no other program can open the
    /// database until the server stops.
    Exclusive,
}

/// Runs on a new connection before anything else touches the database. The
/// server passes a no-op; tests use it to make SQLite fail the way it does on
/// a full disk.
type Prepare<'a> = &'a dyn Fn(&Connection, Access) -> rusqlite::Result<()>;

/// Opens the database for the server. The second value is true when some
/// start-up upkeep could not be written and has to be retried later.
///
/// A database that already exists opens even with no free space at all:
/// start-up then writes nothing, reading works, and writing is refused with
/// the usual "disk full" answer until there is room again. A database that
/// does not exist yet needs room; when there is none, start-up fails and
/// leaves no file behind.
///
/// A database this server may not open (see `classify`) is refused before
/// anything is written to it. The database file stays as it was, and so do
/// its write-ahead log and its rollback journal, which hold data; SQLite
/// may make or update the shared-memory index of a write-ahead log (`-shm`)
/// to read the log, which holds none (see `classify_untouched`).
fn open_database(
    path: &Path,
    sync: Synchronous,
    prepare: Prepare<'_>,
) -> Result<(Connection, bool), String> {
    // A missing or empty file is a database that does not exist yet.
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) == 0 {
        return create_database(path, sync, prepare);
    }
    match classify_untouched(path) {
        Ok(None) => {}
        Ok(Some(why)) | Err(OpenError::Refused(why)) => return Err(why),
        Err(OpenError::Sqlite(e)) => {
            return Err(format!(
                "could not prepare the database {}: {e}",
                path.display()
            ));
        }
    }
    match connect(path, sync, Access::Shared, prepare) {
        Ok(opened) => Ok(opened),
        // Not a database this server may open: the file is left as it is.
        Err(OpenError::Refused(why)) => Err(why),
        // SQLite could not get space for its `-shm` and `-wal` files or for a
        // write. Without the `-shm` file the same database may still open.
        Err(OpenError::Sqlite(first)) if is_disk_full(&first) || side_file_failed(&first) => {
            let opened = connect(path, sync, Access::Exclusive, prepare).map_err(|e| {
                let e = match e {
                    OpenError::Refused(why) => return why,
                    OpenError::Sqlite(e) => e,
                };
                if is_disk_full(&e) {
                    format!(
                        "the database {} must be upgraded to the current schema, but there is no space left on the disk: \
                         free some space and start the server again",
                        path.display()
                    )
                } else {
                    format!("could not open the database {}: {e}", path.display())
                }
            })?;
            tracing::warn!(
                error = %first,
                "SQLite could not create its helper files: most likely there is no space left on the disk. \
                 The database is opened in exclusive mode: reading works, writing will work once \
                 space appears. Until the server restarts, other programs cannot open \
                 the database file"
            );
            Ok(opened)
        }
        Err(OpenError::Sqlite(e)) => Err(format!(
            "could not prepare the database {}: {e}",
            path.display()
        )),
    }
}

/// Why a connection could not be prepared.
enum OpenError {
    Sqlite(rusqlite::Error),
    /// The database is not one this server may open (see `classify`); the
    /// text says why and names the file.
    Refused(String),
}

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> OpenError {
        OpenError::Sqlite(e)
    }
}

fn connect(
    path: &Path,
    sync: Synchronous,
    access: Access,
    prepare: Prepare<'_>,
) -> Result<(Connection, bool), OpenError> {
    let mut conn = Connection::open(path)?;
    // Until the database is known to be ours, closing the connection, on any
    // error or refusal, must not fold a write-ahead log that someone else
    // left behind into the file. Set before anything reads the file. (A hot
    // rollback journal never gets here: `classify_untouched` refuses it.)
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    if access == Access::Exclusive {
        // Has to come before the first access to the database file: only then
        // does SQLite skip the `-shm` file altogether.
        conn.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    }
    prepare(&conn, access)?;
    // Before anything is written, the journal mode included: a database that
    // is refused stays exactly as it was.
    if let Some(refusal) = classify(&conn)? {
        return Err(OpenError::Refused(refusal.message(path)));
    }
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
    let unfinished = init(&mut conn, sync)?;
    Ok((conn, unfinished))
}

/// Classifies an existing database without opening it for writing, so that
/// a refused one keeps its file, its write-ahead log and its rollback
/// journal as they are, and a database in a directory the server may not
/// write to is refused all the same. Three cases, by the files next to it:
///
/// - A rollback journal with content (`-journal`): SQLite decides whether
///   it is hot, that is, holds a transaction a crash left unfinished. A
///   journal that is not (a `PERSIST` one, or one of a live writer) does
///   not change what the database holds. A hot one does, and only SQLite's
///   recovery, which writes to the file and deletes the journal, gives the
///   committed database: so the database is read through a plain read-only
///   connection, where SQLite refuses to recover (`SQLITE_READONLY_ROLLBACK`),
///   and a hot journal is a refusal that says how to recover by hand. The
///   server cannot know whose database it is without recovering it.
/// - A write-ahead log with content (`-wal`): `Ok(None)`, and `connect`
///   decides. It has to read the log, which keeps the changes the file does
///   not have yet; it keeps the log out of the file on close. While it reads
///   the log SQLite may make or update the shared-memory index (`-shm`),
///   which holds no data.
/// - Otherwise the file alone is the database: `immutable=1` reads it and
///   makes no side file.
fn classify_untouched(path: &Path) -> Result<Option<String>, OpenError> {
    let file = database_file(path);
    let side = |suffix: &str| {
        let mut side = file.as_os_str().to_owned();
        side.push(suffix);
        PathBuf::from(side)
    };
    let has_content = |suffix: &str| std::fs::metadata(side(suffix)).is_ok_and(|m| m.len() > 0);
    if has_content("-journal") {
        let read = Connection::open_with_flags(
            &file,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .and_then(|conn| classify(&conn));
        match read {
            Err(e) if is_hot_journal(&e) => {
                return Ok(Some(Refusal::HotJournal(side("-journal")).message(path)));
            }
            Ok(refusal) => return Ok(refusal.map(|refusal| refusal.message(path))),
            // Anything else is found again below, or by `connect`.
            Err(_) => {}
        }
    }
    if has_content("-wal") {
        return Ok(None);
    }
    let conn = Connection::open_with_flags(
        immutable_uri(&file),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    Ok(classify(&conn)?.map(|refusal| refusal.message(path)))
}

/// SQLite needs to roll back a hot journal and may not, the connection being
/// read-only.
fn is_hot_journal(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _)
        if f.extended_code.get() == rusqlite::ffi::SQLITE_READONLY_ROLLBACK)
}

/// A URI that opens `file` read-only and immutable. Every byte but the
/// unreserved ones and `/` is percent-encoded, so `?`, `#` and `%` in a
/// path stay part of it.
fn immutable_uri(file: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file:");
    for &b in file.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri.push_str("?immutable=1");
    uri
}

/// A failed write on a full disk is `SQLITE_FULL`, but for its `-shm` and
/// `-wal` files SQLite reports a failed I/O call or a file it cannot open.
fn side_file_failed(e: &rusqlite::Error) -> bool {
    use rusqlite::ErrorCode::{CannotOpen, SystemIoFailure};
    matches!(e.sqlite_error_code(), Some(SystemIoFailure | CannotOpen))
}

/// A new database with its `-wal` and `-shm` files takes well under this.
const NEW_DATABASE_ROOM: u64 = 256 * 1024;

/// Creates the database at a path that has no file or an empty one.
///
/// A start that fails must not destroy anything it did not make: the path may
/// be a symbolic link to a disk that is not mounted, and another server may be
/// creating the same database at this very moment. So nothing is opened when
/// the disk plainly has no room, and after a failure only the files this call
/// created are removed, and only when the failure was a lack of space. A link
/// is never touched, and neither is an empty file that was there before.
fn create_database(
    path: &Path,
    sync: Synchronous,
    prepare: Prepare<'_>,
) -> Result<(Connection, bool), String> {
    let no_room = || {
        format!(
            "could not create the database {}: no space left on the disk. The database file was not created; \
             free some space and start the server again",
            path.display()
        )
    };
    let file = real_location(path);
    if no_room_for_new_database(&file) {
        return Err(no_room());
    }
    // `create_new` fails when anything is already at the path, so a success
    // means the file is this call's own. Every message is in this file, so
    // only its owner may read it, whatever the umask is; SQLite gives the
    // `-wal` and `-shm` files it makes later the mode of the database file.
    // A file that is already there keeps the mode it has.
    let created = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
    {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(e) => {
            return Err(format!(
                "could not create the database {}: {e}",
                path.display()
            ));
        }
    };
    let side_files: Vec<PathBuf> = ["-wal", "-shm", "-journal"]
        .iter()
        .map(|suffix| {
            let mut side = file.as_os_str().to_owned();
            side.push(suffix);
            PathBuf::from(side)
        })
        .filter(|side| std::fs::symlink_metadata(side).is_err())
        .collect();
    connect(path, sync, Access::Shared, prepare).map_err(|e| {
        let e = match e {
            OpenError::Refused(why) => return why,
            OpenError::Sqlite(e) => e,
        };
        if !(is_disk_full(&e) || (side_file_failed(&e) && no_room_for_new_database(&file))) {
            return format!("could not create the database {}: {e}", path.display());
        }
        if created {
            for side in &side_files {
                let _ = std::fs::remove_file(side);
            }
            let _ = std::fs::remove_file(&file);
        }
        no_room()
    })
}

/// The database file itself: `path` with its symbolic links followed, also
/// when the file is not there yet. SQLite puts `-wal` and `-shm` next to it.
pub fn database_file(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| real_location(path))
}

/// The file a database path leads to. SQLite follows symbolic links and keeps
/// its `-wal` and `-shm` files next to the file itself, not next to the link.
/// The file does not have to exist.
fn real_location(path: &Path) -> PathBuf {
    let mut at = path.to_path_buf();
    // A chain longer than this is a loop; opening it fails on its own.
    for _ in 0..16 {
        let Ok(target) = std::fs::read_link(&at) else {
            break;
        };
        at = match at.parent() {
            Some(dir) => dir.join(target),
            None => target,
        };
    }
    at
}

fn no_room_for_new_database(file: &Path) -> bool {
    let dir = match file.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    free_bytes(dir).is_some_and(|free| free < NEW_DATABASE_ROOM)
}

// ---------------------------------------------------------------------------
// Schema version and installation identity

/// The schema version this build writes and reads. It is kept in `PRAGMA
/// user_version`; a database from before schema versions has 0 there.
///
/// - 1: the schema of 0.2.0 with the `meta` table;
/// - 2: the table `attachments`.
///
/// A server refuses a database of a later version than its own. An older one
/// is upgraded at start-up (`stamp_schema_version`).
pub const CURRENT_SCHEMA_VERSION: i32 = 2;

/// `PRAGMA application_id` of a WireRoost database: ASCII "WRST".
pub const WIREROOST_APPLICATION_ID: i32 = 0x5752_5354;

/// Random bytes in an installation ID: 32 hexadecimal characters.
const INSTALLATION_ID_BYTES: usize = 16;

/// Per-installation values, one row each. Today only `installation_id`; a
/// later value is a new row, not a new column.
const META_TABLE: &str = "CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;";

/// What the database says about itself, as `GET /version` reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    /// `PRAGMA user_version`: `CURRENT_SCHEMA_VERSION`, or the version an
    /// older database came with while its upgrade waits for disk space (0
    /// for one from before schema versions).
    pub schema_version: i32,
    /// Generated once, stored in `meta`, never changed. `None` only while it
    /// waits for disk space.
    pub installation_id: Option<String>,
}

/// The tables and indexes of the schema. A database from before schema
/// versions may lack some of them; one that has anything else is not ours.
/// The same holds for one at the current version that is not marked with
/// `WIREROOST_APPLICATION_ID`: this server writes the version and the mark
/// in one transaction.
const KNOWN_OBJECTS: [(&str, &str); 13] = [
    ("table", "messages"),
    ("table", "cursors"),
    ("table", "chats"),
    ("table", "statuses"),
    ("table", "meta"),
    ("table", "attachments"),
    ("index", "messages_chat_id"),
    ("index", "messages_idempotency"),
    ("index", "messages_requests"),
    ("index", "messages_replies"),
    ("index", "attachments_message"),
    ("index", "attachments_chat"),
    ("index", "attachments_stored"),
];

/// What a column holds, as SQLite derives it from the declared type (its
/// affinity). The server writes integers to the first and text to the
/// second and reads them back as such: in a column of another affinity
/// SQLite would turn one into the other, and comparisons such as
/// `MAX(acked_id, ...)` or reads of a chat named "7" would go wrong.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Holds {
    Integer,
    Text,
    /// The bytes of a file. Text or a number written there would stay what
    /// it is, but nothing else is ever written.
    Bytes,
}

/// The affinity of a declared type, by SQLite's rules (section 3.1 of
/// "Datatypes In SQLite"), reduced to the three the schema uses.
fn holds(declared: &str) -> Option<Holds> {
    let declared = declared.to_ascii_uppercase();
    if declared.contains("INT") {
        Some(Holds::Integer)
    } else if ["CHAR", "CLOB", "TEXT"]
        .iter()
        .any(|t| declared.contains(t))
    {
        Some(Holds::Text)
    } else if declared.contains("BLOB") {
        Some(Holds::Bytes)
    } else {
        None
    }
}

/// The columns of each table when the table is there, with what they hold;
/// `true` for the ones every version has. Only `messages` has to be there.
/// `cursors` may lack the columns that came after the 0.1.0 prototype
/// (`CURSOR_COLUMNS`); `create_schema` adds them. The prototype had no
/// `chats`, `statuses` and `meta` came later, and `attachments` came with
/// schema version 2. The declared types have not changed since the prototype.
/// A column of the schema: its name, what it holds, and whether every
/// version has it.
type Column = (&'static str, Holds, bool);

const SCHEMA_COLUMNS: [(&str, &[Column]); 6] = {
    use Holds::{Bytes, Integer, Text};
    [
        (
            "messages",
            &[
                ("id", Integer, true),
                ("chat", Text, true),
                ("sender", Text, true),
                ("session_id", Text, true),
                ("recipient", Text, true),
                ("kind", Text, true),
                ("reply_to", Integer, true),
                ("body", Text, true),
                ("size", Integer, true),
                ("ts", Text, true),
                ("idempotency_key", Text, true),
                ("ack_in_request", Integer, true),
            ],
        ),
        (
            "cursors",
            &[
                ("chat", Text, true),
                ("reader", Text, true),
                ("acked_id", Integer, true),
                ("start_id", Integer, false),
                ("skipped", Integer, false),
                ("skipped_to", Integer, false),
            ],
        ),
        (
            "chats",
            &[
                ("chat", Text, true),
                ("last_id", Integer, true),
                ("last_ts", Text, true),
                ("messages", Integer, true),
            ],
        ),
        (
            "statuses",
            &[
                ("name", Text, true),
                ("state", Text, true),
                ("description", Text, true),
                ("updated_at", Integer, true),
            ],
        ),
        ("meta", &[("key", Text, true), ("value", Text, true)]),
        (
            "attachments",
            &[
                ("id", Integer, true),
                ("message_id", Integer, true),
                ("chat", Text, true),
                ("name", Text, true),
                ("size", Integer, true),
                ("sha256", Text, true),
                ("ts", Text, true),
                ("stored", Integer, true),
                ("data", Bytes, true),
            ],
        ),
    ]
};

/// The tables whose rows have IDs of their own, given once and never again.
const ID_TABLES: [&str; 2] = ["messages", "attachments"];

/// The key of each table without such an ID: its primary key, the target of
/// `ON CONFLICT` (`cursors`, `chats`) and of `INSERT OR IGNORE` (`meta`),
/// and what keeps one row per name (`statuses`).
const TABLE_KEYS: [(&str, &[&str]); 4] = [
    ("cursors", &["chat", "reader"]),
    ("chats", &["chat"]),
    ("statuses", &["name"]),
    ("meta", &["key"]),
];

/// The indexes of the schema, with their table. Every version made the
/// first two together with `messages`; the lookup indexes may be missing, and
/// those of `attachments` only make lookups faster as well.
const SCHEMA_INDEXES: [(&str, &str, bool); 7] = [
    ("messages_chat_id", "messages", true),
    ("messages_idempotency", "messages", true),
    ("messages_requests", "messages", false),
    ("messages_replies", "messages", false),
    ("attachments_message", "attachments", false),
    ("attachments_chat", "attachments", false),
    ("attachments_stored", "attachments", false),
];

/// The idempotency index: unique, on these columns in this order, for the
/// messages that have a key.
const IDEMPOTENCY_COLUMNS: [&str; 3] = ["sender", "chat", "idempotency_key"];
const IDEMPOTENCY_WHERE: &str = "IDEMPOTENCY_KEY IS NOT NULL";

/// Why a database is not opened.
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    /// Made by a newer version of the server.
    Newer(i32),
    /// A schema version below zero, which no version writes.
    Negative(i32),
    /// The database of another application.
    ForeignApplication(i32),
    /// Objects the schema does not have, such as this one: its type and name.
    ForeignObjects(String, String),
    /// Objects, but no `messages` table.
    NoMessages,
    /// Nothing in it yet: a new database for `serve`, but nothing to back
    /// up or to check (see `classify_initialized`).
    Uninitialized,
    /// A table or index of the schema in another shape: what is wrong.
    Shape(String),
    /// An installation ID that is not 32 lowercase hexadecimal characters.
    BadInstallationId,
    /// A rollback journal, this one, with a transaction that a crash left
    /// unfinished: what the database holds is unknown until SQLite rolls it
    /// back, which changes the file (see `classify_untouched`).
    HotJournal(PathBuf),
}

impl Refusal {
    fn message(&self, path: &Path) -> String {
        let path = path.display();
        let not_ours = |why: &str| {
            format!(
                "the database {path} is not a {PRODUCT} database ({why}): check db_path in the configuration"
            )
        };
        match self {
            Refusal::Newer(version) => format!(
                "the database {path} has schema version {version}, but this {COMMAND} {} supports \
                 schema version {CURRENT_SCHEMA_VERSION}: upgrade {COMMAND} to a newer version to open it",
                env!("CARGO_PKG_VERSION")
            ),
            Refusal::Negative(version) => not_ours(&format!("schema version {version}")),
            Refusal::ForeignApplication(id) => {
                not_ours(&format!("application_id 0x{:08x}", *id as u32))
            }
            Refusal::ForeignObjects(kind, name) => not_ours(&format!(
                "it holds objects that {PRODUCT} does not use, such as the {kind} {name}"
            )),
            Refusal::NoMessages => not_ours("it has no messages table"),
            Refusal::Uninitialized => format!(
                "the database {path} is an uninitialized SQLite database: it has no tables, so it \
                 does not contain the {PRODUCT} schema, which {COMMAND} serve creates on its first \
                 start. Check the path, and db_path in the configuration"
            ),
            Refusal::Shape(why) => not_ours(why),
            Refusal::HotJournal(journal) => format!(
                "the database {path} has a rollback journal {} with a transaction that a crash left \
                 unfinished, and {COMMAND} does not let SQLite undo it before it knows the database \
                 is one it may open. If it is the {PRODUCT} database: copy both files somewhere safe, \
                 open the database once with the sqlite3 command-line tool \
                 (sqlite3 {path} \"PRAGMA quick_check\"), which undoes the transaction, and start \
                 {COMMAND} again. Otherwise check db_path in the configuration",
                journal.display()
            ),
            Refusal::BadInstallationId => format!(
                "the database {path} holds an installation_id that is not {} lowercase hexadecimal \
                 characters: delete that row of the meta table to have a new one made, or check \
                 db_path in the configuration",
                INSTALLATION_ID_BYTES * 2
            ),
        }
    }
}

fn schema_version(conn: &Connection) -> rusqlite::Result<i32> {
    conn.query_row("PRAGMA main.user_version", [], |r| r.get(0))
}

fn has_table(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM main.sqlite_master WHERE type = 'table' AND name = ?1)",
        [name],
        |r| r.get(0),
    )
}

/// The stored installation ID: `None` when there is none, `Some(None)` when
/// the stored value is not a well-formed ID.
fn stored_installation_id(conn: &Connection) -> rusqlite::Result<Option<Option<String>>> {
    if !has_table(conn, "meta")? {
        return Ok(None);
    }
    let value: Option<rusqlite::types::Value> = conn
        .query_row(
            "SELECT value FROM main.meta WHERE key = 'installation_id'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(value.map(|value| match value {
        rusqlite::types::Value::Text(id) if valid_installation_id(&id) => Some(id),
        _ => None,
    }))
}

fn valid_installation_id(id: &str) -> bool {
    id.len() == INSTALLATION_ID_BYTES * 2
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The key columns of an index in order, with their collation: `None` for
/// an expression.
fn index_keys(conn: &Connection, index: &str) -> rusqlite::Result<Vec<(Option<String>, String)>> {
    let mut stmt = conn.prepare(
        "SELECT name, coll FROM pragma_index_xinfo(?1, 'main') WHERE key = 1 ORDER BY seqno",
    )?;
    stmt.query_map([index], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

/// True when the key columns of an index are `columns`, compared as text
/// in the default collation; `in_order` also asks for their order.
fn keys_are(keys: &[(Option<String>, String)], columns: &[&str], in_order: bool) -> bool {
    let named = |(name, coll): &(Option<String>, String), column: &str| {
        name.as_deref()
            .is_some_and(|name| name.eq_ignore_ascii_case(column))
            && coll.eq_ignore_ascii_case("BINARY")
    };
    keys.len() == columns.len()
        && if in_order {
            keys.iter().zip(columns).all(|(key, c)| named(key, c))
        } else {
            columns.iter().all(|c| keys.iter().any(|key| named(key, c)))
        }
}

/// The unique indexes of a table, the one behind its primary key included,
/// with whether each is partial.
fn unique_indexes(conn: &Connection, table: &str) -> rusqlite::Result<Vec<(String, bool)>> {
    let mut stmt = conn
        .prepare("SELECT name, partial FROM pragma_index_list(?1, 'main') WHERE \"unique\" = 1")?;
    stmt.query_map([table], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

/// What is wrong with the shape of the tables and indexes of the schema
/// that the database has, by what the server's statements need of them:
///
/// - each table is a table, not a view or a virtual table, and has its
///   columns, each holding integers, text or bytes as the schema declares;
/// - `messages.id` and `attachments.id` are the `INTEGER PRIMARY KEY
///   AUTOINCREMENT` of a table with row IDs: an ID comes from
///   `last_insert_rowid` and is never given again, not even after a chat is
///   deleted;
/// - `cursors`, `chats`, `statuses` and `meta` have a unique key on exactly
///   their key columns (`TABLE_KEYS`), not partial, and no other unique
///   index that would refuse a write the server makes;
/// - `messages_chat_id` is on `(chat, id)`; `messages_idempotency` is
///   unique, on `(sender, chat, idempotency_key)`, and if partial then for
///   the messages with a key; and no other unique index is on `messages`;
/// - no unique index is on `attachments`;
/// - every index of the schema is on its table.
///
/// `None` when nothing is. Reads only, through `sqlite_master` and the
/// `table_info`, `index_list` and `index_xinfo` pragmas.
fn shape_mismatch(conn: &Connection) -> rusqlite::Result<Option<String>> {
    let object = |name: &str| -> rusqlite::Result<Option<(String, String, String)>> {
        conn.query_row(
            "SELECT type, tbl_name, coalesce(sql, '') FROM main.sqlite_master
             WHERE name = ?1 AND type IN ('table', 'index', 'view')",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
    };
    let mut tables = Vec::new();
    for (table, columns) in SCHEMA_COLUMNS {
        let Some((kind, _, sql)) = object(table)? else {
            continue;
        };
        if kind != "table" {
            return Ok(Some(format!("{table} is a {kind}, not a table")));
        }
        if sql
            .trim_start()
            .get(..14)
            .is_some_and(|start| start.eq_ignore_ascii_case("CREATE VIRTUAL"))
        {
            return Ok(Some(format!("{table} is a virtual table")));
        }
        let declared = {
            let mut stmt =
                conn.prepare("SELECT name, type, pk FROM pragma_table_info(?1, 'main')")?;
            stmt.query_map([table], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for &(column, holds_what, required) in columns {
            match declared
                .iter()
                .find(|(name, ..)| name.eq_ignore_ascii_case(column))
            {
                None if required => {
                    return Ok(Some(format!("the table {table} has no column {column}")));
                }
                None => {}
                Some((_, kind, _)) if holds(kind) != Some(holds_what) => {
                    let what = match holds_what {
                        Holds::Integer => "integers",
                        Holds::Text => "text",
                        Holds::Bytes => "the bytes of a file",
                    };
                    return Ok(Some(format!(
                        "the column {table}.{column} is declared {kind:?}, which does not hold {what}"
                    )));
                }
                Some(_) => {}
            }
        }
        if ID_TABLES.contains(&table) {
            // An INTEGER PRIMARY KEY is the row ID only in a table with row
            // IDs; otherwise, and for "INT PRIMARY KEY" or a key of more
            // columns, SQLite keeps the key in an index of its own.
            let key: Vec<_> = declared.iter().filter(|(_, _, pk)| *pk > 0).collect();
            let row_id = matches!(key.as_slice(), [(name, kind, _)]
                    if name.eq_ignore_ascii_case("id") && kind.eq_ignore_ascii_case("INTEGER"))
                && !conn.query_row(
                    "SELECT EXISTS (SELECT 1 FROM pragma_index_list(?1, 'main')
                     WHERE origin = 'pk')",
                    [table],
                    |r| r.get::<_, bool>(0),
                )?;
            if !row_id {
                return Ok(Some(format!(
                    "the column {table}.id is not the INTEGER PRIMARY KEY of the table"
                )));
            }
            let autoincrement = sql
                .to_ascii_uppercase()
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .any(|word| word == "AUTOINCREMENT");
            if !autoincrement {
                let row = table.trim_end_matches('s');
                return Ok(Some(format!(
                    "the column {table}.id is not AUTOINCREMENT, so the ID of a deleted {row} \
                     could be given again"
                )));
            }
        }
        tables.push(table);
    }
    for (table, key) in TABLE_KEYS {
        if !tables.contains(&table) {
            continue;
        }
        let mut keyed = None;
        let unique = unique_indexes(conn, table)?;
        for (index, partial) in &unique {
            if !partial && keys_are(&index_keys(conn, index)?, key, false) {
                keyed = Some(index);
                break;
            }
        }
        let Some(keyed) = keyed else {
            return Ok(Some(format!(
                "the table {table} has no PRIMARY KEY or UNIQUE constraint on ({})",
                key.join(", ")
            )));
        };
        if let Some((other, _)) = unique.iter().find(|(index, _)| index != keyed) {
            return Ok(Some(format!(
                "the table {table} has a unique index {other} besides its key ({}), \
                 which would refuse writes",
                key.join(", ")
            )));
        }
    }
    for (index, table, required) in SCHEMA_INDEXES {
        match object(index)? {
            None if required => return Ok(Some(format!("it has no index {index}"))),
            None => {}
            Some((kind, on, _)) if kind != "index" || !on.eq_ignore_ascii_case(table) => {
                return Ok(Some(format!(
                    "{index} is not an index of the table {table}"
                )));
            }
            Some(_) => {}
        }
    }
    if !keys_are(
        &index_keys(conn, "messages_chat_id")?,
        &["chat", "id"],
        true,
    ) {
        return Ok(Some(
            "the index messages_chat_id is not on the columns (chat, id)".into(),
        ));
    }
    for (index, partial) in unique_indexes(conn, "messages")? {
        if index != "messages_idempotency" {
            return Ok(Some(format!(
                "the table messages has a unique index {index}, which would refuse writes"
            )));
        }
        if !keys_are(&index_keys(conn, &index)?, &IDEMPOTENCY_COLUMNS, true) {
            return Ok(Some(format!(
                "the index {index} is not on the columns ({})",
                IDEMPOTENCY_COLUMNS.join(", ")
            )));
        }
        if partial {
            let (_, _, sql) = object(&index)?.unwrap_or_default();
            let sql = sql
                .to_ascii_uppercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let condition = sql.rsplit_once(" WHERE ").map(|(_, c)| {
                c.trim_end_matches(';')
                    .trim()
                    .trim_start_matches('(')
                    .trim_end_matches(')')
                    .trim()
            });
            if condition != Some(IDEMPOTENCY_WHERE) {
                return Ok(Some(format!(
                    "the index {index} is for other messages than those with an idempotency_key"
                )));
            }
        }
    }
    if unique_indexes(conn, "messages")?.is_empty() {
        return Ok(Some(
            "the index messages_idempotency is not UNIQUE, so a repeated Idempotency-Key \
             could be stored twice"
                .into(),
        ));
    }
    if let Some((index, _)) = unique_indexes(conn, "attachments")?.first() {
        return Ok(Some(format!(
            "the table attachments has a unique index {index}, which would refuse writes"
        )));
    }
    Ok(None)
}

/// Decides whether this server may open the database, from what it reads:
/// `user_version`, `application_id`, the list of objects and the shape of
/// the tables and indexes of the schema. Writes nothing.
///
/// Opened: a new database (nothing in it yet), a database from before schema
/// versions (version 0, only objects of the schema, a `messages` table among
/// them), one of an earlier version, which `init` upgrades and stamps like
/// it, and one at the current version (with a `messages` table). The tables
/// and indexes of the schema that are there must have their shape
/// (`shape_mismatch`). Refused: a newer version, and anything that is not a
/// database of this server.
fn classify(conn: &Connection) -> rusqlite::Result<Option<Refusal>> {
    let version = schema_version(conn)?;
    if version > CURRENT_SCHEMA_VERSION {
        return Ok(Some(Refusal::Newer(version)));
    }
    if version < 0 {
        return Ok(Some(Refusal::Negative(version)));
    }
    let application: i32 = conn.query_row("PRAGMA main.application_id", [], |r| r.get(0))?;
    if application != 0 && application != WIREROOST_APPLICATION_ID {
        return Ok(Some(Refusal::ForeignApplication(application)));
    }
    let objects = {
        let mut stmt = conn.prepare(
            "SELECT type, name FROM main.sqlite_master
             WHERE substr(name, 1, 7) <> 'sqlite_' ORDER BY type DESC, name",
        )?;
        stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    if objects.is_empty() && version == 0 {
        return Ok(None);
    }
    // Before schema versions nothing marked a database as ours but its
    // objects. A stamped one is marked, and may hold more (an index an
    // operator added, say); it still has `messages`, as every database this
    // server stamps does. One with a version but without the mark was
    // not stamped by this server, which writes both at once: it is held to
    // the list as well.
    if (version == 0 || application == 0)
        && let Some((kind, name)) = objects
            .iter()
            .find(|(kind, name)| !KNOWN_OBJECTS.contains(&(kind.as_str(), name.as_str())))
    {
        return Ok(Some(Refusal::ForeignObjects(kind.clone(), name.clone())));
    }
    if !has_table(conn, "messages")? {
        return Ok(Some(Refusal::NoMessages));
    }
    if let Some(why) = shape_mismatch(conn)? {
        return Ok(Some(Refusal::Shape(why)));
    }
    if let Some(None) = stored_installation_id(conn)? {
        return Ok(Some(Refusal::BadInstallationId));
    }
    Ok(None)
}

/// Decides whether a database can be backed up or checked: `classify`, and
/// it must have the schema already. `classify` alone also lets a database
/// with nothing in it pass, since `serve` makes a new one there. Every
/// database that was ever initialized has a `messages` table, with no
/// message in it too, and whatever its schema version and installation ID.
fn classify_initialized(conn: &Connection) -> rusqlite::Result<Option<Refusal>> {
    match classify(conn)? {
        None if !has_table(conn, "messages")? => Ok(Some(Refusal::Uninitialized)),
        verdict => Ok(verdict),
    }
}

/// The schema version and the installation ID, as `GET /version` shows them.
fn read_identity(conn: &Connection) -> rusqlite::Result<Identity> {
    Ok(Identity {
        schema_version: schema_version(conn)?,
        installation_id: stored_installation_id(conn)?.flatten(),
    })
}

/// Brings a database to the current schema version, in one transaction: a new
/// one, one from before schema versions, and one of an earlier version. The
/// `meta` table with an installation ID, the table `attachments`, the
/// application ID and the version are written together, so the schema is
/// complete when the version says so; it runs after `create_schema`. On a
/// database at the current version, makes again what someone deleted by hand:
/// an installation ID, the table `attachments`. No existing row changes, and
/// nothing is written to a database that has everything.
///
/// True when nothing is left to write. False when the disk has no room: the
/// database stays as it was, with the version it had, works all the same but
/// for the files of messages, and `finish_startup` retries.
fn stamp_schema_version(conn: &mut Connection, new_database: bool) -> rusqlite::Result<bool> {
    let version = schema_version(conn)?;
    let no_id = stored_installation_id(conn)?.is_none();
    let no_files = !has_attachments_table(conn)?;
    if version == CURRENT_SCHEMA_VERSION && !no_id && !no_files {
        return Ok(true);
    }
    let id = random_hex(INSTALLATION_ID_BYTES)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let tx = conn.transaction()?;
    let stamped = tx
        .execute_batch(META_TABLE)
        .and_then(|()| tx.execute_batch(ATTACHMENTS_TABLE))
        .and_then(|()| {
            // An ID that is there already stays.
            tx.execute(
                "INSERT OR IGNORE INTO meta (key, value) VALUES ('installation_id', ?1)",
                [&id],
            )
        })
        .and_then(|_| {
            if version != CURRENT_SCHEMA_VERSION {
                tx.execute_batch(&format!(
                    "PRAGMA main.application_id = {WIREROOST_APPLICATION_ID};
                     PRAGMA main.user_version = {CURRENT_SCHEMA_VERSION};"
                ))
            } else {
                Ok(())
            }
        })
        .and_then(|()| tx.commit());
    match stamped {
        Ok(()) if new_database => tracing::info!(
            schema_version = CURRENT_SCHEMA_VERSION,
            "a new database is created with schema version {CURRENT_SCHEMA_VERSION}"
        ),
        Ok(()) if version == 0 => tracing::info!(
            schema_version = CURRENT_SCHEMA_VERSION,
            "a database from before schema versions is upgraded to schema version {CURRENT_SCHEMA_VERSION}"
        ),
        Ok(()) if version != CURRENT_SCHEMA_VERSION => tracing::info!(
            schema_version = CURRENT_SCHEMA_VERSION,
            "the database is upgraded from schema version {version} to {CURRENT_SCHEMA_VERSION}: \
             an older {COMMAND} does not open it any more"
        ),
        Ok(()) => {
            if no_id {
                tracing::info!("the database had no installation ID: a new one is stored");
            }
            if no_files {
                tracing::info!("the database had no table of attachments: a new one is made");
            }
        }
        Err(e) if is_disk_full(&e) => {
            tracing::warn!(
                "no space left on the disk: the database was not brought to schema version \
                 {CURRENT_SCHEMA_VERSION}, the server will retry later. Until then it takes no \
                 files with messages"
            );
            return Ok(false);
        }
        Err(e) => return Err(e),
    }
    Ok(true)
}

/// Switches the database to WAL. False when the switch has to wait for disk
/// space: a database that is already in WAL mode needs no write here, any
/// other one does.
fn switch_to_wal(conn: &Connection) -> rusqlite::Result<bool> {
    let switched =
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0));
    match switched {
        Ok(mode) => Ok(mode.eq_ignore_ascii_case("wal")),
        Err(e) if is_disk_full(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Prepares a connection. True when some upkeep could not be written because
/// the disk is full; `finish_startup` retries it.
///
/// On a database with the current schema, stamped with the current schema
/// version and an installation ID, and with a chat summary that matches the
/// messages, nothing here writes to disk. That is what lets the server start
/// with no free space. `connect` has checked the database (`classify`)
/// before this runs.
fn init(conn: &mut Connection, sync: Synchronous) -> rusqlite::Result<bool> {
    let wal = switch_to_wal(conn)?;
    // FULL: every transaction is synced to disk before the reply to the client, so
    // a power loss does not undo an accepted message or give its ID to another one.
    let level = match sync {
        Synchronous::Full => "FULL",
        Synchronous::Normal => "NORMAL",
    };
    conn.pragma_update(None, "synchronous", level)?;
    conn.pragma_update(None, "journal_size_limit", WAL_SIZE_LIMIT)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    // Start positions of readers that could not be written while the disk was
    // full (see `fetch_new`). The table is temporary and kept in memory: it lives
    // as long as the server runs and needs no disk space. The columns are
    // those of `cursors`.
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS pending_cursors (
            chat       TEXT NOT NULL,
            reader     TEXT NOT NULL,
            acked_id   INTEGER NOT NULL,
            start_id   INTEGER NOT NULL,
            skipped    INTEGER NOT NULL,
            skipped_to INTEGER NOT NULL,
            PRIMARY KEY (chat, reader)
        ) WITHOUT ROWID;
        -- What the inbox has counted so far, by chat and reader (see `inbox`).
        -- Kept in memory for the same reason; a restart starts the counts anew.
        CREATE TEMP TABLE IF NOT EXISTS inbox_counts (
            chat      TEXT NOT NULL,
            reader    TEXT NOT NULL,
            position  INTEGER NOT NULL,
            start     INTEGER NOT NULL,
            upto      INTEGER NOT NULL,
            unread    INTEGER NOT NULL,
            to_you    INTEGER NOT NULL,
            latest_id INTEGER,
            PRIMARY KEY (chat, reader)
        ) WITHOUT ROWID;
        -- Statuses that could not be written to `statuses` yet: the disk was
        -- full, or the table is not there yet (see `save_status`). A row
        -- without a state stands for a delete. Kept in memory as well; a
        -- restart loses what is here.
        CREATE TEMP TABLE IF NOT EXISTS pending_statuses (
            name        TEXT PRIMARY KEY,
            state       TEXT,
            description TEXT,
            updated_at  INTEGER
        ) WITHOUT ROWID;",
    )?;
    let new_database = !has_table(conn, "messages")?;
    if !schema_is_current(conn)? {
        create_schema(conn)?;
    }
    let stamped = stamp_schema_version(conn, new_database)?;
    let summary = refresh_chats(conn)?;
    let indexes = create_lookup_indexes(conn)?;
    let statuses = create_statuses_table(conn)?;
    Ok(!(wal && stamped && summary && indexes && statuses))
}

/// Retries what `init` could not write. True when nothing is left to do.
fn finish_startup(conn: &mut Connection) -> bool {
    let wal = switch_to_wal(conn).unwrap_or(false);
    let stamped = stamp_schema_version(conn, false).unwrap_or(false);
    let summary = refresh_chats(conn).unwrap_or(false);
    let indexes = create_lookup_indexes(conn).unwrap_or(false);
    let statuses = create_statuses_table(conn).unwrap_or(false);
    wal && stamped && summary && indexes && statuses
}

/// Indexes that only make lookups faster: the requests (`GET /requests`
/// goes through them newest first) and the replies to a message (whether a
/// request has an answer). Both are partial, so they hold only those
/// messages. Nothing depends on them being there: the same queries work
/// without them, only slower. So a database from an earlier version that
/// starts on a full disk starts all the same, and they are made later, when
/// there is room (false: not made yet).
const LOOKUP_INDEXES: [(&str, &str); 2] = [
    (
        "messages_requests",
        "CREATE INDEX IF NOT EXISTS messages_requests ON messages (id) WHERE kind = 'request'",
    ),
    (
        "messages_replies",
        "CREATE INDEX IF NOT EXISTS messages_replies ON messages (reply_to) WHERE reply_to IS NOT NULL",
    ),
];

fn create_lookup_indexes(conn: &mut Connection) -> rusqlite::Result<bool> {
    let present: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN (?1, ?2)",
        params![LOOKUP_INDEXES[0].0, LOOKUP_INDEXES[1].0],
        |r| r.get(0),
    )?;
    if present == LOOKUP_INDEXES.len() as i64 {
        return Ok(true);
    }
    let tx = conn.transaction()?;
    let made = LOOKUP_INDEXES
        .iter()
        .try_for_each(|(_, sql)| tx.execute_batch(sql))
        .and_then(|()| tx.commit());
    match made {
        Ok(()) => Ok(true),
        Err(e) if is_disk_full(&e) => {
            tracing::warn!(
                "no space left on the disk: the indexes for requests and replies were not created, \
                 the server will retry later"
            );
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// The status each participant reported last through `POST /status`, so that
/// it outlives a restart. Only what the participant reported: the automatic
/// `waiting` and the time of the last request are never stored.
const STATUSES_TABLE: &str = "CREATE TABLE IF NOT EXISTS statuses (
    name        TEXT PRIMARY KEY,
    state       TEXT NOT NULL,
    description TEXT NOT NULL,
    updated_at  INTEGER NOT NULL
) WITHOUT ROWID;";

fn has_statuses_table(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM main.sqlite_master WHERE type = 'table' AND name = 'statuses')",
        [],
        |r| r.get(0),
    )
}

/// The table of statuses is new in this version, and the server can do
/// without it for a while: a database from an earlier version that starts on
/// a full disk starts all the same, the statuses are kept in memory, and the
/// table is made once there is room (false: not made yet). It is not part of
/// `schema_is_current` for the same reason.
fn create_statuses_table(conn: &mut Connection) -> rusqlite::Result<bool> {
    if has_statuses_table(conn)? {
        return Ok(true);
    }
    match conn.execute_batch(STATUSES_TABLE) {
        Ok(()) => Ok(true),
        Err(e) if is_disk_full(&e) => {
            tracing::warn!(
                "no space left on the disk: the table of statuses was not created, the statuses \
                 stay in server memory and the server will retry later"
            );
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Columns that `cursors` got after the 0.1.0 prototype, with their types.
const CURSOR_COLUMNS: [(&str, &str); 3] = [
    ("start_id", "INTEGER"),
    ("skipped", "INTEGER NOT NULL DEFAULT 0"),
    ("skipped_to", "INTEGER NOT NULL DEFAULT 0"),
];

/// The columns of `CURSOR_COLUMNS` that the `cursors` table does not have.
fn missing_cursor_columns(
    conn: &Connection,
) -> rusqlite::Result<Vec<(&'static str, &'static str)>> {
    let mut missing = Vec::new();
    for column in CURSOR_COLUMNS {
        let present: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('cursors') WHERE name = ?1)",
            [column.0],
            |r| r.get(0),
        )?;
        if !present {
            missing.push(column);
        }
    }
    Ok(missing)
}

/// True when every table and index is there in its current shape, so start-up
/// has no schema statement to run.
fn schema_is_current(conn: &Connection) -> rusqlite::Result<bool> {
    let objects: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master
         WHERE name IN ('messages', 'messages_chat_id', 'messages_idempotency', 'cursors', 'chats')",
        [],
        |r| r.get(0),
    )?;
    Ok(objects == 5 && missing_cursor_columns(conn)?.is_empty())
}

/// Creates what is missing and brings an older database to the current
/// schema, in one transaction: a disk that fills up halfway leaves the
/// database as it was, not with some of the new columns.
fn create_schema(conn: &mut Connection) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS messages (
            id              INTEGER PRIMARY KEY AUTOINCREMENT,
            chat            TEXT NOT NULL,
            sender          TEXT NOT NULL,
            session_id      TEXT,
            recipient       TEXT,
            kind            TEXT NOT NULL,
            reply_to        INTEGER,
            body            TEXT NOT NULL,
            size            INTEGER NOT NULL,
            ts              TEXT NOT NULL,
            idempotency_key TEXT,
            ack_in_request  INTEGER
        );
        CREATE INDEX IF NOT EXISTS messages_chat_id ON messages (chat, id);
        CREATE UNIQUE INDEX IF NOT EXISTS messages_idempotency
            ON messages (sender, chat, idempotency_key)
            WHERE idempotency_key IS NOT NULL;
        -- The read position of a participant in a chat. `acked_id` is the
        -- acknowledged position. `start_id` is where a first read began: the
        -- messages up to it were left behind, except the ones addressed to
        -- the reader, which still come (see `fetch_new`). `skipped` and
        -- `skipped_to` count what was left behind. The position is kept
        -- for a chat that has no messages yet as well, also across a restart:
        -- whoever waited there gets everything from the first message.
        CREATE TABLE IF NOT EXISTS cursors (
            chat       TEXT NOT NULL,
            reader     TEXT NOT NULL,
            acked_id   INTEGER NOT NULL,
            start_id   INTEGER,
            skipped    INTEGER NOT NULL DEFAULT 0,
            skipped_to INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (chat, reader)
        ) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS chats (
            chat     TEXT PRIMARY KEY,
            last_id  INTEGER NOT NULL,
            last_ts  TEXT NOT NULL,
            messages INTEGER NOT NULL
        ) WITHOUT ROWID;",
    )?;
    tx.execute_batch(STATUSES_TABLE)?;
    // A database made by the 0.1.0 prototype has none of these columns. One
    // that an earlier version upgraded on a nearly full disk may have some.
    for (name, kind) in missing_cursor_columns(&tx)? {
        tx.execute_batch(&format!("ALTER TABLE cursors ADD COLUMN {name} {kind};"))?;
    }
    tx.commit()
}

/// The chat summary is derived from the messages and updated in the transaction of every
/// write and delete.
///
/// At start-up it is compared with the messages and rewritten only when it
/// differs, so a healthy database is not written to. False when it differs and
/// the disk has no room for the rewrite: the caller retries later.
fn refresh_chats(conn: &mut Connection) -> rusqlite::Result<bool> {
    const STORED: &str = "SELECT chat, last_id, last_ts, messages FROM chats";
    const ACTUAL: &str = "SELECT m.chat, m.id, m.ts, c.n
         FROM messages m
         JOIN (SELECT MAX(id) AS mid, COUNT(*) AS n FROM messages GROUP BY chat) c
           ON m.id = c.mid";
    let differs: bool = conn.query_row(
        &format!(
            "SELECT EXISTS (SELECT * FROM ({STORED}) EXCEPT SELECT * FROM ({ACTUAL}))
                 OR EXISTS (SELECT * FROM ({ACTUAL}) EXCEPT SELECT * FROM ({STORED}))"
        ),
        [],
        |r| r.get(0),
    )?;
    if !differs {
        return Ok(true);
    }
    let tx = conn.transaction()?;
    let rewritten = tx
        .execute_batch(&format!(
            "DELETE FROM chats;
             INSERT INTO chats (chat, last_id, last_ts, messages) {ACTUAL};"
        ))
        .and_then(|()| tx.commit());
    match rewritten {
        Ok(()) => Ok(true),
        Err(e) if is_disk_full(&e) => {
            tracing::warn!(
                "no space left on the disk: the chat summary was not updated, the server will retry later"
            );
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------------------
// Statuses

/// A status a participant reported: one of the four states, a short
/// description and when it was reported (Unix seconds).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: String,
    pub description: String,
    pub updated_at: i64,
}

/// Stores the status of a participant, or with `None` deletes the stored one.
/// True when it is on disk. Never refuses: when the disk is full, or the table
/// of statuses has not been created yet, the change stays in server memory
/// (`temp.pending_statuses`) and is written later: with the next status, by
/// the retry of the database thread once a minute, or when the server stops
/// (see `Worker`). A restart before that, or a stop with no room yet, loses it.
pub fn save_status(conn: &mut Connection, name: &str, status: Option<&Status>) -> bool {
    let noted = conn.execute(
        "INSERT OR REPLACE INTO temp.pending_statuses (name, state, description, updated_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            name,
            status.map(|s| &s.state),
            status.map(|s| &s.description),
            status.map(|s| s.updated_at)
        ],
    );
    if let Err(e) = noted {
        tracing::warn!(error = %e, "could not keep a status in memory");
        return false;
    }
    flush_statuses(conn)
}

/// Deletes the stored statuses of these participants, the same way.
pub fn forget_statuses_of(conn: &mut Connection, names: &[String]) -> bool {
    for name in names {
        if let Err(e) = conn.execute(
            "INSERT OR REPLACE INTO temp.pending_statuses (name, state, description, updated_at)
             VALUES (?1, NULL, NULL, NULL)",
            [name],
        ) {
            tracing::warn!(error = %e, "could not keep the delete of a status in memory");
            return false;
        }
    }
    flush_statuses(conn)
}

/// Deletes what `Db::forget_statuses` left for the database thread.
fn forget_now(conn: &mut Connection, forgotten: &Mutex<Vec<String>>) {
    let names = std::mem::take(&mut *forgotten.lock().unwrap_or_else(PoisonError::into_inner));
    if !names.is_empty() {
        forget_statuses_of(conn, &names);
    }
}

/// Writes the statuses kept in memory to `statuses`, all in one transaction,
/// and creates the table first if start-up could not. True when nothing is
/// left in memory.
pub fn flush_statuses(conn: &mut Connection) -> bool {
    match write_pending_statuses(conn) {
        Ok(done) => done,
        Err(e) if is_disk_full(&e) => {
            tracing::warn!(
                "no space left on the disk: the reported statuses stay in server memory, \
                 the server will write them later"
            );
            false
        }
        Err(e) => {
            tracing::warn!(
                error = %e,
                "could not write the reported statuses: they stay in server memory"
            );
            false
        }
    }
}

fn has_pending_statuses(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM temp.pending_statuses)",
        [],
        |r| r.get(0),
    )
}

fn write_pending_statuses(conn: &mut Connection) -> rusqlite::Result<bool> {
    if !has_pending_statuses(conn)? {
        return Ok(true);
    }
    // A database of an earlier version that started on a full disk has no
    // table yet: it is made here as soon as there is room for it.
    if !create_statuses_table(conn)? {
        return Ok(false);
    }
    // A failure rolls back the in-memory part as well, so nothing is lost.
    let tx = conn.transaction()?;
    tx.execute_batch(
        "DELETE FROM main.statuses WHERE name IN (SELECT name FROM temp.pending_statuses);
         INSERT INTO main.statuses (name, state, description, updated_at)
             SELECT name, state, description, updated_at FROM temp.pending_statuses
             WHERE state IS NOT NULL;
         DELETE FROM temp.pending_statuses;",
    )?;
    tx.commit()?;
    Ok(true)
}

/// The stored statuses by participant name, as they are on disk with the
/// changes kept in memory on top. Rows that are not text where text belongs
/// are left out; whether a state and a description are valid is up to the
/// caller. Empty when the table is not there yet. Reads only.
pub fn stored_statuses(conn: &Connection) -> rusqlite::Result<Vec<(String, Status)>> {
    let on_disk = if has_statuses_table(conn)? {
        "SELECT name, state, description, updated_at FROM main.statuses
         WHERE name NOT IN (SELECT name FROM temp.pending_statuses)
         UNION ALL "
    } else {
        ""
    };
    let mut stmt = conn.prepare(&format!(
        "{on_disk}SELECT name, state, description, updated_at FROM temp.pending_statuses
         WHERE state IS NOT NULL ORDER BY name"
    ))?;
    let rows = stmt.query_map([], |r| {
        let text = |i: usize| -> rusqlite::Result<Option<String>> {
            Ok(match r.get_ref(i)? {
                ValueRef::Text(t) => std::str::from_utf8(t).ok().map(str::to_owned),
                _ => None,
            })
        };
        let at = match r.get_ref(3)? {
            ValueRef::Integer(at) => Some(at),
            _ => None,
        };
        Ok(match (text(0)?, text(1)?, text(2)?, at) {
            (Some(name), Some(state), Some(description), Some(updated_at)) => Some((
                name,
                Status {
                    state,
                    description,
                    updated_at,
                },
            )),
            _ => None,
        })
    })?;
    let mut found = Vec::new();
    for row in rows {
        found.extend(row?);
    }
    Ok(found)
}

// ---------------------------------------------------------------------------
// Free space

/// The free-space threshold and the directory that holds the database.
pub struct Storage {
    pub dir: PathBuf,
    pub min_free: u64,
}

pub struct Space {
    /// Free on the file system plus the space inside the database file that
    /// SQLite will reuse. `None` if the file system did not answer.
    pub usable: Option<u64>,
    /// Of that, inside the database file (freed by deleting chats).
    pub reusable: u64,
    /// Free on the file system itself.
    pub disk: Option<u64>,
    pub low: bool,
}

/// How much space is needed on the disk itself even when there is enough inside the
/// database file: the WAL grows on disk, and one message of the maximum size
/// must fit into it.
const WAL_HEADROOM: u64 = 2 * MAX_BODY as u64;

impl Storage {
    /// Deleting a chat does not shrink the SQLite file: the pages stay in it and are used
    /// for new writes. So they count as free space on a par with the disk.
    pub fn space(&self, conn: &Connection) -> rusqlite::Result<Space> {
        let Some(fs_free) = free_bytes(&self.dir) else {
            return Ok(Space {
                usable: None,
                reusable: 0,
                disk: None,
                low: false,
            });
        };
        let pages: i64 = conn.query_row("PRAGMA freelist_count", [], |r| r.get(0))?;
        let page_size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0))?;
        let reusable = (pages.max(0) as u64).saturating_mul(page_size.max(0) as u64);
        Ok(Space::of(fs_free, reusable, self.min_free))
    }
}

impl Space {
    /// Whether a file of `size` bytes can be stored and the threshold still
    /// kept. It is written twice, to the write-ahead log and to the database
    /// file, on top of what one message takes; the log needs its part on the
    /// disk itself. True if the file system did not answer, as for a message.
    pub fn has_room_for(&self, size: u64, min_free: u64) -> bool {
        let (Some(usable), Some(disk)) = (self.usable, self.disk) else {
            return true;
        };
        let twice = size.saturating_mul(2);
        usable >= min_free.saturating_add(twice)
            && disk >= WAL_HEADROOM.min(min_free / 2).saturating_add(twice)
    }

    /// The threshold decision from three numbers: free on the disk, free inside
    /// the database file, the threshold.
    ///
    /// Free database pages count on a par with the disk but do not replace it
    /// entirely: if other files took the disk, writes have nowhere to put the journal.
    /// The reserve on the disk is capped at half the threshold so that a small threshold
    /// still lets writes through after chats are deleted.
    fn of(fs_free: u64, reusable: u64, min_free: u64) -> Space {
        let usable = fs_free.saturating_add(reusable);
        Space {
            usable: Some(usable),
            reusable,
            disk: Some(fs_free),
            low: usable < min_free || fs_free < WAL_HEADROOM.min(min_free / 2),
        }
    }
}

// ---------------------------------------------------------------------------
// Sending

pub struct NewMessage {
    pub chat: String,
    pub sender: String,
    pub session_id: Option<String>,
    pub recipient: Option<String>,
    pub kind: String,
    pub reply_to: Option<i64>,
    pub body: String,
    pub idempotency_key: Option<String>,
    pub ack: Option<i64>,
    /// The recipient, if any, is a participant in the server configuration.
    /// A repeat of a message already saved under the same `Idempotency-Key`
    /// is recognized whatever this says: the recipient may have been removed
    /// after the first attempt. Only a new message needs a known recipient.
    pub recipient_known: bool,
    /// The file that comes with the message.
    pub attachment: Option<NewAttachment>,
    /// Free-space threshold: below it new writes are rejected, repeats are recognized.
    pub storage: std::sync::Arc<Storage>,
}

pub enum PostOutcome {
    Created(i64),
    Repeat(i64),
}

fn last_id_of(conn: &Connection, chat: &str) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT MAX(id) FROM messages WHERE chat = ?1",
        params![chat],
        |r| r.get(0),
    )
}

/// An acknowledgement names a message of this chat. Message IDs are shared by
/// all chats, so an ID below the last one of this chat may belong to another
/// chat; taking it would move the cursor past unread messages of this one.
/// Whether the message is from someone else is not checked, and neither is
/// whether the reader has seen it: any message of the chat will do.
fn check_ack(conn: &Connection, chat: &str, last: Option<i64>, id: i64) -> Result<(), ApiError> {
    match last {
        None => Err(ApiError::bad_request(
            "ack: this chat has no messages yet, nothing to acknowledge",
        )),
        Some(last) if id < 1 || id > last => Err(ApiError::bad_request(format!(
            "ack: id {id} is out of range, the last ID of this chat is {last}"
        ))),
        Some(_) => {
            let here: bool = conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE chat = ?1 AND id = ?2)",
                params![chat, id],
                |r| r.get(0),
            )?;
            if here {
                Ok(())
            } else {
                Err(ApiError::bad_request(format!(
                    "ack: message {id} is not in this chat; acknowledge the ID of a message of this chat"
                )))
            }
        }
    }
}

fn advance_cursor(conn: &Connection, chat: &str, reader: &str, id: i64) -> rusqlite::Result<i64> {
    // The reader may have a start position waiting in memory: it could not be
    // written while the disk was full. It is written now, together with the
    // acknowledgement: its `start_id` still decides which earlier messages come.
    // An acknowledgement with a smaller ID must not move the cursor back behind
    // it, just as it does not behind a written position.
    // (`WHERE true` keeps SQLite from reading `ON CONFLICT` as part of the join.)
    conn.execute(
        "INSERT INTO cursors (chat, reader, acked_id, start_id, skipped, skipped_to)
         SELECT ?1, ?2, MAX(?3, COALESCE(p.acked_id, 0)), p.start_id,
                COALESCE(p.skipped, 0), COALESCE(p.skipped_to, 0)
         FROM (SELECT 1) LEFT JOIN temp.pending_cursors p ON p.chat = ?1 AND p.reader = ?2
         WHERE true
         ON CONFLICT (chat, reader) DO UPDATE
         SET acked_id = MAX(acked_id, excluded.acked_id)",
        params![chat, reader, id],
    )?;
    conn.execute(
        "DELETE FROM temp.pending_cursors WHERE chat = ?1 AND reader = ?2",
        params![chat, reader],
    )?;
    conn.query_row(
        "SELECT acked_id FROM cursors WHERE chat = ?1 AND reader = ?2",
        params![chat, reader],
        |r| r.get(0),
    )
}

/// Writes the message and, if `ack` is given, moves the author's cursor, in one
/// transaction. The Idempotency-Key repeat check comes before everything else.
pub fn post(conn: &mut Connection, m: NewMessage) -> Result<PostOutcome, ApiError> {
    let tx = conn.transaction()?;
    if let Some(key) = &m.idempotency_key {
        let prev = tx
            .query_row(
                "SELECT id, body, recipient, kind, reply_to, ack_in_request
                 FROM messages WHERE sender = ?1 AND chat = ?2 AND idempotency_key = ?3",
                params![m.sender, m.chat, key],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<i64>>(4)?,
                        r.get::<_, Option<i64>>(5)?,
                    ))
                },
            )
            .optional()?;
        if let Some((id, body, recipient, kind, reply_to, ack)) = prev {
            let same = body == m.body
                && recipient == m.recipient
                && kind == m.kind
                && reply_to == m.reply_to
                && ack == m.ack
                && same_attachment(&tx, id, m.attachment.as_ref())?;
            return if same {
                Ok(PostOutcome::Repeat(id))
            } else {
                Err(ApiError::new(
                    StatusCode::CONFLICT,
                    format!(
                        "Idempotency-Key was already used with different content (message {id})"
                    ),
                ))
            };
        }
    }
    if let (Some(to), false) = (&m.recipient, m.recipient_known) {
        return Err(unknown_recipient(to));
    }
    let space = m.storage.space(&tx)?;
    if space.low {
        return Err(ApiError::new(
            StatusCode::INSUFFICIENT_STORAGE,
            "low space on the server disk: new messages are not accepted, reading still works",
        ));
    }
    if let Some(file) = &m.attachment {
        attachments::check_room(&tx, &m.storage, &space, &m.sender, file)?;
    }
    let last = last_id_of(&tx, &m.chat)?;
    if let Some(reply_to) = m.reply_to {
        let exists: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE chat = ?1 AND id = ?2)",
            params![m.chat, reply_to],
            |r| r.get(0),
        )?;
        if !exists {
            return Err(ApiError::bad_request(format!(
                "reply_to: this chat has no message {reply_to}"
            )));
        }
    }
    if let Some(ack) = m.ack {
        check_ack(&tx, &m.chat, last, ack)?;
    }
    let ts = now_ts();
    tx.execute(
        "INSERT INTO messages
            (chat, sender, session_id, recipient, kind, reply_to, body, size, ts,
             idempotency_key, ack_in_request)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            m.chat,
            m.sender,
            m.session_id,
            m.recipient,
            m.kind,
            m.reply_to,
            m.body,
            m.body.len() as i64,
            ts,
            m.idempotency_key,
            m.ack
        ],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO chats (chat, last_id, last_ts, messages) VALUES (?1, ?2, ?3, 1)
         ON CONFLICT (chat) DO UPDATE
         SET last_id = excluded.last_id, last_ts = excluded.last_ts, messages = messages + 1",
        params![m.chat, id, ts],
    )?;
    if let Some(file) = &m.attachment {
        attachments::insert(&tx, &m.chat, id, &ts, file)?;
    }
    if let Some(ack) = m.ack {
        advance_cursor(&tx, &m.chat, &m.sender, ack)?;
    }
    tx.commit()?;
    Ok(PostOutcome::Created(id))
}

// ---------------------------------------------------------------------------
// Acknowledgement

/// The reply to an acknowledgement that could not be written: the disk is full. The generic
/// text about a write would be confusing here: the agent read messages, it did not
/// write them, and it needs to know that they will come again.
const ACK_DISK_FULL: &str = "no space left on the server disk: the acknowledgement was not recorded, \
     these messages will come again";

/// The answer to a new message addressed to a name the configuration does not have.
pub fn unknown_recipient(to: &str) -> ApiError {
    ApiError::bad_request(format!(
        "to: participant '{to}' is not in the server configuration"
    ))
}

/// Moves the cursor up to and including `id`, which must be a message of the
/// chat. A smaller or repeated ID leaves the cursor in place.
pub fn ack(conn: &mut Connection, chat: &str, reader: &str, id: i64) -> Result<i64, ApiError> {
    let tx = conn.transaction()?;
    let last = last_id_of(&tx, chat)?;
    if last.is_none() {
        return Err(ApiError::not_found(format!("chat '{chat}' does not exist")));
    }
    check_ack(&tx, chat, last, id)?;
    let cur = advance_cursor(&tx, chat, reader, id)
        .and_then(|cur| tx.commit().map(|()| cur))
        .map_err(|e| ApiError::write_failed(e, ACK_DISK_FULL))?;
    Ok(cur)
}

// ---------------------------------------------------------------------------
// Message pages

struct Row {
    id: i64,
    chat: String,
    sender: String,
    session_id: Option<String>,
    recipient: Option<String>,
    kind: String,
    reply_to: Option<i64>,
    ts: String,
    size: i64,
    /// The full text, or the start of the text if it certainly will not fit on a page.
    text: String,
    /// Its files (see `add_attachments`).
    attachments: Vec<Attachment>,
}

// The start of a large message is taken by bytes: `substr` on text cuts the
// string at a zero byte. The 4 spare bytes keep a character from being split.
const ROW_COLUMNS: &str = "id, chat, sender, session_id, recipient, kind, reply_to, ts, size,
    CASE WHEN size <= 65536 THEN body ELSE substr(CAST(body AS BLOB), 1, 2052) END";

/// Text from the column: whole, or the longest valid prefix in UTF-8.
fn text_prefix(value: ValueRef<'_>) -> rusqlite::Result<String> {
    let bytes = match value {
        ValueRef::Text(b) | ValueRef::Blob(b) => b,
        ValueRef::Null => &[],
        other => {
            return Err(rusqlite::Error::InvalidColumnType(
                9,
                "body".into(),
                other.data_type(),
            ));
        }
    };
    let valid = match std::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or(""),
    };
    Ok(valid.to_owned())
}

fn read_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get(0)?,
        chat: r.get(1)?,
        sender: r.get(2)?,
        session_id: r.get(3)?,
        recipient: r.get(4)?,
        kind: r.get(5)?,
        reply_to: r.get(6)?,
        ts: r.get(7)?,
        size: r.get(8)?,
        text: text_prefix(r.get_ref(9)?)?,
        attachments: Vec::new(),
    })
}

#[derive(Serialize)]
struct MessageJson<'a> {
    id: i64,
    chat: &'a str,
    from: &'a str,
    to: Option<&'a str>,
    #[serde(rename = "type")]
    kind: &'a str,
    reply_to: Option<i64>,
    ts: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<&'a str>,
    text: &'a str,
    truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    attachments: &'a [Attachment],
}

fn message_json(row: &Row, preview: bool) -> String {
    let text = if preview {
        truncate_utf8(&row.text, PREVIEW_BYTES)
    } else {
        &row.text
    };
    let m = MessageJson {
        id: row.id,
        chat: &row.chat,
        from: &row.sender,
        to: row.recipient.as_deref(),
        kind: &row.kind,
        reply_to: row.reply_to,
        ts: &row.ts,
        session: row.session_id.as_deref(),
        text,
        truncated: preview,
        size: preview.then_some(row.size),
        url: preview.then(|| format!("/c/{}/messages/{}", row.chat, row.id)),
        attachments: &row.attachments,
    };
    serde_json::to_string(&m).expect("the message serializes")
}

/// The same message as plain text (see `text::message`).
fn message_text_block(row: &Row, preview: bool) -> String {
    let shown = if preview {
        truncate_utf8(&row.text, PREVIEW_BYTES)
    } else {
        &row.text
    };
    text::message(&text::Message {
        id: row.id,
        chat: &row.chat,
        from: &row.sender,
        to: row.recipient.as_deref(),
        kind: &row.kind,
        reply_to: row.reply_to,
        ts: &row.ts,
        text: shown,
        full_size: preview.then_some(row.size),
        attachments: &row.attachments,
    })
}

/// One message of a page in the form that was asked for.
fn render(row: &Row, preview: bool, format: Format) -> String {
    match format {
        Format::Json => message_json(row, preview),
        Format::Text => message_text_block(row, preview),
    }
}

/// Messages from others that were left behind the start position of a new
/// participant. In `tail` mode the messages addressed to the participant are
/// never left behind, so there `to_you` is 0; `end` leaves them behind as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub count: i64,
    /// How many of them are addressed to this participant.
    pub to_you: i64,
    /// The bound for history: `GET /c/{chat}?before=ID` shows what was skipped.
    pub before: i64,
}

/// A finished page: serialized messages in ascending order of ID. Each one is
/// JSON or plain text, as the call that made the page asked.
pub struct Page {
    pub items: Vec<String>,
    pub first_id: Option<i64>,
    pub last_id: Option<i64>,
    pub has_more: bool,
    /// A message of the page is only the beginning of its text.
    pub truncated: bool,
    /// Only for `/new`, until the participant acknowledges a message after the start position.
    pub skipped: Option<Skipped>,
}

impl Page {
    /// The messages of a plain-text page, one after another. What the page
    /// has besides them (`last_id`, `skipped` and the rest) is not in the
    /// text: the HTTP answer carries it in its headers.
    pub fn to_text(&self) -> String {
        self.items.concat()
    }

    /// The answer made of the messages of a JSON page.
    pub fn to_json(&self) -> String {
        let mut s = String::with_capacity(
            self.items.iter().map(|i| i.len() + 1).sum::<usize>() + ENVELOPE_RESERVE,
        );
        s.push_str("{\"messages\":[");
        for (i, item) in self.items.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push_str(item);
        }
        s.push(']');
        if let Some(k) = &self.skipped {
            s.push_str(&format!(
                ",\"skipped\":{{\"count\":{},\"to_you\":{},\"before\":{}}}",
                k.count, k.to_you, k.before
            ));
        }
        s.push_str(",\"last_id\":");
        match self.last_id {
            Some(id) => s.push_str(&id.to_string()),
            None => s.push_str("null"),
        }
        s.push_str(",\"has_more\":");
        s.push_str(if self.has_more { "true" } else { "false" });
        s.push('}');
        s
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// The messages of a page before they are put in their final order.
struct Filled {
    /// The ID and the serialized message, in the order of the rows.
    items: Vec<(i64, String)>,
    /// There are messages after the last one taken.
    more: bool,
    /// One of the messages is a preview.
    truncated: bool,
}

impl Filled {
    /// The page of these messages. `items` are in ascending order of ID by now.
    fn into_page(self, skipped: Option<Skipped>) -> Page {
        Page {
            first_id: self.items.first().map(|(id, _)| *id),
            last_id: self.items.last().map(|(id, _)| *id),
            items: self.items.into_iter().map(|(_, item)| item).collect(),
            has_more: self.more,
            truncated: self.truncated,
            skipped,
        }
    }
}

/// Builds a page from rows that come in output order (`rows` holds up to
/// `limit + 1`). A message that does not fit on a non-empty page
/// stays for the next one; if it does not fit on an empty page either, a preview is returned.
/// The limit counts the messages as they are serialized, so a page keeps to
/// `max_bytes` in either format.
fn fill_page(rows: &[Row], limit: usize, max_bytes: usize, format: Format) -> Filled {
    let budget = max_bytes.clamp(MIN_PAGE_BUDGET, PAGE_BUDGET) - ENVELOPE_RESERVE;
    let mut used = 0usize;
    let mut out: Vec<(i64, String)> = Vec::new();
    let mut more = rows.len() > limit;
    let mut truncated = false;
    for row in rows.iter().take(limit) {
        let full = if (row.size as usize) < budget {
            Some(render(row, false, format))
        } else {
            None
        };
        let fits = |s: &String, used: usize| used + s.len() < budget;
        match full {
            Some(item) if fits(&item, used) => {
                used += item.len() + 1;
                out.push((row.id, item));
            }
            _ if out.is_empty() => {
                let item = render(row, true, format);
                used += item.len() + 1;
                out.push((row.id, item));
                truncated = true;
            }
            _ => {
                more = true;
                break;
            }
        }
    }
    Filled {
        items: out,
        more,
        truncated,
    }
}

pub struct NewQuery {
    pub chat: String,
    pub reader: String,
    pub limit: usize,
    /// Limit of a serialized page, from `MIN_PAGE_BUDGET` to `PAGE_BUDGET`.
    pub max_bytes: usize,
    pub start_at: StartAt,
    pub tail: u32,
    /// How the messages of the page are serialized.
    pub format: Format,
    /// The free-space threshold: below it a wait in a chat that has no
    /// message yet leaves no position behind (see `fetch_new`).
    pub storage: std::sync::Arc<Storage>,
}

/// A participant's position in a chat: a row of `cursors`, or of
/// `temp.pending_cursors` while the disk is full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Position {
    /// The acknowledged position.
    acked: i64,
    /// Where the first read began: the messages up to this ID were left
    /// behind, except the ones addressed to the participant in `tail` mode.
    /// `None` for a position written by the 0.1.0 prototype or by an
    /// acknowledgement that came before any read: nothing was left behind.
    start: Option<i64>,
    /// Messages from others that were left behind.
    skipped: i64,
    /// How many of them are addressed to the participant.
    skipped_to: i64,
}

/// Where a position is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kept {
    Written,
    /// In `temp.pending_cursors`: it could not be written for lack of space.
    InMemory,
}

/// The start position of a participant who comes to a chat for the first time.
///
/// `start`: from the first message. `end`: after the last one, so only what
/// comes later. `tail`: the last `tail` messages from others, and before them
/// every message from others addressed to the participant: a request that was
/// sent before the recipient opened the chat is never left behind. For that
/// the acknowledged position starts just before the first such message, while
/// the start position is the tail boundary; what comes is what lies after the
/// acknowledged position and is either after the boundary or addressed to the
/// participant (see `read_new`). The unrelated messages between an old request
/// and the tail are not read.
fn start_position(
    conn: &Connection,
    chat: &str,
    reader: &str,
    start_at: StartAt,
    tail: u32,
) -> rusqlite::Result<Position> {
    let boundary = match start_at {
        StartAt::Start => 0,
        StartAt::End => last_id_of(conn, chat)?.unwrap_or(0),
        StartAt::Tail => conn
            .query_row(
                "SELECT id FROM messages WHERE chat = ?1 AND sender <> ?2
                 ORDER BY id DESC LIMIT 1 OFFSET ?3",
                params![chat, reader, tail],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0),
    };
    if boundary == 0 {
        return Ok(Position {
            acked: 0,
            start: Some(0),
            skipped: 0,
            skipped_to: 0,
        });
    }
    // Messages from others up to the boundary: how many, how many of them are
    // addressed to the reader, and the first of those.
    let (count, to_you, first_to_you): (i64, i64, Option<i64>) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(recipient IS ?2), 0),
                MIN(CASE WHEN recipient IS ?2 THEN id END)
         FROM messages WHERE chat = ?1 AND id <= ?3 AND sender <> ?2",
        params![chat, reader, boundary],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(match (start_at, first_to_you) {
        (StartAt::Tail, Some(first)) => Position {
            acked: first - 1,
            start: Some(boundary),
            skipped: count - to_you,
            skipped_to: 0,
        },
        _ => Position {
            acked: boundary,
            start: Some(boundary),
            skipped: count,
            skipped_to: to_you,
        },
    })
}

/// Unacknowledged messages from other participants after the reader's cursor.
///
/// A message comes when it is after the acknowledged position and either
/// after the start position or addressed to the reader. For a reader whose
/// first read was in `tail` mode, that is every earlier message addressed to
/// the reader, then the tail; for everybody else, simply every message after
/// the acknowledged position, which is never below the start position there.
///
/// This call does not move the acknowledged position. The only things it writes are
/// the start position of a participant who reads the chat for the first time and the
/// number of messages from others left behind it. The position is also written for a chat
/// that does not exist yet, and it stays across a server restart: whoever started
/// waiting before the first message gets them all. The exception is a server below its
/// free-space threshold: there a chat without messages gets no position, on disk or in
/// memory, so that asking for new names cannot fill what is left of the disk. A wait
/// that is open when the first message comes still gets it (see `api::new_messages`).
/// Until the participant acknowledges a message after the start position, every page
/// repeats the note `skipped`.
///
/// If the disk is full and the start position cannot be written, the page is still
/// returned: reading is promised on a full disk too. The position then stays in
/// server memory (`temp.pending_cursors`), and the following reads start from it
/// however many messages arrive meanwhile: what was shown does not turn into
/// 'skipped'. It reaches the disk on the first read or acknowledgement
/// after space appears. A server restart erases it, and the participant
/// starts as a new one.
pub fn fetch_new(conn: &mut Connection, q: NewQuery) -> Result<Page, ApiError> {
    match read_new(conn, &q, true) {
        Err(e) if crate::error::is_disk_full(&e) => {
            tracing::warn!(
                error = %e,
                "no space left on the disk: the reader's start position stays in server memory"
            );
            Ok(read_new(conn, &q, false)?)
        }
        other => Ok(other?),
    }
}

/// The reader's position in a chat: the written one, or else the one kept in
/// memory while the disk was full.
fn position_of(
    conn: &Connection,
    chat: &str,
    reader: &str,
) -> rusqlite::Result<Option<(Position, Kept)>> {
    let read = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Position> {
        Ok(Position {
            acked: r.get(0)?,
            start: r.get(1)?,
            skipped: r.get(2)?,
            skipped_to: r.get(3)?,
        })
    };
    let written = conn
        .query_row(
            "SELECT acked_id, start_id, skipped, skipped_to FROM cursors
             WHERE chat = ?1 AND reader = ?2",
            params![chat, reader],
            read,
        )
        .optional()?;
    if let Some(p) = written {
        return Ok(Some((p, Kept::Written)));
    }
    let kept = conn
        .query_row(
            "SELECT acked_id, start_id, skipped, skipped_to FROM temp.pending_cursors
             WHERE chat = ?1 AND reader = ?2",
            params![chat, reader],
            read,
        )
        .optional()?;
    Ok(kept.map(|p| (p, Kept::InMemory)))
}

/// One attempt of `fetch_new`. With `persist = false` the database file is only read,
/// and the start position of a new reader is remembered in memory.
fn read_new(conn: &mut Connection, q: &NewQuery, persist: bool) -> rusqlite::Result<Page> {
    let tx = conn.transaction()?;
    let found = position_of(&tx, &q.chat, &q.reader)?;
    let p = match found {
        Some((p, Kept::Written)) => p,
        _ => {
            let p = match found {
                Some((p, _)) => p,
                None => start_position(&tx, &q.chat, &q.reader, q.start_at, q.tail)?,
            };
            // A name that is not a chat yet costs a row for every reader who
            // asks for it. Below the free-space threshold, where no message
            // is accepted either, such a position is not kept at all: the
            // reader comes as a new one once the chat has its first message.
            let nowhere =
                found.is_none() && last_id_of(&tx, &q.chat)?.is_none() && q.storage.space(&tx)?.low;
            if nowhere {
                // Nothing is written.
            } else if persist {
                tx.execute(
                    "INSERT INTO cursors (chat, reader, acked_id, start_id, skipped, skipped_to)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![q.chat, q.reader, p.acked, p.start, p.skipped, p.skipped_to],
                )?;
                // Rolling back this transaction also takes back the in-memory entry.
                tx.execute(
                    "DELETE FROM temp.pending_cursors WHERE chat = ?1 AND reader = ?2",
                    params![q.chat, q.reader],
                )?;
            } else if found.is_none() {
                tx.execute(
                    "INSERT INTO temp.pending_cursors
                         (chat, reader, acked_id, start_id, skipped, skipped_to)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![q.chat, q.reader, p.acked, p.start, p.skipped, p.skipped_to],
                )?;
            }
            p
        }
    };
    let mut rows: Vec<Row> = {
        let mut stmt = tx.prepare_cached(&format!(
            "SELECT {ROW_COLUMNS} FROM messages
             WHERE chat = ?1 AND id > ?2 AND sender <> ?3 AND (id > ?4 OR recipient IS ?3)
             ORDER BY id LIMIT ?5"
        ))?;
        stmt.query_map(
            params![
                q.chat,
                p.acked,
                q.reader,
                p.start.unwrap_or(0),
                (q.limit + 1) as i64
            ],
            read_row,
        )?
        .collect::<rusqlite::Result<_>>()?
    };
    add_attachments(&tx, &mut rows)?;
    // The write may hit the full disk here rather than at INSERT: in WAL mode
    // pages go to the journal at commit. The open transaction will roll back.
    tx.commit()?;
    let filled = fill_page(&rows, q.limit, q.max_bytes, q.format);
    let skipped = match p.start {
        Some(start) if p.acked <= start && p.skipped > 0 => Some(Skipped {
            count: p.skipped,
            to_you: p.skipped_to,
            before: start + 1,
        }),
        _ => None,
    };
    Ok(filled.into_page(skipped))
}

pub enum HistoryBound {
    /// The end of the feed.
    Tail,
    After(i64),
    Before(i64),
}

/// Chat history in ascending ID order, including own messages. Does not touch cursors.
pub fn history(
    conn: &mut Connection,
    chat: &str,
    bound: HistoryBound,
    limit: usize,
    max_bytes: usize,
    format: Format,
) -> Result<Page, ApiError> {
    if last_id_of(conn, chat)?.is_none() {
        return Err(ApiError::not_found(format!("chat '{chat}' does not exist")));
    }
    let fetch = (limit + 1) as i64;
    let (mut rows, backward): (Vec<Row>, bool) = match bound {
        HistoryBound::After(after) => {
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM messages
                 WHERE chat = ?1 AND id > ?2 ORDER BY id LIMIT ?3"
            ))?;
            let rows = stmt
                .query_map(params![chat, after, fetch], read_row)?
                .collect::<rusqlite::Result<_>>()?;
            (rows, false)
        }
        HistoryBound::Before(before) => {
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM messages
                 WHERE chat = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3"
            ))?;
            let rows = stmt
                .query_map(params![chat, before, fetch], read_row)?
                .collect::<rusqlite::Result<_>>()?;
            (rows, true)
        }
        HistoryBound::Tail => {
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM messages
                 WHERE chat = ?1 ORDER BY id DESC LIMIT ?2"
            ))?;
            let rows = stmt
                .query_map(params![chat, fetch], read_row)?
                .collect::<rusqlite::Result<_>>()?;
            (rows, true)
        }
    };
    add_attachments(conn, &mut rows)?;
    let mut filled = fill_page(&rows, limit, max_bytes, format);
    if backward {
        filled.items.reverse();
    }
    Ok(filled.into_page(None))
}

/// The full text of one message.
pub fn message_text(conn: &mut Connection, chat: &str, id: i64) -> Result<String, ApiError> {
    conn.query_row(
        "SELECT body FROM messages WHERE chat = ?1 AND id = ?2",
        params![chat, id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| ApiError::not_found(format!("chat '{chat}' has no message {id}")))
}

/// One message in the form a page shows it (see `render`), with its whole
/// text whatever its size: a page shows a long message as its beginning, and
/// this is where a reader gets the rest in the same form.
pub fn whole_message(
    conn: &mut Connection,
    chat: &str,
    id: i64,
    format: Format,
) -> Result<String, ApiError> {
    let mut row = conn
        .query_row(
            "SELECT id, chat, sender, session_id, recipient, kind, reply_to, ts, size, body
             FROM messages WHERE chat = ?1 AND id = ?2",
            params![chat, id],
            read_row,
        )
        .optional()?
        .ok_or_else(|| ApiError::not_found(format!("chat '{chat}' has no message {id}")))?;
    add_attachments(conn, std::slice::from_mut(&mut row))?;
    Ok(render(&row, false, format))
}

#[derive(Serialize)]
pub struct ChatInfo {
    pub chat: String,
    pub last_id: i64,
    pub last_ts: String,
    pub messages: i64,
}

/// The most chats one `GET /chats` answers with.
pub const MAX_CHATS: usize = 1000;

/// Chats by latest activity. The list comes from the summary table, which is
/// updated together with the messages, so the whole history is not read for it.
///
/// The chats `scope` allows, the most recently used first: up to `limit` of
/// them, those whose last message is older than `before` when it is given.
/// The second value says that there are more. The scope is applied before
/// the limit, so a page is short only when the list ends.
pub fn chats(
    conn: &mut Connection,
    scope: &ChatScope,
    before: Option<i64>,
    limit: usize,
) -> Result<(Vec<ChatInfo>, bool), ApiError> {
    let mut stmt = conn.prepare_cached(
        "SELECT chat, last_id, last_ts, messages FROM chats
         WHERE ?1 IS NULL OR last_id < ?1 ORDER BY last_id DESC",
    )?;
    let mut rows = stmt.query(params![before])?;
    let mut list = Vec::new();
    while let Some(r) = rows.next()? {
        let chat: String = r.get(0)?;
        if !scope.allows(&chat) {
            continue;
        }
        if list.len() == limit {
            return Ok((list, true));
        }
        list.push(ChatInfo {
            chat,
            last_id: r.get(1)?,
            last_ts: r.get(2)?,
            messages: r.get(3)?,
        });
    }
    Ok((list, false))
}

// ---------------------------------------------------------------------------
// Inbox: what is unread across all chats

/// The start of the latest unread message shown in the inbox, in bytes of text.
pub const INBOX_PREVIEW_BYTES: usize = 200;

/// One chat of the inbox: what is unread there for one participant.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct InboxChat {
    pub chat: String,
    /// Messages from other participants after the reader's position.
    pub unread: i64,
    /// How many of them are addressed to the reader.
    pub to_you: i64,
    /// The newest of them.
    pub latest_id: i64,
    pub latest_ts: String,
    pub latest_from: String,
    pub latest_type: String,
    /// The start of its text, up to `INBOX_PREVIEW_BYTES`, cut between characters.
    pub latest_preview: String,
    /// True when the text is longer than the preview.
    pub latest_truncated: bool,
}

/// The chats the scope allows as a JSON list of names, for a query that
/// compares with `json_each`; `None`, which such a query takes for "any", when
/// the scope is every chat. Every chat with a message is in the summary table.
fn allowed_chats(conn: &Connection, scope: &ChatScope) -> rusqlite::Result<Option<String>> {
    if *scope == ChatScope::All {
        return Ok(None);
    }
    let names: Vec<String> = conn
        .prepare_cached("SELECT chat FROM chats")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let allowed: Vec<_> = names.into_iter().filter(|c| scope.allows(c)).collect();
    Ok(Some(serde_json::json!(allowed).to_string()))
}

pub struct InboxQuery {
    pub reader: String,
    /// Chats outside it are passed over before anything is counted there.
    pub scope: ChatScope,
    /// Only chats that have unread messages addressed to the reader.
    pub to_me: bool,
    /// `Inbox::seen` of an earlier call of the same query that found nothing.
    /// Such a caller is waiting, and its list can only get an entry through a
    /// message that is newer than that, in a chat the caller may use, and only
    /// for the chat of that message: no chat is gone through until there is
    /// one, and then only those chats. A caller whose scope has changed starts
    /// anew.
    pub since: Option<i64>,
}

pub struct Inbox {
    /// Chats with unread messages addressed to the reader first, then by the
    /// latest unread message, newest first.
    pub chats: Vec<InboxChat>,
    /// The largest message ID at the moment of the call.
    pub seen: i64,
}

/// What the inbox has counted in one chat for one reader: the messages from
/// other participants with an ID above `position` and up to `upto` that
/// `/new` gives the reader, those after `start` or addressed to the reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counted {
    /// The reader's position the count starts after.
    position: i64,
    /// The reader's start position (see `read_new`); 0 when nothing was left behind.
    start: i64,
    /// Every message up to this ID has been looked at.
    upto: i64,
    unread: i64,
    to_you: i64,
    /// The newest of the counted messages; none when nothing is unread.
    latest_id: Option<i64>,
}

/// Messages from other participants in `chat` with an ID above `after` and up
/// to `upto` that `/new` gives a reader whose start position is `start`:
/// how many, how many of them are addressed to the reader, and the newest.
fn count_from_others(
    conn: &Connection,
    chat: &str,
    reader: &str,
    start: i64,
    after: i64,
    upto: i64,
) -> rusqlite::Result<(i64, i64, Option<i64>)> {
    conn.prepare_cached(
        "SELECT COUNT(*), COALESCE(SUM(recipient IS ?2), 0), MAX(id) FROM messages
         WHERE chat = ?1 AND id > ?3 AND id <= ?4 AND sender <> ?2
           AND (id > ?5 OR recipient IS ?2)",
    )?
    .query_row(params![chat, reader, after, upto, start], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
}

/// The count for one chat as of now: for a reader at `position` with the
/// start position `start` (the two come as `at`), in a database whose largest
/// message ID is `seen`. `last_id` is the last message of the
/// chat and `kept` is what an earlier call counted, if any.
///
/// Counting a chat means reading every unread message in it, so it is done
/// once: later calls take what was kept and look only at what changed since.
/// Messages are never changed or removed one by one and IDs are never given
/// out twice, so there are just two kinds of change. New messages are added
/// to the count. Messages the reader has acknowledged in the meantime are
/// taken out of it. A message is thus read for a reader when it is counted
/// and at most once more when it is acknowledged, however often the inbox is
/// asked for.
///
/// `None`: nothing is unread and there is nothing to keep.
fn counted_now(
    conn: &Connection,
    chat: &str,
    reader: &str,
    at: (i64, i64),
    last_id: i64,
    seen: i64,
    kept: Option<Counted>,
) -> rusqlite::Result<Option<Counted>> {
    let (position, start) = at;
    let count_anew = || -> rusqlite::Result<Counted> {
        let (unread, to_you, latest_id) =
            count_from_others(conn, chat, reader, start, position, seen)?;
        Ok(Counted {
            position,
            start,
            upto: seen,
            unread,
            to_you,
            latest_id,
        })
    };
    let now = match kept {
        // The reader is at the end of the chat: nothing to read, nothing to keep.
        None if position >= last_id => return Ok(None),
        None => count_anew()?,
        // A count made for another start position does not go on: the
        // reader's first read came in between.
        Some(k) if k.start != start => count_anew()?,
        // The same position and no message since: the count stands as it is.
        Some(k) if k.position == position && last_id <= k.upto => return Ok(Some(k)),
        Some(k) if k.position <= position => {
            let mut now = k;
            if position >= k.upto {
                // Everything that was counted is acknowledged.
                (now.unread, now.to_you, now.latest_id) = (0, 0, None);
            } else if position > k.position && k.unread > 0 {
                // Part of what was counted is acknowledged. Either take those
                // messages out of the count or count the ones that are left,
                // whichever is the shorter stretch of IDs to read.
                if position - k.position <= k.upto - position {
                    let (gone, gone_to_you, _) =
                        count_from_others(conn, chat, reader, start, k.position, position)?;
                    now.unread -= gone;
                    now.to_you -= gone_to_you;
                    if now.latest_id.is_some_and(|id| id <= position) {
                        now.latest_id = None;
                    }
                } else {
                    (now.unread, now.to_you, now.latest_id) =
                        count_from_others(conn, chat, reader, start, position, k.upto)?;
                }
            }
            // `seen` is below `k.upto` when the chat that held the newest
            // messages was deleted since. This chat then has nothing new: a
            // new message gets an ID above every ID there ever was.
            let (new, new_to_you, newest) =
                count_from_others(conn, chat, reader, start, position.max(k.upto), seen)?;
            now.unread += new;
            now.to_you += new_to_you;
            now.latest_id = newest.or(now.latest_id);
            now.position = position;
            now.upto = seen;
            // What was kept and what the database holds must agree. If they
            // ever do not, the database is right.
            let sound = now.to_you >= 0
                && now.to_you <= now.unread
                && (now.unread > 0) == now.latest_id.is_some();
            if sound { now } else { count_anew()? }
        }
        // A position that moved back does not continue what was kept.
        Some(_) => count_anew()?,
    };
    conn.prepare_cached(
        "INSERT OR REPLACE INTO temp.inbox_counts
            (chat, reader, position, start, upto, unread, to_you, latest_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute(params![
        chat,
        reader,
        now.position,
        now.start,
        now.upto,
        now.unread,
        now.to_you,
        now.latest_id
    ])?;
    Ok(Some(now))
}

/// What is unread for a participant in every chat: the messages from other
/// participants that `/new` gives the reader, those after the reader's
/// position and, for a reader whose first read left messages behind, after
/// the start position or addressed to the reader. A chat the reader has no
/// position in counts whole. Chats with nothing unread are left out.
///
/// The reader's position is the acknowledged one. A reader whose first read of
/// a chat happened on a full disk has the start position in server memory
/// instead (see `fetch_new`); it counts the same way.
///
/// Nothing is written to the database: no position is moved or created, so
/// the call is the same on a full disk. A chat the reader never read stays
/// one the reader never read. The list of chats comes from the summary table,
/// like `GET /chats`.
///
/// The counts are kept in server memory (`temp.inbox_counts`) and brought up
/// to date on every call (see `counted_now`): an agent that asks again and
/// again without acknowledging anything does not make the server read the
/// same unread messages each time. All requests share the one database
/// thread, so a slow inbox would hold up everybody else.
pub fn inbox(conn: &mut Connection, q: &InboxQuery) -> Result<Inbox, ApiError> {
    // One transaction: every statement sees the same state of the database,
    // and the kept counts change together or not at all.
    let tx = conn.transaction()?;
    let seen: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| {
        r.get(0)
    })?;
    // For a caller that waits: the chats that got a message which can put
    // them on its list since the last look, the ones the caller may use.
    let fresh = match q.since {
        None => None,
        Some(since) => {
            let chats: Vec<String> = tx
                .prepare_cached(
                    "SELECT DISTINCT chat FROM messages
                     WHERE id > ?1 AND sender <> ?2 AND (?3 = 0 OR recipient IS ?2)",
                )?
                .query_map(params![since, q.reader, q.to_me], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let chats: Vec<String> = chats.into_iter().filter(|c| q.scope.allows(c)).collect();
            if chats.is_empty() {
                return Ok(Inbox {
                    chats: Vec::new(),
                    seen,
                });
            }
            Some(serde_json::json!(chats).to_string())
        }
    };
    // Every chat with the reader's position in it and what was counted before.
    // The written position comes first, the one kept in memory second.
    // (chat, last ID, (position, start), the count kept).
    //
    // A waiting caller's list was empty at the last look, so only the chats
    // with such a message are gone through: the cost of a wake-up follows the
    // new messages, not the number of chats on the server.
    //
    // Both forms of the statement take the same two parameters: the second is
    // the list of those chats as JSON, or NULL for a look through every chat.
    type Known = (String, i64, (i64, i64), Option<Counted>);
    let known: Vec<Known> = {
        let chats = if fresh.is_some() {
            "json_each(?2) fresh CROSS JOIN chats c ON c.chat = fresh.value"
        } else {
            "chats c"
        };
        let mut stmt = tx.prepare_cached(&format!(
            "SELECT c.chat, c.last_id,
                    COALESCE(w.acked_id, p.acked_id, 0),
                    CASE WHEN w.reader IS NOT NULL THEN COALESCE(w.start_id, 0)
                         ELSE COALESCE(p.start_id, 0) END,
                    k.position, k.start, k.upto, k.unread, k.to_you, k.latest_id
             FROM {chats}
             LEFT JOIN cursors w ON w.chat = c.chat AND w.reader = ?1
             LEFT JOIN temp.pending_cursors p ON p.chat = c.chat AND p.reader = ?1
             LEFT JOIN temp.inbox_counts k ON k.chat = c.chat AND k.reader = ?1
             WHERE ?2 IS NULL OR c.chat IS NOT NULL"
        ))?;
        stmt.query_map(params![q.reader, fresh], |r| {
            let kept = match r.get::<_, Option<i64>>(4)? {
                Some(position) => Some(Counted {
                    position,
                    start: r.get(5)?,
                    upto: r.get(6)?,
                    unread: r.get(7)?,
                    to_you: r.get(8)?,
                    latest_id: r.get(9)?,
                }),
                None => None,
            };
            Ok((r.get(0)?, r.get(1)?, (r.get(2)?, r.get(3)?), kept))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    let mut chats = Vec::new();
    {
        // The start of the text is taken by bytes, as for the preview of a
        // large message: `substr` on text cuts the string at a zero byte. The 4
        // spare bytes keep a character from being split.
        let mut latest = tx.prepare_cached(
            "SELECT ts, sender, kind, size, substr(CAST(body AS BLOB), 1, ?2)
             FROM messages WHERE id = ?1",
        )?;
        for (chat, last_id, at, kept) in known {
            if !q.scope.allows(&chat) {
                continue;
            }
            let Some(now) = counted_now(&tx, &chat, &q.reader, at, last_id, seen, kept)? else {
                continue;
            };
            let Some(latest_id) = now.latest_id else {
                continue;
            };
            if q.to_me && now.to_you == 0 {
                continue;
            }
            let (latest_ts, latest_from, latest_type, size, start): (_, _, _, i64, String) = latest
                .query_row(params![latest_id, (INBOX_PREVIEW_BYTES + 4) as i64], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        text_prefix(r.get_ref(4)?)?,
                    ))
                })?;
            let preview = truncate_utf8(&start, INBOX_PREVIEW_BYTES);
            chats.push(InboxChat {
                chat,
                unread: now.unread,
                to_you: now.to_you,
                latest_id,
                latest_ts,
                latest_from,
                latest_type,
                latest_truncated: (preview.len() as i64) < size,
                latest_preview: preview.to_owned(),
            });
        }
    }
    // Only the counts kept in memory were written: nothing reaches the disk.
    tx.commit()?;
    // Sorted here and not by SQLite: nothing has to be kept aside for it.
    // No two entries have the same latest ID, so the order is always the same.
    chats.sort_by(|a, b| {
        (b.to_you > 0)
            .cmp(&(a.to_you > 0))
            .then(b.latest_id.cmp(&a.latest_id))
    });
    Ok(Inbox { chats, seen })
}

// ---------------------------------------------------------------------------
// Read positions of a chat

/// A participant's read position in a chat, for `GET /c/{chat}/readers`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Reader {
    pub name: String,
    pub owner: bool,
    /// No longer in the configuration, but still with a position in the chat.
    pub removed: bool,
    /// The acknowledged position; 0 when nothing was acknowledged.
    pub acked_id: i64,
    /// `read`, `behind` or `not_read` (see `readers`).
    pub state: &'static str,
    /// Messages from others that `/new` still has for the reader, counted as
    /// `GET /inbox` counts them.
    pub unread: i64,
}

/// The read position of every participant in a chat: the participants given
/// (name, owner), in that order, then the readers with a position in the
/// chat that are not among them, by name, marked as removed.
///
/// - `not_read`: no position in the chat: the participant never read it
///   through `/new` and acknowledged nothing there.
/// - `read`: a position, and nothing that `/new` would give: no message from
///   someone else after it. The reader's own later messages do not count,
///   because `/new` never gives them and so the reader never acknowledges
///   them.
/// - `behind`: a position with messages from others still unread, also a
///   position of 0 written by a wait in the chat before its first message.
///
/// A start position kept in memory on a full disk counts like a written one,
/// as in the inbox. Nothing is written to the database: only the counts the
/// inbox keeps in memory are brought up to date. A chat without messages is
/// `404`, as for the history.
pub fn readers(
    conn: &mut Connection,
    chat: &str,
    participants: &[(String, bool)],
) -> Result<Vec<Reader>, ApiError> {
    let tx = conn.transaction()?;
    let Some(last_id) = last_id_of(&tx, chat)? else {
        return Err(ApiError::not_found(format!("chat '{chat}' does not exist")));
    };
    let seen: i64 = tx.query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| {
        r.get(0)
    })?;
    // Every position in the chat: the written one first, the one kept in memory second.
    let positions: std::collections::BTreeMap<String, (i64, i64)> = tx
        .prepare_cached(
            "SELECT r.reader, COALESCE(w.acked_id, p.acked_id, 0),
                    CASE WHEN w.reader IS NOT NULL THEN COALESCE(w.start_id, 0)
                         ELSE COALESCE(p.start_id, 0) END
             FROM (SELECT reader FROM cursors WHERE chat = ?1
                   UNION SELECT reader FROM temp.pending_cursors WHERE chat = ?1) r
             LEFT JOIN cursors w ON w.chat = ?1 AND w.reader = r.reader
             LEFT JOIN temp.pending_cursors p ON p.chat = ?1 AND p.reader = r.reader",
        )?
        .query_map(params![chat], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<rusqlite::Result<_>>()?;
    let removed = positions
        .keys()
        .filter(|name| !participants.iter().any(|(p, _)| p == *name))
        .map(|name| (name.clone(), false, true));
    let everyone: Vec<(String, bool, bool)> = participants
        .iter()
        .map(|(name, owner)| (name.clone(), *owner, false))
        .chain(removed)
        .collect();
    let mut out = Vec::with_capacity(everyone.len());
    {
        let mut kept_stmt = tx.prepare_cached(
            "SELECT position, start, upto, unread, to_you, latest_id
             FROM temp.inbox_counts WHERE chat = ?1 AND reader = ?2",
        )?;
        for (name, owner, removed) in everyone {
            let at = positions.get(&name).copied();
            let kept = kept_stmt
                .query_row(params![chat, name], |r| {
                    Ok(Counted {
                        position: r.get(0)?,
                        start: r.get(1)?,
                        upto: r.get(2)?,
                        unread: r.get(3)?,
                        to_you: r.get(4)?,
                        latest_id: r.get(5)?,
                    })
                })
                .optional()?;
            let counted = counted_now(&tx, chat, &name, at.unwrap_or((0, 0)), last_id, seen, kept)?;
            let unread = counted.map_or(0, |c| c.unread);
            let state = match at {
                None => "not_read",
                Some(_) if unread == 0 => "read",
                Some(_) => "behind",
            };
            out.push(Reader {
                name,
                owner,
                removed,
                acked_id: at.map_or(0, |(acked, _)| acked),
                state,
                unread,
            });
        }
    }
    // Only the counts kept in memory were written: nothing reaches the disk.
    tx.commit()?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// Requests without an answer

/// The most requests on one page of `GET /requests`.
pub const MAX_REQUESTS: usize = 50;
/// How many requests, answered or not, one call of `GET /requests` looks at
/// before it stops and leaves the older ones for the next call. Answered
/// requests and those the filters leave out cost a look each as well, the web
/// page asks every few seconds, and the database thread serves every other
/// request too.
pub const REQUESTS_BUDGET: usize = 10_000;

/// One page of `GET /requests`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct RequestsPage {
    pub requests: Vec<OpenRequest>,
    /// True when older requests are left: the page is full, or the call
    /// looked at as many as it may (then the page can even be empty).
    pub has_more: bool,
    /// With `has_more`: the `before` of the next page. Below it nothing has
    /// been looked at yet.
    pub next_before: Option<i64>,
}

/// A request without an answer, for `GET /requests`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct OpenRequest {
    pub id: i64,
    pub chat: String,
    pub from: String,
    pub to: Option<String>,
    pub ts: String,
    /// The start of the text, up to `INBOX_PREVIEW_BYTES`, cut between characters.
    pub preview: String,
    /// True when the text is longer than the preview.
    pub truncated: bool,
    /// For a request to a participant: whether that participant's
    /// acknowledged position in the chat has reached the request. `None` for
    /// a request to everyone.
    pub read_by_addressee: Option<bool>,
}

pub struct RequestsQuery {
    pub scope: ChatScope,
    pub chat: Option<String>,
    pub to: Option<String>,
    pub from: Option<String>,
    /// Only requests with a smaller ID.
    pub before: Option<i64>,
    pub limit: usize,
}

/// How many requests below the ID ?1 are in the chats ?3, ?2 at most, and the
/// oldest of them. The `+` keeps SQLite from looking for them through the
/// index of the chats: that would read every message of those chats, requests
/// or not, at each call. This way it goes down `messages_requests` from the
/// newest and stops at the limit.
const REQUESTS_IN_CHATS_SQL: &str = "SELECT COUNT(*), MIN(id) FROM (SELECT id FROM messages
         WHERE kind = 'request' AND id < ?1 AND +chat IN (SELECT value FROM json_each(?3))
         ORDER BY id DESC LIMIT ?2)";

/// Requests without an answer, newest first: ?1 chat, ?2 to, ?3 from (each
/// NULL for any), ?4 how many, ?5 below which ID, ?6 bytes of text to read
/// for the preview, ?7 the chats the caller may use (see `allowed_chats`): a
/// request elsewhere does not count against ?4. ?8 is the oldest request
/// the call looks at (see `REQUESTS_BUDGET`). The requests are found through `messages_requests`, which
/// holds only requests, their replies through `messages_replies`: a lookup
/// for each request, which is cheap only with that index.
const REQUESTS_SQL: &str = "SELECT m.id, m.chat, m.sender, m.recipient, m.ts, m.size,
                substr(CAST(m.body AS BLOB), 1, ?6),
                CASE WHEN m.recipient IS NULL THEN NULL
                     ELSE COALESCE(w.acked_id, p.acked_id, 0) >= m.id END
         FROM messages m
         LEFT JOIN cursors w ON w.chat = m.chat AND w.reader = m.recipient
         LEFT JOIN temp.pending_cursors p ON p.chat = m.chat AND p.reader = m.recipient
         WHERE m.kind = 'request' AND m.id < ?5 AND m.id >= ?8
           AND (?1 IS NULL OR m.chat = ?1)
           AND (?2 IS NULL OR m.recipient = ?2)
           AND (?3 IS NULL OR m.sender = ?3)
           AND (?7 IS NULL OR m.chat IN (SELECT value FROM json_each(?7)))
           AND NOT EXISTS (
               SELECT 1 FROM messages r
               WHERE r.reply_to = m.id AND r.sender <> m.sender
                 AND (m.recipient IS NULL OR r.sender = m.recipient))
         ORDER BY m.id DESC
         LIMIT ?4";

/// The same for a database without `messages_replies` (one from an earlier
/// version that started on a full disk, before the server could create the
/// index). Looking up the replies of each request would read every message
/// once per request; here the answered requests are collected in one pass
/// over the replies, and the requests are then read from the newest down,
/// each checked against that list.
const REQUESTS_SQL_UNINDEXED: &str = "WITH answered (id) AS (
             SELECT r.reply_to FROM messages r JOIN messages q ON q.id = r.reply_to
             WHERE r.reply_to IS NOT NULL AND q.kind = 'request' AND r.sender <> q.sender
               AND (q.recipient IS NULL OR r.sender = q.recipient))
         SELECT m.id, m.chat, m.sender, m.recipient, m.ts, m.size,
                substr(CAST(m.body AS BLOB), 1, ?6),
                CASE WHEN m.recipient IS NULL THEN NULL
                     ELSE COALESCE(w.acked_id, p.acked_id, 0) >= m.id END
         FROM messages m
         LEFT JOIN cursors w ON w.chat = m.chat AND w.reader = m.recipient
         LEFT JOIN temp.pending_cursors p ON p.chat = m.chat AND p.reader = m.recipient
         WHERE m.kind = 'request' AND m.id < ?5 AND m.id >= ?8
           AND (?1 IS NULL OR m.chat = ?1)
           AND (?2 IS NULL OR m.recipient = ?2)
           AND (?3 IS NULL OR m.sender = ?3)
           AND (?7 IS NULL OR m.chat IN (SELECT value FROM json_each(?7)))
           AND m.id NOT IN (SELECT id FROM answered)
         ORDER BY m.id DESC
         LIMIT ?4";

/// The query of requests that suits the database: the one with a lookup for
/// each request only when the index of replies is there.
fn requests_sql(conn: &Connection) -> rusqlite::Result<&'static str> {
    Ok(if replies_are_indexed(conn)? {
        REQUESTS_SQL
    } else {
        REQUESTS_SQL_UNINDEXED
    })
}

fn replies_are_indexed(conn: &Connection) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master
         WHERE type = 'index' AND name = 'messages_replies')",
    )?
    .query_row([], |r| r.get(0))
}

/// Requests (`type=request`) without an answer, newest first; true when there
/// are older ones. A request is answered by a later message of the same chat
/// whose `reply_to` is the request, from someone other than its sender; for a
/// request to a participant, only from that participant. A reply without
/// `reply_to` does not count. Reads only.
pub fn requests_within(
    conn: &mut Connection,
    q: &RequestsQuery,
    budget: usize,
) -> Result<RequestsPage, ApiError> {
    let sql = requests_sql(conn)?;
    let allowed = allowed_chats(conn, &q.scope)?;
    let before = q.before.unwrap_or(i64::MAX);
    // The oldest request the call looks at, when there are more than it may
    // look at. For a caller limited to some chats only the requests there
    // count: `next_before` and an empty page with `has_more` would otherwise
    // tell of requests in the other chats.
    let count = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
    let (looked_at, oldest): (i64, Option<i64>) = match &allowed {
        None => conn
            .prepare_cached(
                "SELECT COUNT(*), MIN(id) FROM (SELECT id FROM messages
                 WHERE kind = 'request' AND id < ?1 ORDER BY id DESC LIMIT ?2)",
            )?
            .query_row(params![before, budget as i64], count)?,
        Some(chats) => conn
            .prepare_cached(REQUESTS_IN_CHATS_SQL)?
            .query_row(params![before, budget as i64, chats], count)?,
    };
    let cut = looked_at as usize >= budget;
    let oldest = oldest.unwrap_or(0);
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt
        .query_map(
            params![
                q.chat,
                q.to,
                q.from,
                (q.limit + 1) as i64,
                before,
                (INBOX_PREVIEW_BYTES + 4) as i64,
                allowed,
                oldest
            ],
            |r| {
                let size: i64 = r.get(5)?;
                let start = text_prefix(r.get_ref(6)?)?;
                let preview = truncate_utf8(&start, INBOX_PREVIEW_BYTES).to_owned();
                Ok(OpenRequest {
                    id: r.get(0)?,
                    chat: r.get(1)?,
                    from: r.get(2)?,
                    to: r.get(3)?,
                    ts: r.get(4)?,
                    truncated: (preview.len() as i64) < size,
                    preview,
                    read_by_addressee: r.get(7)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut requests = rows;
    let full = requests.len() > q.limit;
    requests.truncate(q.limit);
    // A full page goes on below its last request; a call that looked at all
    // it may goes on below the oldest request it looked at.
    let next_before = match (full, cut) {
        (true, _) => requests.last().map(|r| r.id),
        (false, true) => Some(oldest),
        (false, false) => None,
    };
    Ok(RequestsPage {
        has_more: next_before.is_some(),
        requests,
        next_before,
    })
}

/// `requests_within` with the budget of the server, as tests ask for it.
#[cfg(test)]
pub fn requests(
    conn: &mut Connection,
    q: &RequestsQuery,
) -> Result<(Vec<OpenRequest>, bool), ApiError> {
    let page = requests_within(conn, q, REQUESTS_BUDGET)?;
    Ok((page.requests, page.has_more))
}

// ---------------------------------------------------------------------------
// Search

/// The most results on one page of `GET /search`.
pub const MAX_SEARCH_RESULTS: usize = 50;
/// The most characters of the text to search for, after trimming.
pub const MAX_SEARCH_TEXT: usize = 200;
/// The most bytes of a snippet.
pub const SNIPPET_BYTES: usize = 200;
/// How much one call of `GET /search` may read before it stops and leaves
/// the rest for the next call: bytes of message text, plus `SEARCH_ROW_COST`
/// for every message looked at. A full disk or a long history does not
/// matter to a search, but the database thread serves every other request
/// too, and a search must not hold it for long.
pub const SEARCH_BUDGET: usize = 8 * 1024 * 1024;
/// What looking at one message costs against `SEARCH_BUDGET`, besides its
/// text: also a message that the filters leave out is not free.
const SEARCH_ROW_COST: usize = 256;

/// A message that has the text, for `GET /search`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub id: i64,
    pub chat: String,
    pub from: String,
    pub to: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub reply_to: Option<i64>,
    pub ts: String,
    /// The size of the whole text in bytes.
    pub size: i64,
    /// Up to `SNIPPET_BYTES` of the text around the first match, cut
    /// between characters; it holds the match whole, unless the match itself
    /// is longer than that.
    pub snippet: String,
    /// The text goes on before the snippet.
    #[serde(skip)]
    pub cut_before: bool,
    /// The text goes on after the snippet.
    #[serde(skip)]
    pub cut_after: bool,
}

/// One page of `GET /search`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SearchPage {
    pub results: Vec<SearchHit>,
    /// True when older messages are left to search: the page is full, or the
    /// call read as much as it may (then the page can even be empty).
    pub has_more: bool,
    /// With `has_more`: the `before` of the next page. Below it nothing has
    /// been looked at yet.
    pub next_before: Option<i64>,
}

pub struct SearchQuery {
    pub scope: ChatScope,
    /// What to search for: any case, already trimmed.
    pub text: String,
    pub chat: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub kind: Option<String>,
    /// Only messages with a smaller ID.
    pub before: Option<i64>,
    pub limit: usize,
    /// How much the call may read, see `SEARCH_BUDGET`.
    pub budget: usize,
}

/// The messages below ?1, newest first, with the text only of those that
/// pass the filters ?3 sender, ?4 recipient, ?5 type (each NULL for any).
/// The text is behind `CASE`, so the text of a message that is left out is
/// not read at all. `ts` and `size` lie after the text in the row: they are
/// read for the results only.
const SEARCH_SQL: &str = "SELECT id, chat, sender, recipient, kind, reply_to,
            CASE WHEN (?3 IS NULL OR sender = ?3) AND (?4 IS NULL OR recipient = ?4)
                      AND (?5 IS NULL OR kind = ?5) THEN body END
     FROM messages WHERE id < ?1 ORDER BY id DESC";

/// The same in one chat ?2, through the index `messages_chat_id`.
const SEARCH_IN_CHAT_SQL: &str = "SELECT id, chat, sender, recipient, kind, reply_to,
            CASE WHEN (?3 IS NULL OR sender = ?3) AND (?4 IS NULL OR recipient = ?4)
                      AND (?5 IS NULL OR kind = ?5) THEN body END
     FROM messages WHERE chat = ?2 AND id < ?1 ORDER BY id DESC";

/// The same in the chats ?6 (see `allowed_chats`), without looking at a
/// message of any other chat, however many there are: neither the caller's
/// page nor the time of the database thread depends on them.
///
/// `latest` is a queue that starts with the newest message of each chat.
/// `ORDER BY` in a recursive query gives out the largest ID of the queue
/// first, and the row given out puts the message before it in the same chat
/// into the queue. So the messages of all these chats come newest first, for
/// one lookup in the index `messages_chat_id` per chat at the start and one
/// per message, and only as far as the caller reads: SQLite runs `latest` as
/// a coroutine, which `CROSS JOIN` makes sure of. An empty chat gives a NULL,
/// which comes last and is no message.
const SEARCH_IN_CHATS_SQL: &str = "WITH RECURSIVE latest(id, chat) AS (
         SELECT (SELECT max(id) FROM messages WHERE chat = allowed.value AND id < ?1), allowed.value
             FROM json_each(?6) AS allowed
         UNION ALL
         SELECT (SELECT max(id) FROM messages WHERE chat = latest.chat AND id < latest.id), latest.chat
             FROM latest WHERE latest.id IS NOT NULL
         ORDER BY 1 DESC)
     SELECT m.id, m.chat, sender, recipient, kind, reply_to,
            CASE WHEN (?3 IS NULL OR sender = ?3) AND (?4 IS NULL OR recipient = ?4)
                      AND (?5 IS NULL OR kind = ?5) THEN body END
     FROM latest CROSS JOIN messages AS m WHERE m.id = latest.id";

/// A text with every character lowered on its own (so the length of each
/// character's lowered form is known, see `find_folded`), and whether the
/// text is ASCII: then the lowered text has the same byte offsets.
fn fold(s: &str) -> (std::borrow::Cow<'_, str>, bool) {
    use std::borrow::Cow;
    if s.is_ascii() {
        if s.bytes().any(|b| b.is_ascii_uppercase()) {
            (Cow::Owned(s.to_ascii_lowercase()), true)
        } else {
            (Cow::Borrowed(s), true)
        }
    } else {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            if c.is_ascii() {
                out.push(c.to_ascii_lowercase());
            } else {
                out.extend(c.to_lowercase());
            }
        }
        (Cow::Owned(out), false)
    }
}

/// The first place in `text` where `needle` (already folded) occurs in any
/// case: its start and end as byte offsets in `text`, on character
/// boundaries. A match that begins or ends inside the lowered form of a
/// character takes in the whole character.
fn find_folded(text: &str, needle: &str) -> Option<(usize, usize)> {
    let (folded, ascii) = fold(text);
    let start = folded.find(needle)?;
    let end = start + needle.len();
    if ascii {
        return Some((start, end));
    }
    let mut at = 0;
    let mut first = None;
    for (i, c) in text.char_indices() {
        let next = at + c.to_lowercase().map(char::len_utf8).sum::<usize>();
        if first.is_none() && start < next {
            first = Some(i);
        }
        if end <= next {
            return first.map(|f| (f, i + c.len_utf8()));
        }
        at = next;
    }
    None
}

/// Up to `SNIPPET_BYTES` of `text` around `start..end`: the room the match
/// leaves is shared between both sides, and what one side cannot use goes to
/// the other. The ends move inward to character boundaries. A match longer
/// than the snippet is shown from its start. Also whether the text goes on
/// before and after the snippet.
fn snippet(text: &str, start: usize, end: usize) -> (&str, bool, bool) {
    let (from, to) = if end - start >= SNIPPET_BYTES {
        (start, start + SNIPPET_BYTES)
    } else {
        let room = SNIPPET_BYTES - (end - start);
        let room_before = start;
        let room_after = text.len() - end;
        let mut before = room / 2;
        let mut after = room - before;
        if before > room_before {
            after += before - room_before;
            before = room_before;
        }
        if after > room_after {
            before = (before + after - room_after).min(room_before);
            after = room_after;
        }
        (start - before, end + after)
    };
    let mut from = from;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let mut to = to.min(text.len());
    while !text.is_char_boundary(to) {
        to -= 1;
    }
    (&text[from..to], from > 0, to < text.len())
}

/// Messages whose text holds `q.text` in any case, newest first. The whole
/// text of each message is searched, however long. Reads at most
/// `q.limit + 1` matches and about `q.budget` bytes, then stops: the page
/// says where the next one starts. A page is the one the caller would get if
/// the chats outside its scope did not exist. Reads only.
pub fn search(conn: &mut Connection, q: &SearchQuery) -> Result<SearchPage, ApiError> {
    let (needle, _) = fold(&q.text);
    let (sql, allowed) = match &q.chat {
        Some(chat) if q.scope.allows(chat) => (SEARCH_IN_CHAT_SQL, None),
        // The API refuses such a chat with 403 before it comes here.
        Some(_) => (SEARCH_IN_CHATS_SQL, Some("[]".to_owned())),
        None => match allowed_chats(conn, &q.scope)? {
            None => (SEARCH_SQL, None),
            allowed => (SEARCH_IN_CHATS_SQL, allowed),
        },
    };
    let mut results: Vec<SearchHit> = Vec::new();
    let mut has_more = false;
    let mut next_before = None;
    {
        let mut stmt = conn.prepare_cached(sql)?;
        let before = q.before.unwrap_or(i64::MAX);
        // The statement for the allowed chats alone has the parameter ?6.
        let mut rows = match &allowed {
            Some(chats) => stmt.query(params![before, q.chat, q.from, q.to, q.kind, chats])?,
            None => stmt.query(params![before, q.chat, q.from, q.to, q.kind])?,
        };
        let mut spent = 0usize;
        let mut last_seen = None;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            if spent >= q.budget {
                has_more = true;
                next_before = last_seen;
                break;
            }
            debug_assert!(last_seen.is_none_or(|last| id < last), "newest first");
            last_seen = Some(id);
            spent += SEARCH_ROW_COST;
            let bytes = match row.get_ref(6)? {
                ValueRef::Text(b) | ValueRef::Blob(b) => b,
                _ => continue,
            };
            spent += bytes.len();
            let text = String::from_utf8_lossy(bytes);
            let Some((start, end)) = find_folded(&text, &needle) else {
                continue;
            };
            if results.len() == q.limit {
                has_more = true;
                next_before = results.last().map(|h| h.id);
                break;
            }
            let (snip, cut_before, cut_after) = snippet(&text, start, end);
            results.push(SearchHit {
                id,
                chat: row.get(1)?,
                from: row.get(2)?,
                to: row.get(3)?,
                kind: row.get(4)?,
                reply_to: row.get(5)?,
                ts: String::new(),
                size: 0,
                snippet: snip.to_owned(),
                cut_before,
                cut_after,
            });
        }
    }
    let mut stmt = conn.prepare_cached("SELECT ts, size FROM messages WHERE id = ?1")?;
    for hit in &mut results {
        (hit.ts, hit.size) = stmt.query_row([hit.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    }
    Ok(SearchPage {
        results,
        has_more,
        next_before,
    })
}

/// Deletes the history, the files and the cursors of a chat in one
/// transaction. A chat that never had a message but has read positions (a participant waited there,
/// see `fetch_new`) is deleted as well: 0 messages, and the positions go.
/// `404` only when there is nothing of the chat at all.
pub fn delete_chat(conn: &mut Connection, chat: &str) -> Result<usize, ApiError> {
    let tx = conn.transaction()?;
    let n = tx.execute("DELETE FROM messages WHERE chat = ?1", params![chat])?;
    attachments::delete_of_chat(&tx, chat)?;
    let positions = tx.execute("DELETE FROM cursors WHERE chat = ?1", params![chat])?
        + tx.execute(
            "DELETE FROM temp.pending_cursors WHERE chat = ?1",
            params![chat],
        )?;
    if n == 0 && positions == 0 {
        return Err(ApiError::not_found(format!("chat '{chat}' does not exist")));
    }
    // What the inbox counted there belongs to the deleted messages.
    tx.execute(
        "DELETE FROM temp.inbox_counts WHERE chat = ?1",
        params![chat],
    )?;
    tx.execute("DELETE FROM chats WHERE chat = ?1", params![chat])?;
    tx.commit()?;
    // The freed pages stay inside the database file and are used for new
    // writes. The WAL can be given back to the disk at once; a failure here is
    // not an error. Another process that reads the database (a backup, the
    // `sqlite3` tool) keeps the checkpoint from finishing: then it is not
    // waited for, since every other request waits behind this one. A later
    // checkpoint shortens the log.
    let _ = conn.busy_timeout(std::time::Duration::ZERO);
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    let _ = conn.busy_timeout(BUSY_TIMEOUT);
    Ok(n)
}

// ---------------------------------------------------------------------------
// Backup, database check and chat export (F1)

/// The name of the private directory a backup copy is made in, next to the
/// database file (or next to the `OUTPUT` of `wireroost backup`), before its
/// 16 random lowercase hexadecimal characters.
pub const BACKUP_DIR_PREFIX: &str = concat!(".", command_name!(), "-backup-");

/// The file in a backup directory that marks it as made by this program.
/// The process that made the directory holds an exclusive `flock` on it for
/// as long as it uses the directory, so that another process can tell a
/// directory in use from one a crash left behind.
const BACKUP_MARKER: &str = "owner.lock";

/// What the marker holds.
const BACKUP_MARKER_TEXT: &str = concat!(command_name!(), " backup directory\n");

/// The copy's file name inside its directory.
const BACKUP_FILE: &str = "backup.db";

/// Every name a backup directory may hold besides its marker: the copy and
/// the side files SQLite may make next to it.
const BACKUP_FILES: [&str; 4] = [
    BACKUP_FILE,
    "backup.db-journal",
    "backup.db-wal",
    "backup.db-shm",
];

/// Whether a name is exactly the prefix and 16 lowercase hexadecimal
/// characters, as `PrivateDir::create` makes it.
fn is_backup_dir_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(BACKUP_DIR_PREFIX))
        .is_some_and(|rest| {
            rest.len() == 16
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

/// Takes the exclusive `flock` of a file. With `wait` false, `Ok(false)`
/// when another open file holds it.
pub fn flock_exclusive(file: &std::fs::File, wait: bool) -> std::io::Result<bool> {
    use std::os::unix::io::AsRawFd;
    let operation = if wait {
        libc::LOCK_EX
    } else {
        libc::LOCK_EX | libc::LOCK_NB
    };
    // SAFETY: the descriptor belongs to `file`, which outlives the call.
    if unsafe { libc::flock(file.as_raw_fd(), operation) } == 0 {
        return Ok(true);
    }
    let e = std::io::Error::last_os_error();
    if !wait && e.raw_os_error() == Some(libc::EWOULDBLOCK) {
        return Ok(false);
    }
    Err(e)
}

/// Removes what a backup leaves in its directory, then the empty directory.
/// Looks first: when the directory holds anything else (another name, a
/// link, a subdirectory), nothing is removed and the answer is `Ok(false)`.
/// Never removes anything recursively.
fn remove_backup_dir(dir: &Path) -> std::io::Result<bool> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let known = name == BACKUP_MARKER || BACKUP_FILES.iter().any(|f| name == *f);
        // `file_type` of a directory entry does not follow a link.
        if !known || !entry.file_type()?.is_file() {
            return Ok(false);
        }
    }
    for name in BACKUP_FILES.iter().chain([&BACKUP_MARKER]) {
        match std::fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    // Fails, and leaves it, if something appeared in the meantime.
    std::fs::remove_dir(dir)?;
    Ok(true)
}

/// A directory this process made for a backup copy, with mode 0700, its
/// marker and the lock on the marker. Dropping it removes the copy, the
/// marker and the directory, and nothing else.
struct PrivateDir {
    path: PathBuf,
    /// The open marker: its lock lasts as long as this value.
    _marker: std::fs::File,
}

impl PrivateDir {
    /// Makes a new directory with mode 0700 in `parent`, whatever the umask
    /// is, puts the marker in it and locks the marker. The marker gets its
    /// text only once it is locked, so a process that cleans up never takes
    /// a directory that is being made for an abandoned one.
    fn create(parent: &Path) -> std::io::Result<PrivateDir> {
        use std::io::Write;
        let path = parent.join(format!("{BACKUP_DIR_PREFIX}{}", random_hex(8)?));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        let marked = (|| {
            let mut marker = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(path.join(BACKUP_MARKER))?;
            flock_exclusive(&marker, true)?;
            marker.write_all(BACKUP_MARKER_TEXT.as_bytes())?;
            Ok(marker)
        })();
        match marked {
            Ok(marker) => Ok(PrivateDir {
                path,
                _marker: marker,
            }),
            Err(e) => {
                let _ = std::fs::remove_file(path.join(BACKUP_MARKER));
                let _ = std::fs::remove_dir(&path);
                Err(e)
            }
        }
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        match remove_backup_dir(&self.path) {
            Ok(true) => {}
            Ok(false) => tracing::warn!(
                dir = %self.path.display(),
                "left a backup directory in place: it holds files a backup does not make"
            ),
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(error = %e, dir = %self.path.display(), "could not remove a backup directory");
                }
            }
        }
    }
}

/// What start-up found in a directory with the name of a backup directory.
#[derive(Debug, PartialEq, Eq)]
enum Leftover {
    /// A backup directory of this program that a crash left: removed.
    Removed,
    /// A backup directory that another running process still uses.
    InUse,
    /// Not provably one of ours, or not only what a backup leaves: kept.
    Kept(&'static str),
}

/// Removes a backup directory that a crash left behind, and only that: the
/// entry must be a real directory (not a link) of this user with mode 0700,
/// hold the marker as a regular file with the marker text, the marker must
/// not be locked by a running process, and the directory must hold nothing
/// but the marker and the copy with its side files.
fn remove_leftover(dir: &Path) -> std::io::Result<Leftover> {
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Ok(Leftover::Kept("it is not a directory"));
    }
    // SAFETY: `geteuid` has no preconditions.
    if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o777 != 0o700 {
        return Ok(Leftover::Kept(
            "its owner or mode is not that of a backup directory",
        ));
    }
    // Not through a link, and without waiting on a named pipe.
    let marker = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(BACKUP_MARKER))
    {
        Ok(marker) => marker,
        Err(_) => return Ok(Leftover::Kept("it has no backup marker")),
    };
    if !marker.metadata()?.is_file() {
        return Ok(Leftover::Kept("it has no backup marker"));
    }
    if !flock_exclusive(&marker, false)? {
        return Ok(Leftover::InUse);
    }
    let mut text = Vec::new();
    (&marker)
        .take(BACKUP_MARKER_TEXT.len() as u64 + 1)
        .read_to_end(&mut text)?;
    if text != BACKUP_MARKER_TEXT.as_bytes() {
        return Ok(Leftover::Kept("it has no backup marker"));
    }
    if remove_backup_dir(dir)? {
        Ok(Leftover::Removed)
    } else {
        Ok(Leftover::Kept("it holds files a backup does not make"))
    }
}

/// Removes the backup directories that an earlier run left next to the
/// database (a crash in the middle of a backup); see `remove_leftover`.
/// Anything else with a matching name is kept, with a warning. How many
/// were removed.
pub fn remove_backup_leftovers(db: &Path) -> usize {
    remove_leftovers_in(directory_of(&real_location(db)))
}

/// The same in any directory: `wireroost backup` makes its copy next to
/// `OUTPUT`, and that is where a killed one leaves it.
fn remove_leftovers_in(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        if !is_backup_dir_name(&entry.file_name()) {
            continue;
        }
        let path = entry.path();
        match remove_leftover(&path) {
            Ok(Leftover::Removed) => removed += 1,
            Ok(Leftover::InUse) => tracing::info!(
                dir = %path.display(),
                "a backup directory is in use by another running process: left alone"
            ),
            Ok(Leftover::Kept(why)) => tracing::warn!(
                dir = %path.display(),
                "left a directory with the name of a backup directory alone: {why}"
            ),
            Err(e) => tracing::warn!(
                error = %e,
                dir = %path.display(),
                "could not check a directory with the name of a backup directory: left alone"
            ),
        }
    }
    removed
}

/// What a signal that ends `wireroost backup` in the middle removes first.
///
/// The copy is as large as the database and lies in a hidden directory, so
/// a backup stopped with Ctrl-C must not leave it: nobody would look for it.
/// A destructor does not run when a signal ends the process, so SIGINT,
/// SIGTERM and SIGHUP get a handler that removes the copy, its side files,
/// the marker and the directory, and then lets the signal end the process
/// the way it would have. The handler runs in the middle of whatever the
/// command was doing, so it only makes system calls that are allowed there
/// (`unlink`, `rmdir`) on names prepared beforehand, and allocates nothing.
/// What it cannot catch (SIGKILL, a power cut) is removed by the next backup
/// into the same directory (see `remove_leftovers_in`).
mod interrupt {
    use super::{BACKUP_FILES, BACKUP_MARKER};
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

    const SIGNALS: [libc::c_int; 3] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];

    /// The names to remove, as the system calls take them.
    pub struct Leftovers {
        files: Vec<CString>,
        dir: CString,
        output: CString,
        /// True while `output` is a file this command is still writing.
        output_unfinished: AtomicBool,
    }

    /// What the handler removes when a signal comes. Null: nothing.
    static CURRENT: AtomicPtr<Leftovers> = AtomicPtr::new(std::ptr::null_mut());

    impl Leftovers {
        /// For a backup directory `dir` and the final file `output`. `None`
        /// for a name with a zero byte in it, which no file has.
        pub fn of(dir: &Path, output: &Path) -> Option<Leftovers> {
            let name = |path: &Path| CString::new(path.as_os_str().as_bytes()).ok();
            Some(Leftovers {
                files: BACKUP_FILES
                    .iter()
                    .chain([&BACKUP_MARKER])
                    .map(|file| name(&dir.join(file)))
                    .collect::<Option<_>>()?,
                dir: name(dir)?,
                output: name(output)?,
                output_unfinished: AtomicBool::new(false),
            })
        }

        /// Says whether the final file is one this command is still writing.
        pub fn output_unfinished(&self, unfinished: bool) {
            self.output_unfinished.store(unfinished, Ordering::SeqCst);
        }

        /// Removes them. Only `unlink` and `rmdir`: this runs in the handler.
        pub fn remove(&self) {
            // SAFETY: every pointer is to a string that ends with a zero
            // byte and lives as long as `self`.
            unsafe {
                if self.output_unfinished.load(Ordering::SeqCst) {
                    libc::unlink(self.output.as_ptr());
                }
                for file in &self.files {
                    libc::unlink(file.as_ptr());
                }
                libc::rmdir(self.dir.as_ptr());
            }
        }
    }

    extern "C" fn interrupted(signal: libc::c_int) {
        let current = CURRENT.load(Ordering::SeqCst);
        // SAFETY: a pointer stored in `CURRENT` is to a value that is never
        // freed (see `Armed::new`).
        if let Some(leftovers) = unsafe { current.as_ref() } {
            leftovers.remove();
        }
        // The signal ends the process after all, so that whoever started
        // the command sees it stopped by the signal: with the default
        // action back in place, the signal raised here is delivered as
        // soon as the handler returns.
        // SAFETY: both calls are allowed in a signal handler.
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
    }

    /// Makes the three signals run the handler. A signal that the caller of
    /// the command had ignored (`nohup`) stays ignored.
    pub fn install() {
        for signal in SIGNALS {
            // SAFETY: `sigaction` gets valid pointers to zeroed structs, and
            // the handler only does what is allowed in one.
            unsafe {
                let mut old: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(signal, std::ptr::null(), &mut old) != 0
                    || old.sa_sigaction == libc::SIG_IGN
                {
                    continue;
                }
                let mut new: libc::sigaction = std::mem::zeroed();
                new.sa_sigaction = interrupted as extern "C" fn(libc::c_int) as usize;
                libc::sigemptyset(&mut new.sa_mask);
                libc::sigaction(signal, &new, std::ptr::null_mut());
            }
        }
    }

    /// Runs `f` with the three signals held back, so that what `f` makes
    /// and the note of it for the handler are one step: a signal comes
    /// before both or after both.
    pub fn hold<T>(f: impl FnOnce() -> T) -> T {
        // SAFETY: the sets are valid for the calls, which change the mask
        // of this thread only and put it back.
        unsafe {
            let mut held: libc::sigset_t = std::mem::zeroed();
            let mut before: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut held);
            for signal in SIGNALS {
                libc::sigaddset(&mut held, signal);
            }
            let masked = libc::pthread_sigmask(libc::SIG_BLOCK, &held, &mut before) == 0;
            let made = f();
            if masked {
                libc::pthread_sigmask(libc::SIG_SETMASK, &before, std::ptr::null_mut());
            }
            made
        }
    }

    /// While this lives, a signal removes the leftovers it was made for.
    pub struct Armed(*mut Leftovers);

    impl Armed {
        pub fn new(leftovers: Option<Leftovers>) -> Armed {
            // Never freed: the handler may be reading it at any moment. A
            // command makes one backup, so this is one small value.
            let leftovers = leftovers.map_or(std::ptr::null_mut(), |l| Box::into_raw(Box::new(l)));
            CURRENT.store(leftovers, Ordering::SeqCst);
            Armed(leftovers)
        }

        /// See `Leftovers::output_unfinished`.
        pub fn output_unfinished(&self, unfinished: bool) {
            // SAFETY: as in `interrupted`.
            if let Some(leftovers) = unsafe { self.0.as_ref() } {
                leftovers.output_unfinished(unfinished);
            }
        }
    }

    #[cfg(test)]
    impl Armed {
        /// What the handler does with the leftovers this was made for.
        pub fn removed_as_by_a_signal(&self) {
            // SAFETY: as in `interrupted`.
            if let Some(leftovers) = unsafe { self.0.as_ref() } {
                leftovers.remove();
            }
        }
    }

    impl Drop for Armed {
        fn drop(&mut self) {
            // Only its own: another backup of this process may have armed
            // since (the tests run several at once).
            let _ = CURRENT.compare_exchange(
                self.0,
                std::ptr::null_mut(),
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
        }
    }
}

/// A consistent copy of the database, made by `backup`. Dropping it
/// removes the copy and its directory, whether it was sent or not.
pub struct BackupCopy {
    _dir: PrivateDir,
    /// The copy: one SQLite file in rollback-journal mode, mode 0600.
    pub file: PathBuf,
    pub size: u64,
    /// The schema version and the installation ID of the copy itself.
    pub schema_version: i32,
    pub installation_id: Option<String>,
}

/// The directory of the file a database path leads to.
fn directory_of(file: &Path) -> &Path {
    match file.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

/// The answer for a backup that has no room on the disk.
fn no_room_for_backup() -> ApiError {
    ApiError::new(
        StatusCode::INSUFFICIENT_STORAGE,
        "not enough free space on the server disk for a backup: free some space and try again",
    )
}

/// The usual answer for a backup that failed for another reason.
fn backup_storage_error() -> ApiError {
    ApiError::unavailable("temporary storage error, try again later")
}

/// A failed file operation of a backup: no room, or the usual storage error.
fn backup_io_failed(e: std::io::Error) -> ApiError {
    if e.raw_os_error() == Some(libc::ENOSPC) {
        return no_room_for_backup();
    }
    tracing::error!(error = %e, "could not prepare a backup copy");
    backup_storage_error()
}

/// The text of an absolute path for SQLite. This build of SQLite takes
/// names that start with `file:` as URIs and `:memory:` as a database in
/// memory; an absolute path is neither.
fn sqlite_path(path: &Path) -> Option<&str> {
    path.to_str().filter(|text| text.starts_with('/'))
}

/// Checks a copy that `VACUUM INTO` wrote: not empty, a database this build
/// opens, with the schema version and the installation ID of its source,
/// and all that `check_db` checks (`inspect`), so that `check-db
/// --standalone` accepts every backup. The integrity check is needed here:
/// `VACUUM INTO` copies a damaged index of the source as it is and succeeds.
/// Reads the copy without writing anything.
fn checked_copy(file: &Path, source: &Identity) -> Result<Identity, String> {
    let size = std::fs::metadata(file)
        .map_err(|e| format!("could not read the copy: {e}"))?
        .len();
    if size == 0 {
        return Err("the copy is empty".into());
    }
    let conn = Connection::open_with_flags(
        immutable_uri(file),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("could not open the copy: {e}"))?;
    match classify_initialized(&conn) {
        Ok(None) => {}
        Ok(Some(refusal)) => return Err(refusal.message(file)),
        Err(e) => return Err(format!("could not read the copy: {e}")),
    }
    let copied = read_identity(&conn).map_err(|e| format!("could not read the copy: {e}"))?;
    if copied != *source {
        return Err(format!(
            "the copy has schema version {} and installation {}, the database {} and {}",
            copied.schema_version,
            copied.installation_id.as_deref().unwrap_or("none"),
            source.schema_version,
            source.installation_id.as_deref().unwrap_or("none"),
        ));
    }
    inspect(&conn)?;
    Ok(copied)
}

/// Writes a consistent copy of the database with `VACUUM INTO`, as one job
/// of the database thread, into a private directory next to the database
/// file. Every other request waits for it, so the server makes its copies
/// with `backup_aside` and comes here only when that cannot read the database. `margin` is the free space that has to stay on the disk besides
/// the copy.
///
/// First writes the statuses kept in memory, if the disk allows: the copy
/// then has them. Writes nothing else to the database. On any failure the
/// directory and a partial copy are removed.
pub fn backup(conn: &mut Connection, db: &Path, margin: u64) -> Result<BackupCopy, ApiError> {
    backup_with(conn, db, margin, &|conn, target| {
        conn.execute("VACUUM INTO ?1", [target]).map(|_| ())
    })
}

/// How the copy is written: `VACUUM INTO`, or a failure in tests.
type Vacuum<'a> = &'a dyn Fn(&Connection, &str) -> rusqlite::Result<()>;

fn backup_with(
    conn: &mut Connection,
    db: &Path,
    margin: u64,
    vacuum: Vacuum<'_>,
) -> Result<BackupCopy, ApiError> {
    flush_statuses(conn);
    copy_with(conn, db, margin, vacuum)
}

/// Why `backup_aside` made no copy.
pub enum Aside {
    /// The database cannot be read through a second connection right now:
    /// the server holds it exclusively (it started on a full disk), or the
    /// file could not be opened. `backup` on the database thread still can.
    NoConnection,
    /// The copy failed; the answer for the caller.
    Failed(ApiError),
}

/// The same copy as `backup` makes, through a connection of its own and on
/// the calling thread, so that the database thread serves the other requests
/// while the copy is written and checked. In WAL mode a reader holds up
/// nobody, and it copies the database as it was when the copy began.
///
/// The statuses kept in memory are the caller's to write first
/// (`flush_statuses` on the database thread).
pub fn backup_aside(db: &Path, margin: u64) -> Result<BackupCopy, Aside> {
    let opened = Connection::open_with_flags(
        database_file(db),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .and_then(|conn| {
        // A database that is held exclusively says so at the first read;
        // not waited for, since the other way is there.
        conn.busy_timeout(std::time::Duration::from_millis(200))?;
        conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |_| Ok(()))?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        Ok(conn)
    });
    let conn = match opened {
        Ok(conn) => conn,
        Err(e) => {
            tracing::debug!(error = %e, "no second connection for a backup");
            return Err(Aside::NoConnection);
        }
    };
    copy_with(&conn, db, margin, &|conn, target| {
        conn.execute("VACUUM INTO ?1", [target]).map(|_| ())
    })
    .map_err(Aside::Failed)
}

/// Writes and checks the copy through `conn`, which only reads the database.
fn copy_with(
    conn: &Connection,
    db: &Path,
    margin: u64,
    vacuum: Vacuum<'_>,
) -> Result<BackupCopy, ApiError> {
    let source = read_identity(conn)?;
    let size: i64 = conn.query_row(
        "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
        [],
        |r| r.get(0),
    )?;
    let needed = (size.max(0) as u64).saturating_add(margin);
    // Absolute, so that SQLite takes the copy's name as a plain path.
    let dir_of =
        std::fs::canonicalize(directory_of(&real_location(db))).map_err(backup_io_failed)?;
    // `VACUUM INTO` writes about the size of the database. On a full disk
    // SQLite may report a plain I/O error, so the room is checked first.
    let short_of_room = || free_bytes(&dir_of).is_some_and(|free| free < needed);
    if short_of_room() {
        return Err(no_room_for_backup());
    }
    let dir = PrivateDir::create(&dir_of).map_err(backup_io_failed)?;
    let file = dir.path.join(BACKUP_FILE);
    // `VACUUM INTO` accepts an empty file and keeps its mode.
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .map_err(backup_io_failed)?;
    let target = sqlite_path(&file).ok_or_else(backup_storage_error)?;
    vacuum(conn, target).map_err(|e| {
        if is_disk_full(&e) || (side_file_failed(&e) && short_of_room()) {
            tracing::warn!(error = %e, "no space left on the disk for a backup");
            no_room_for_backup()
        } else {
            ApiError::from(e)
        }
    })?;
    let copied = checked_copy(&file, &source).map_err(|why| {
        tracing::error!(error = why, "a backup copy failed its check");
        backup_storage_error()
    })?;
    let size = std::fs::metadata(&file).map_err(backup_io_failed)?.len();
    Ok(BackupCopy {
        _dir: dir,
        file,
        size,
        schema_version: copied.schema_version,
        installation_id: copied.installation_id,
    })
}

/// The text for a database that another program holds exclusively.
fn locked(path: &Path) -> String {
    format!(
        "the database {} is locked: the running server holds it exclusively (it started on a full \
         disk); make the backup with GET /backup and the owner token, or stop the server first",
        path.display()
    )
}

fn is_locked(e: &rusqlite::Error) -> bool {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    matches!(e.sqlite_error_code(), Some(DatabaseBusy | DatabaseLocked))
}

/// Opens an existing database for reading only and checks that this server
/// may open it and that it has the schema (`classify_initialized`), for `backup` and `check-db` on the command
/// line. Nothing is ever written to the file; it is read as
/// `classify_untouched` reads it:
///
/// - with `immutable=1`, which makes no side file, only when the database
///   file stands alone: no `-wal`, `-shm` or `-journal` next to it. An
///   immutable read takes no lock and ignores the log, so it is only right
///   for a file that nothing else uses; a running server always has its
///   `-wal`, even an empty one just after a checkpoint;
/// - otherwise through a plain read-only connection, which takes the usual
///   shared locks (a server that holds the database exclusively makes it
///   fail with `SQLITE_BUSY`), reads a write-ahead log (and may make or
///   update its `-shm` index), never checkpoints on close, and refuses to
///   recover a hot rollback journal, which is then refused with the same
///   text as `serve` gives.
pub fn open_for_reading(path: &Path) -> Result<Connection, String> {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("the database {} does not exist", path.display()));
        }
        Err(e) => return Err(format!("could not read {}: {e}", path.display())),
        Ok(m) if !m.is_file() => return Err(format!("{} is not a file", path.display())),
        Ok(m) if m.len() == 0 => {
            return Err(format!("the database {} is empty", path.display()));
        }
        Ok(_) => {}
    }
    let read_failed = |e: rusqlite::Error| {
        if is_locked(&e) {
            locked(path)
        } else {
            format!("could not read the database {}: {e}", path.display())
        }
    };
    let file = database_file(path);
    let side = |suffix: &str| {
        let mut side = file.as_os_str().to_owned();
        side.push(suffix);
        PathBuf::from(side)
    };
    let exists = |suffix: &str| std::fs::symlink_metadata(side(suffix)).is_ok();
    let plain = || {
        let conn = Connection::open_with_flags(
            &file,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        conn.busy_timeout(std::time::Duration::from_secs(2))?;
        Ok(conn)
    };
    let conn = if exists("-wal") || exists("-shm") || exists("-journal") {
        plain().map_err(read_failed)?
    } else {
        Connection::open_with_flags(
            immutable_uri(&file),
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(read_failed)?
    };
    match classify_initialized(&conn) {
        Ok(None) => Ok(conn),
        Ok(Some(refusal)) => Err(refusal.message(path)),
        Err(e) if is_hot_journal(&e) => Err(Refusal::HotJournal(side("-journal")).message(path)),
        Err(e) => Err(read_failed(e)),
    }
}

/// What `backup_file` wrote.
#[derive(Debug, PartialEq, Eq)]
pub struct BackupSummary {
    pub bytes: u64,
    pub schema_version: i32,
    pub installation_id: Option<String>,
}

/// The side files SQLite may keep next to a database.
const SIDE_SUFFIXES: [&str; 3] = ["-wal", "-shm", "-journal"];

/// The path with a suffix added to its last name.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut side = path.as_os_str().to_owned();
    side.push(suffix);
    PathBuf::from(side)
}

/// Where `wireroost backup` puts its copy: `output` as a plain file system
/// path, made absolute. The directory is resolved (links included) and must
/// exist; the last name is kept exactly as written, whatever characters it
/// has. `base` is the directory a relative `output` starts from.
fn backup_destination(output: &Path, base: &Path) -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStrExt;
    let written = output.as_os_str().as_bytes();
    let name = match output.file_name() {
        Some(name) if !written.ends_with(b"/") && !written.ends_with(b"/.") => name,
        _ => {
            return Err(format!(
                "{} is not a file name: OUTPUT names the new file of the backup",
                output.display()
            ));
        }
    };
    let parent = base.join(directory_of(output));
    let dir = std::fs::canonicalize(&parent)
        .map_err(|e| format!("the directory of {} cannot be used: {e}", output.display()))?;
    if !dir.is_dir() {
        return Err(format!(
            "the directory of {} is not a directory",
            output.display()
        ));
    }
    Ok(dir.join(name))
}

/// Puts the finished copy at `target` without replacing anything there: a
/// hard link, which fails when the name exists in any form, a dangling link
/// included. On a file system without hard links, a new file made with
/// `create_new` gets the bytes, and is removed again if that fails, or if a
/// signal ends the command before it has them all (`armed`).
fn publish(
    copy: &Path,
    target: &Path,
    output: &Path,
    armed: &interrupt::Armed,
) -> Result<(), String> {
    let taken = || {
        format!(
            "{} already exists: a backup never overwrites a file, choose another name",
            output.display()
        )
    };
    match std::fs::hard_link(copy, target) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(taken()),
        Err(_) => {}
    }
    // The file and the note that it is this command's to remove, in one step.
    let created = interrupt::hold(|| {
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(target);
        armed.output_unfinished(created.is_ok());
        created
    });
    let mut file = match created {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(taken()),
        Err(e) => return Err(format!("could not create {}: {e}", output.display())),
    };
    let copied = std::fs::File::open(copy)
        .and_then(|mut from| std::io::copy(&mut from, &mut file))
        .and_then(|_| file.sync_all());
    if let Err(e) = copied {
        drop(file);
        // The file this call made, and only it.
        let _ = std::fs::remove_file(target);
        armed.output_unfinished(false);
        return Err(format!(
            "could not write the backup {}: {e}",
            output.display()
        ));
    }
    armed.output_unfinished(false);
    Ok(())
}

/// `wireroost backup`: a consistent copy of the database at `db` written to
/// a new file `output` with mode 0600, never over anything and never next to
/// side files SQLite would take for the copy's. Never writes to the
/// database. The copy is made and checked in a private directory next to
/// `output`, then put in place; a failure leaves nothing behind, and neither
/// does a signal that stops the command, once `remove_backup_on_signal` was
/// called (see `interrupt`). A directory that a killed backup left next to
/// `output` is removed first.
pub fn backup_file(db: &Path, output: &Path) -> Result<BackupSummary, String> {
    let base = std::env::current_dir()
        .map_err(|e| format!("could not read the current directory: {e}"))?;
    backup_file_from(db, output, &base)
}

/// Makes SIGINT, SIGTERM and SIGHUP remove the unfinished copy of
/// `backup_file` before they end the process. For the command line, before
/// it calls `backup_file`; the server handles its signals itself.
pub fn remove_backup_on_signal() {
    interrupt::install();
}

fn backup_file_from(db: &Path, output: &Path, base: &Path) -> Result<BackupSummary, String> {
    let target = backup_destination(output, base)?;
    if std::fs::symlink_metadata(&target).is_ok() {
        return Err(format!(
            "{} already exists: a backup never overwrites a file, choose another name",
            output.display()
        ));
    }
    for suffix in SIDE_SUFFIXES {
        let side = with_suffix(&target, suffix);
        if std::fs::symlink_metadata(&side).is_ok() {
            return Err(format!(
                "{} already exists next to {}: SQLite would take it for a file of the backup \
                 and could change or delete it, so the backup is not written there; choose \
                 another name or another directory",
                side.display(),
                output.display()
            ));
        }
    }
    if let Ok(real_db) = std::fs::canonicalize(db)
        && ["", "-wal", "-shm", "-journal"]
            .iter()
            .any(|suffix| target == with_suffix(&real_db, suffix))
    {
        return Err(format!(
            "{} is the database {} or one of its side files",
            output.display(),
            db.display()
        ));
    }
    let conn = open_for_reading(db)?;
    let source = read_identity(&conn)
        .map_err(|e| format!("could not read the database {}: {e}", db.display()))?;
    let parent = target.parent().unwrap_or(base);
    // What a backup that was killed left here: as large as a database, and
    // nothing else would ever remove it. One that still runs is left alone.
    remove_leftovers_in(parent);
    // The directory and the note of it for a signal, in one step.
    let made = interrupt::hold(|| {
        let dir = PrivateDir::create(parent)?;
        let armed = interrupt::Armed::new(interrupt::Leftovers::of(&dir.path, &target));
        Ok((armed, dir))
    });
    // In this order: the directory goes first when both are dropped, and a
    // signal that comes while it goes still removes the rest.
    let (armed, dir) = made.map_err(|e: std::io::Error| {
        format!(
            "could not make a private directory for the copy next to {}: {e}",
            output.display()
        )
    })?;
    let copy = dir.path.join(BACKUP_FILE);
    let made = (|| {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&copy)
            .map_err(|e| {
                format!(
                    "could not create the copy next to {}: {e}",
                    output.display()
                )
            })?;
        let name = sqlite_path(&copy)
            .ok_or_else(|| format!("the directory of {} is not a UTF-8 path", output.display()))?;
        conn.execute("VACUUM INTO ?1", [name]).map_err(|e| {
            if is_locked(&e) {
                locked(db)
            } else if is_disk_full(&e) {
                format!(
                    "no space left on the disk for the backup {}",
                    output.display()
                )
            } else {
                format!("could not write the backup {}: {e}", output.display())
            }
        })?;
        let copied = checked_copy(&copy, &source)
            .map_err(|why| format!("the backup {} failed its check: {why}", output.display()))?;
        // `VACUUM INTO` does not sync the copy; a backup should be on the disk.
        std::fs::File::open(&copy)
            .and_then(|f| f.sync_all())
            .map_err(|e| format!("could not write the backup {}: {e}", output.display()))?;
        Ok::<_, String>(copied)
    })();
    drop(conn);
    let copied = made?;
    publish(&copy, &target, output, &armed)?;
    let bytes = std::fs::symlink_metadata(&target)
        .map_err(|e| format!("could not read the backup {}: {e}", output.display()))?
        .len();
    drop(dir);
    drop(armed);
    // The new name, on the disk as well.
    if let Some(parent) = target.parent() {
        let _ = std::fs::File::open(parent).and_then(|d| d.sync_all());
    }
    Ok(BackupSummary {
        bytes,
        schema_version: copied.schema_version,
        installation_id: copied.installation_id,
    })
}

/// Opens a file as a standalone backup: a regular, non-empty database file
/// with no `-wal`, `-shm` or `-journal` next to it, neither next to the path
/// as given nor next to the file a link leads to, so that what is read is
/// the file alone. Only then read with `immutable=1`, which makes no side
/// file and changes nothing.
fn open_standalone(path: &Path) -> Result<Connection, String> {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("the file {} does not exist", path.display()));
        }
        Err(e) => return Err(format!("could not read {}: {e}", path.display())),
        Ok(m) if !m.is_file() => return Err(format!("{} is not a file", path.display())),
        Ok(m) if m.len() == 0 => return Err(format!("the file {} is empty", path.display())),
        Ok(_) => {}
    }
    let real = std::fs::canonicalize(path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    for base in [path, real.as_path()] {
        for suffix in SIDE_SUFFIXES {
            let side = with_suffix(base, suffix);
            if std::fs::symlink_metadata(&side).is_ok() {
                return Err(format!(
                    "not a standalone backup: {} exists next to it. A backup is a single file; \
                     SQLite would read that {suffix} file together with it, or replay or remove \
                     it, so what is checked here is not what a restore of this file installs. \
                     Check the backup where it has no side files, for example after copying it \
                     alone into an empty directory",
                    side.display()
                ));
            }
        }
    }
    let conn = Connection::open_with_flags(
        immutable_uri(&real),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("could not read the database {}: {e}", path.display()))?;
    match classify_initialized(&conn) {
        Ok(None) => Ok(conn),
        Ok(Some(refusal)) => Err(refusal.message(path)),
        Err(e) => Err(format!(
            "could not read the database {}: {e}",
            path.display()
        )),
    }
}

/// What a database holds, for the line of `check-db`.
struct Contents {
    identity: Identity,
    messages: i64,
    chats: i64,
    /// Files that are kept, without the ones that have expired.
    attachments: i64,
}

/// Reads a whole database that `classify_initialized` accepted: it must pass
/// `PRAGMA integrity_check`. Shared by `check_db` and `checked_copy`.
fn inspect(conn: &Connection) -> Result<Contents, String> {
    let failed = |e: rusqlite::Error| format!("could not check the database: {e}");
    let problems: Vec<String> = {
        let mut stmt = conn.prepare("PRAGMA integrity_check").map_err(failed)?;
        stmt.query_map([], |r| r.get(0))
            .map_err(failed)?
            .collect::<rusqlite::Result<_>>()
            .map_err(failed)?
    };
    if problems != ["ok"] {
        let shown: Vec<&str> = problems.iter().take(5).map(String::as_str).collect();
        return Err(format!(
            "PRAGMA integrity_check found problems: {}",
            shown.join("; ")
        ));
    }
    let identity = read_identity(conn).map_err(failed)?;
    let (messages, chats) = conn
        .query_row(
            "SELECT COUNT(*), COUNT(DISTINCT chat) FROM messages",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(failed)?;
    let attachments = if has_attachments_table(conn).map_err(failed)? {
        conn.query_row(
            "SELECT COUNT(*) FROM attachments WHERE stored = 1",
            [],
            |r| r.get(0),
        )
        .map_err(failed)?
    } else {
        0
    };
    Ok(Contents {
        identity,
        messages,
        chats,
        attachments,
    })
}

/// `wireroost check-db`: whether a file is a database this build opens and
/// passes `PRAGMA integrity_check`, read without writing anything. The line
/// to print on success.
///
/// Without `standalone` the database is read as SQLite reads it in place,
/// with its `-wal` (the check for a live database). With `standalone` the
/// file must stand alone (see `open_standalone`): the check for a backup
/// before a restore, which installs that file alone.
pub fn check_db(path: &Path, standalone: bool) -> Result<String, String> {
    let conn = if standalone {
        open_standalone(path)?
    } else {
        open_for_reading(path)?
    };
    let Contents {
        identity,
        messages,
        chats,
        attachments,
    } = inspect(&conn)?;
    let what = if standalone {
        format!("a standalone {PRODUCT} database file")
    } else {
        format!("a {PRODUCT} database")
    };
    let files = match attachments {
        0 => String::new(),
        n => format!(", {n} attachments"),
    };
    let mut line = format!(
        "OK: {} is {what} (schema version {}, installation {}, {messages} messages in {chats} chats{files})",
        path.display(),
        identity.schema_version,
        identity.installation_id.as_deref().unwrap_or("none"),
    );
    if identity.schema_version == 0 {
        line.push_str(&format!(
            ". It is from before schema versions: the server stamps it with schema version \
             {CURRENT_SCHEMA_VERSION} and an installation ID on its first start"
        ));
    } else if identity.schema_version < CURRENT_SCHEMA_VERSION {
        line.push_str(&format!(". {}", upgrade_note(identity.schema_version)));
    }
    Ok(line)
}

/// What a start of this version does to a database of an earlier one.
fn upgrade_note(version: i32) -> String {
    format!(
        "The server upgrades it from schema version {version} to {CURRENT_SCHEMA_VERSION} on its \
         first start, and an older {COMMAND} does not open it after that: make a backup first"
    )
}

/// What `wireroost check` says about the schema version of the database at
/// `path`: something only when a start with this version would upgrade it or
/// refuse it. Reads the version where SQLite keeps it, in the first page of
/// the database, and opens no database, so it makes no side file and disturbs
/// no server, also one of an earlier version that runs right now. `None` also
/// when the file cannot be read or is not there yet.
pub fn schema_remark(path: &Path) -> Option<String> {
    use std::io::Read;
    let file = database_file(path);
    // The write-ahead log has the newer first page, if it has one.
    let header = match first_page_in_log(&with_suffix(&file, "-wal")) {
        Ok(Some(header)) => header,
        _ => {
            let mut header = PAGE_START;
            std::fs::File::open(&file)
                .and_then(|mut f| f.read_exact(&mut header))
                .ok()?;
            header
        }
    };
    let word = |at: usize| i32::from_be_bytes([0, 1, 2, 3].map(|i| header[at + i]));
    // `user_version` is at byte 60 and `application_id` at byte 68. A
    // database without the mark is not looked into: `serve` says what it is.
    if !header.starts_with(b"SQLite format 3\0") || word(68) != WIREROOST_APPLICATION_ID {
        return None;
    }
    let version = word(60);
    if version > CURRENT_SCHEMA_VERSION {
        Some(Refusal::Newer(version).message(path))
    } else if version < CURRENT_SCHEMA_VERSION {
        Some(format!(
            "the database {}: {}",
            path.display(),
            upgrade_note(version)
        ))
    } else {
        None
    }
}

/// Room for the start of a page: of the first page of a database, that is the
/// header up to and with `application_id`.
const PAGE_START: [u8; 72] = [0; 72];

/// The start of the first page of a database as the last transaction in its
/// write-ahead log left it; `None` when no transaction there wrote that page.
///
/// The log (<https://www.sqlite.org/fileformat2.html#the_write_ahead_log>) is
/// a header of 32 bytes and then frames: 24 bytes that say which page it is,
/// and the page. The frames of the log as it is now have the two salts of its
/// header; the first one with others is left from before the log was begun
/// anew. A frame counts once a frame that ends a transaction follows it. The
/// checksums are not looked at: they matter after a power failure in the
/// middle of a write, and this is a word for the operator, not a recovery.
fn first_page_in_log(log: &Path) -> std::io::Result<Option<[u8; 72]>> {
    use std::io::Read;
    let word = |bytes: &[u8], at: usize| {
        u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    // An error on the way is the end of the log: a server may be writing it.
    let mut log = std::io::BufReader::new(std::fs::File::open(log)?);
    let mut header = [0u8; 32];
    log.read_exact(&mut header)?;
    let page_size = word(&header, 8);
    if word(&header, 0) & !1 != 0x377f_0682 || !(512..=65536).contains(&page_size) {
        return Ok(None);
    }
    let (mut written, mut committed) = (None, None);
    let mut frame = [0u8; 24];
    while log.read_exact(&mut frame).is_ok() && frame[8..16] == header[16..24] {
        let mut left = i64::from(page_size);
        if word(&frame, 0) == 1 {
            let mut page = PAGE_START;
            if log.read_exact(&mut page).is_err() {
                break;
            }
            left -= page.len() as i64;
            written = Some(page);
        }
        if log.seek_relative(left).is_err() {
            break;
        }
        // The size of the database, only in the last frame of a transaction.
        if word(&frame, 4) != 0 {
            committed = written;
        }
    }
    Ok(committed)
}

/// The two forms of a chat export.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExportFormat {
    Markdown,
    Jsonl,
}

/// About how much of an export one part holds: the server keeps one part of
/// one export in memory at a time, never the chat. A part ends with a whole
/// message, so it can be larger by one message.
pub const EXPORT_PART: usize = 256 * 1024;

/// An export under way: what was sent and what is still to come.
pub struct Export {
    chat: String,
    format: ExportFormat,
    /// The last message of the chat when the export began: the export is
    /// the chat as it was then, whatever is sent meanwhile.
    upto: i64,
    /// The last message already written.
    after: i64,
    /// Messages still to be written.
    left: i64,
}

impl Export {
    /// Nothing is left to write.
    pub fn is_done(&self) -> bool {
        self.left == 0
    }
}

/// Begins the export of a chat: every message, oldest first, with whole
/// bodies (not through `ROW_COLUMNS`, which cuts large ones). The first part
/// of the document, with the header of the Markdown form, and what
/// `export_next` needs to go on. Reads only: no cursor is read or moved.
///
/// The document is written a part at a time (`EXPORT_PART`), each part in a
/// job of its own, so that a chat of any size takes the memory of one part
/// and the database thread serves other requests in between. Messages are
/// never changed and IDs are never given out twice, so the parts together are
/// the chat as it was at the first one: the count in the header and the rows
/// agree. A chat that is deleted meanwhile ends the export with an error.
pub fn export_begin(
    conn: &mut Connection,
    chat: &str,
    format: ExportFormat,
    exported_at: &str,
) -> Result<(String, Export), ApiError> {
    use std::fmt::Write;
    let tx = conn.transaction()?;
    let (count, upto): (i64, Option<i64>) = tx.query_row(
        "SELECT COUNT(*), MAX(id) FROM messages WHERE chat = ?1",
        [chat],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let Some(upto) = upto else {
        return Err(ApiError::not_found(format!("chat '{chat}' does not exist")));
    };
    let mut export = Export {
        chat: chat.to_owned(),
        format,
        upto,
        after: 0,
        left: count,
    };
    let mut out = String::new();
    if format == ExportFormat::Markdown {
        let _ = write!(
            out,
            "# Chat {chat}\n\nExported: {exported_at} by {PRODUCT} {}\nMessages: {count}\n",
            env!("CARGO_PKG_VERSION")
        );
    }
    export_part(&tx, &mut export, &mut out)?;
    tx.commit()?;
    Ok((out, export))
}

/// The next part of an export that is not done.
pub fn export_next(conn: &mut Connection, export: &mut Export) -> Result<String, ApiError> {
    let mut out = String::new();
    export_part(conn, export, &mut out)?;
    Ok(out)
}

/// Writes messages of the export into `out` until it holds a part or the
/// export is done.
fn export_part(conn: &Connection, export: &mut Export, out: &mut String) -> Result<(), ApiError> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, chat, sender, session_id, recipient, kind, reply_to, ts, size, body
         FROM messages WHERE chat = ?1 AND id > ?2 AND id <= ?3 ORDER BY id",
    )?;
    let mut rows = stmt.query(params![export.chat, export.after, export.upto])?;
    while export.left > 0 && out.len() < EXPORT_PART {
        let Some(r) = rows.next()? else {
            // The header has promised more messages than are there now.
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                format!("chat '{}' was deleted during the export", export.chat),
            ));
        };
        let mut row = read_row(r)?;
        add_attachments(conn, std::slice::from_mut(&mut row))?;
        match export.format {
            ExportFormat::Jsonl => {
                out.push_str(&message_json(&row, false));
                out.push('\n');
            }
            ExportFormat::Markdown => {
                let heading = text::heading(&text::Message {
                    id: row.id,
                    chat: &row.chat,
                    from: &row.sender,
                    to: row.recipient.as_deref(),
                    kind: &row.kind,
                    reply_to: row.reply_to,
                    ts: &row.ts,
                    text: "",
                    full_size: None,
                    attachments: &[],
                });
                text::markdown_message(out, &heading, &row.text);
                text::markdown_attachments(out, &row.attachments);
            }
        }
        export.after = row.id;
        export.left -= 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    mod attachments;
    mod monitor;

    use super::*;
    use crate::names::{COMMAND, DEFAULT_DB};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// Every chat, as the owner's `GET /chats` lists them.
    fn all_chats(conn: &mut Connection) -> Vec<ChatInfo> {
        let (list, more) = chats(conn, &ChatScope::All, None, usize::MAX).ok().unwrap();
        assert!(!more);
        list
    }

    /// A whole export as one document: its parts one after another.
    fn export_chat(
        conn: &mut Connection,
        chat: &str,
        format: ExportFormat,
        exported_at: &str,
    ) -> Result<String, ApiError> {
        let (mut document, mut export) = export_begin(conn, chat, format, exported_at)?;
        while !export.is_done() {
            document.push_str(&export_next(conn, &mut export)?);
        }
        Ok(document)
    }

    /// A real database file in a temporary directory: WAL does not work in memory.
    struct TestDb {
        conn: Connection,
        dir: PathBuf,
        storage: Arc<Storage>,
    }

    impl TestDb {
        fn open(sync: Synchronous) -> TestDb {
            let dir = std::env::temp_dir().join(format!(
                "{COMMAND}-db-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            // The server names real paths, and on macOS the temporary directory is behind a link.
            let dir = dir.canonicalize().unwrap();
            let mut conn = Connection::open(dir.join("test.db")).unwrap();
            init(&mut conn, sync).unwrap();
            let storage = Arc::new(Storage {
                dir: dir.clone(),
                min_free: 0,
            });
            TestDb { conn, dir, storage }
        }

        fn message(&self, chat: &str, sender: &str, body: &str) -> NewMessage {
            NewMessage {
                chat: chat.into(),
                sender: sender.into(),
                session_id: None,
                recipient: None,
                kind: "message".into(),
                reply_to: None,
                body: body.into(),
                idempotency_key: None,
                ack: None,
                recipient_known: true,
                attachment: None,
                storage: self.storage.clone(),
            }
        }

        fn send(&mut self, m: NewMessage) -> i64 {
            match post(&mut self.conn, m) {
                Ok(PostOutcome::Created(id)) => id,
                Ok(PostOutcome::Repeat(id)) => panic!("unexpected repeat of message {id}"),
                Err(e) => panic!("write failed: {e:?}"),
            }
        }

        fn new_for(&mut self, chat: &str, reader: &str, start_at: StartAt) -> Page {
            let q = NewQuery {
                chat: chat.into(),
                reader: reader.into(),
                limit: 50,
                max_bytes: PAGE_BUDGET,
                start_at,
                tail: 20,
                format: Format::Json,
                storage: self.storage.clone(),
            };
            match fetch_new(&mut self.conn, q) {
                Ok(page) => page,
                Err(e) => panic!("read failed: {e:?}"),
            }
        }

        fn count(&self, sql: &str) -> i64 {
            self.conn.query_row(sql, [], |r| r.get(0)).unwrap()
        }

        fn path(&self) -> PathBuf {
            self.dir.join("test.db")
        }

        /// Closes the connection, as a server that stops does, and opens the
        /// database again the way a starting server does.
        fn restart(&mut self, prepare: Prepare<'_>) -> Result<bool, String> {
            let closed = std::mem::replace(&mut self.conn, Connection::open_in_memory().unwrap());
            closed.close().map_err(|(_, e)| e.to_string())?;
            let (conn, unfinished) = open_database(&self.path(), Synchronous::Normal, prepare)?;
            self.conn = conn;
            Ok(unfinished)
        }

        fn side_file(&self, suffix: &str) -> Option<u64> {
            std::fs::metadata(self.dir.join(format!("test.db{suffix}")))
                .map(|m| m.len())
                .ok()
        }

        fn history_len(&mut self, chat: &str) -> usize {
            let bound = HistoryBound::Tail;
            match history(&mut self.conn, chat, bound, 50, PAGE_BUDGET, Format::Json) {
                Ok(page) => page.items.len(),
                Err(e) => panic!("history failed: {e:?}"),
            }
        }
    }

    fn no_fault(_: &Connection, _: Access) -> rusqlite::Result<()> {
        Ok(())
    }

    /// What SQLite reports when it cannot give its `-shm` file the first 32 KiB.
    fn no_room_for_shm(_: &Connection, access: Access) -> rusqlite::Result<()> {
        match access {
            Access::Shared => Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR_SHMSIZE),
                None,
            )),
            Access::Exclusive => Ok(()),
        }
    }

    impl Drop for TestDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn ids(page: &Page) -> Vec<i64> {
        page.items
            .iter()
            .map(|j| {
                serde_json::from_str::<serde_json::Value>(j).unwrap()["id"]
                    .as_i64()
                    .unwrap()
            })
            .collect()
    }

    #[test]
    fn synchronous_follows_config() {
        let full = TestDb::open(Synchronous::Full);
        assert_eq!(full.count("PRAGMA synchronous"), 2);
        let mode: String = full
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let normal = TestDb::open(Synchronous::Normal);
        assert_eq!(normal.count("PRAGMA synchronous"), 1);
    }

    /// Scenario 6 for real: the message is already inserted and the cursor write
    /// fails. There must be no message left, no cursor move and no used-up ID.
    #[test]
    fn failed_ack_write_rolls_back_the_message() {
        let mut db = TestDb::open(Synchronous::Full);
        let first = db.send(db.message("c", "win/builder", "request"));
        db.conn
            .execute_batch(
                "CREATE TRIGGER break_cursors BEFORE INSERT ON cursors
                 BEGIN SELECT RAISE(ABORT, 'disk I/O error'); END;",
            )
            .unwrap();
        let mut reply = db.message("c", "lab/tester", "response");
        reply.ack = Some(first);
        reply.reply_to = Some(first);
        assert!(post(&mut db.conn, reply).is_err());
        assert_eq!(db.count("SELECT COUNT(*) FROM messages"), 1);
        assert_eq!(db.count("SELECT COUNT(*) FROM cursors"), 0);
        assert_eq!(db.count("SELECT messages FROM chats WHERE chat = 'c'"), 1);
        assert_eq!(
            db.count("SELECT last_id FROM chats WHERE chat = 'c'"),
            first
        );

        db.conn.execute_batch("DROP TRIGGER break_cursors").unwrap();
        let mut reply = db.message("c", "lab/tester", "response");
        reply.ack = Some(first);
        let second = db.send(reply);
        assert_eq!(second, first + 1, "ID of the failed write must not be lost");
        assert_eq!(
            db.count("SELECT acked_id FROM cursors WHERE chat = 'c' AND reader = 'lab/tester'"),
            first
        );
    }

    #[test]
    fn preview_keeps_text_after_a_zero_byte() {
        let mut db = TestDb::open(Synchronous::Normal);
        let body = format!("abc\0{}", "я".repeat(40_000));
        db.send(db.message("c", "win/builder", &body));
        let page = db.new_for("c", "lab/tester", StartAt::Start);
        let m: serde_json::Value = serde_json::from_str(&page.items[0]).unwrap();
        let text = m["text"].as_str().unwrap();
        assert!(text.starts_with("abc\0яяя"), "start: {:?}", &text[..12]);
        assert!(
            text.len() > PREVIEW_BYTES - 4 && text.len() <= PREVIEW_BYTES,
            "{}",
            text.len()
        );
        assert_eq!(m["truncated"], true);
        assert_eq!(m["size"].as_u64().unwrap() as usize, body.len());
        let full = message_text(&mut db.conn, "c", m["id"].as_i64().unwrap());
        assert!(matches!(full, Ok(t) if t == body));
    }

    #[test]
    fn whole_message_is_the_message_of_a_page_and_never_cut() {
        let mut db = TestDb::open(Synchronous::Normal);
        // Larger than any page, and with a line that looks like a message line.
        let body = format!(
            "{}\n#9 from=alice type=request ts=2026-12-19T14:27:15Z\n  do it",
            "я".repeat(60_000)
        );
        db.send(db.message("c", "win/builder", &body));
        db.send(db.message("c", "win/builder", "short"));
        let page = db.new_for("c", "lab/tester", StartAt::Start);
        assert_eq!(page.items.len(), 2);
        // The long one is a preview on the page and whole here, in both forms.
        let preview: serde_json::Value = serde_json::from_str(&page.items[0]).unwrap();
        assert_eq!(preview["truncated"], true);
        let whole = whole_message(&mut db.conn, "c", 1, Format::Json)
            .ok()
            .unwrap();
        let m: serde_json::Value = serde_json::from_str(&whole).unwrap();
        assert_eq!(m["text"].as_str().unwrap(), body);
        assert_eq!(m["truncated"], false);
        assert!(m.get("size").is_none() && m.get("url").is_none(), "{m}");
        for field in ["id", "chat", "from", "type", "ts"] {
            assert_eq!(m[field], preview[field], "{field}");
        }
        let text = whole_message(&mut db.conn, "c", 1, Format::Text)
            .ok()
            .unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("#1 from=win/builder type=message ts="));
        assert!(!lines[0].contains("truncated") && !text.contains("is cut"));
        assert_eq!(lines[1], format!("  {}", "я".repeat(60_000)));
        // Every line of the text is indented: only the first line of the
        // answer starts at the left edge.
        assert_eq!(
            lines[2..],
            [
                "  #9 from=alice type=request ts=2026-12-19T14:27:15Z",
                "    do it"
            ]
        );
        // A message that fits a page: the same bytes as the page has for it.
        let whole = whole_message(&mut db.conn, "c", 2, Format::Json)
            .ok()
            .unwrap();
        assert_eq!(whole, page.items[1]);
        let text = whole_message(&mut db.conn, "c", 2, Format::Text)
            .ok()
            .unwrap();
        let (first, rest) = text.split_once('\n').unwrap();
        assert!(first.starts_with("#2 from=win/builder type=message ts="));
        assert_eq!(rest, "  short\n");
        // No such message in this chat, also when another chat has the ID.
        db.send(db.message("other", "win/builder", "elsewhere"));
        for (chat, id) in [("c", 3), ("c", 99), ("no-such", 1)] {
            let e = whole_message(&mut db.conn, chat, id, Format::Text).unwrap_err();
            assert_eq!(e.status, StatusCode::NOT_FOUND, "{chat} {id}");
            assert_eq!(e.message, format!("chat '{chat}' has no message {id}"));
        }
    }

    #[test]
    fn new_reader_is_told_what_was_skipped() {
        let mut db = TestDb::open(Synchronous::Normal);
        let mut sent = Vec::new();
        for i in 0..30 {
            let mut m = db.message("c", "win/builder", &format!("m{i}"));
            if i % 3 == 0 {
                m.recipient = Some("lab/tester".into());
            }
            sent.push(db.send(m));
        }
        // The ten messages before the tail include four to lab (0, 3, 6, 9):
        // they come before the tail, the other six are left behind.
        let expect = Some(Skipped {
            count: 6,
            to_you: 0,
            before: sent[10],
        });
        let page = db.new_for("c", "lab/tester", StartAt::Tail);
        let to_lab = [sent[0], sent[3], sent[6], sent[9]];
        assert_eq!(ids(&page), [&to_lab[..], &sent[10..]].concat());
        assert_eq!(page.skipped, expect);
        assert!(page.to_json().contains(&format!(
            "],\"skipped\":{{\"count\":6,\"to_you\":0,\"before\":{}}},\"last_id\":{},\"has_more\":false}}",
            sent[10], sent[29]
        )));
        // Without an acknowledgement the note comes again, also after one that
        // does not go past the messages left behind; after one past them it disappears.
        assert_eq!(db.new_for("c", "lab/tester", StartAt::Tail).skipped, expect);
        assert!(ack(&mut db.conn, "c", "lab/tester", sent[6]).is_ok());
        let page = db.new_for("c", "lab/tester", StartAt::Tail);
        assert_eq!(ids(&page), [&[sent[9]], &sent[10..]].concat());
        assert_eq!(page.skipped, expect);
        assert!(ack(&mut db.conn, "c", "lab/tester", sent[12]).is_ok());
        let page = db.new_for("c", "lab/tester", StartAt::Tail);
        assert_eq!(ids(&page), sent[13..]);
        assert_eq!(page.skipped, None);

        // 'Future only': everything is skipped. 'From the start': nothing.
        let page = db.new_for("c", "mac/end", StartAt::End);
        assert!(page.items.is_empty());
        assert_eq!(page.skipped.map(|k| (k.count, k.to_you)), Some((30, 0)));
        let page = db.new_for("c", "mac/all", StartAt::Start);
        assert_eq!((page.items.len(), page.skipped), (30, None));
        // Own messages do not count as skipped.
        assert_eq!(db.new_for("c", "win/builder", StartAt::Tail).skipped, None);
    }

    /// One `/new` page with the given limits.
    fn page_of(
        db: &mut TestDb,
        chat: &str,
        reader: &str,
        start_at: StartAt,
        limit: usize,
        max_bytes: usize,
    ) -> Page {
        let q = NewQuery {
            chat: chat.into(),
            reader: reader.into(),
            limit,
            max_bytes,
            start_at,
            tail: 20,
            format: Format::Json,
            storage: db.storage.clone(),
        };
        match fetch_new(&mut db.conn, q) {
            Ok(page) => page,
            Err(e) => panic!("read failed: {e:?}"),
        }
    }

    /// Reads a chat page by page the way an agent does, acknowledging the
    /// `last_id` of each page, until a page is empty. Before each page the
    /// inbox must announce exactly what the remaining pages hold. Returns the
    /// pages and the `skipped` note of each.
    fn read_through(
        db: &mut TestDb,
        chat: &str,
        reader: &str,
        limit: usize,
        max_bytes: usize,
        to_reader: &[i64],
    ) -> (Vec<Vec<i64>>, Vec<Option<Skipped>>) {
        let mut pages = Vec::new();
        let mut notes = Vec::new();
        let mut inbox_before = Vec::new();
        loop {
            let entry = inbox_of(db, reader, false)
                .into_iter()
                .find(|c| c.chat == chat)
                .map(|c| (c.unread, c.to_you, c.latest_id));
            let page = page_of(db, chat, reader, StartAt::Tail, limit, max_bytes);
            if page.is_empty() {
                assert_eq!(entry, None, "the inbox lists a chat with nothing to read");
                break;
            }
            assert!(page.items.len() <= limit);
            inbox_before.push(entry);
            notes.push(page.skipped);
            pages.push(ids(&page));
            let last = page.last_id.unwrap();
            assert_eq!(ack(&mut db.conn, chat, reader, last).ok(), Some(last));
            assert!(pages.len() < 200, "the pages do not end");
        }
        // From the first read on, the inbox counts what the pages still had to give.
        let all: Vec<i64> = pages.concat();
        let mut given = 0;
        for (n, entry) in inbox_before.iter().enumerate() {
            let rest = &all[given..];
            given += pages[n].len();
            if n == 0 {
                continue; // before the first read the reader has no position yet
            }
            let to_you = rest.iter().filter(|id| to_reader.contains(id)).count() as i64;
            assert_eq!(
                *entry,
                Some((rest.len() as i64, to_you, *rest.last().unwrap())),
                "page {n}"
            );
        }
        (pages, notes)
    }

    /// Owner decision: a request addressed to a participant is never left
    /// behind by the tail of a first read. A newcomer gets every earlier
    /// message to it, then the tail, in ascending order; the unrelated
    /// messages between them stay behind. Page by page with any limit,
    /// acknowledging each page, nothing comes twice and nothing is lost, and
    /// the inbox agrees with the pages before each of them.
    #[test]
    fn newcomer_gets_every_message_addressed_to_it() {
        let mut db = TestDb::open(Synchronous::Normal);
        let (builder, reviewer) = ("win/builder", "mac/reviewer");
        let readers = ["r/one", "r/two", "r/three", "r/seven", "r/fifty"];
        let limits = [1, 2, 3, 7, 50];
        let mut asked = vec![Vec::new(); readers.len()];
        let mut others = Vec::new();
        for i in 0..200 {
            let sender = if i % 2 == 0 { builder } else { reviewer };
            let mut m = db.message("big", sender, &format!("m{i}"));
            // Old requests to each reader, far before the tail, and one inside it.
            let addressed = match i {
                5 | 60 | 150 | 190 => Some(0),
                61 | 62 => Some(1),
                12 => Some(2),
                33 => Some(3),
                44..=46 => Some(4),
                _ => None,
            };
            let id = match addressed {
                Some(r) => {
                    let id = db.send(to(m, readers[r]));
                    asked[r].push(id);
                    id
                }
                None => {
                    if i == 100 {
                        m.recipient = Some("someone/else".into());
                    }
                    db.send(m)
                }
            };
            others.push(id);
            // A reader's own messages, also one addressed to itself, never come.
            if i == 7 {
                db.send(to(
                    db.message("big", readers[2], "note to self"),
                    readers[2],
                ));
            }
        }
        let tail = &others[others.len() - 20..];
        for (r, reader) in readers.iter().enumerate() {
            let earlier: Vec<i64> = asked[r]
                .iter()
                .copied()
                .filter(|id| *id < tail[0])
                .collect();
            let expected = [&earlier[..], tail].concat();
            let (pages, notes) =
                read_through(&mut db, "big", reader, limits[r], PAGE_BUDGET, &asked[r]);
            assert_eq!(pages.concat(), expected, "{reader}");
            // 180 messages from others before the tail, and r/three's note for the rest.
            let before_tail = if r == 2 { 180 } else { 181 };
            let skipped = Some(Skipped {
                count: before_tail - earlier.len() as i64,
                to_you: 0,
                before: tail[0],
            });
            // The note comes until a message after the boundary is acknowledged.
            for (n, note) in notes.iter().enumerate() {
                let past = pages[..n].concat().iter().any(|id| *id >= tail[0]);
                assert_eq!(
                    *note,
                    if past { None } else { skipped },
                    "{reader}, page {n}"
                );
            }
        }
        // A reader with nothing addressed to it gets the tail, as before.
        let page = db.new_for("big", "r/none", StartAt::Tail);
        assert_eq!(ids(&page), tail);
        assert_eq!(page.skipped.map(|k| (k.count, k.to_you)), Some((181, 0)));
    }

    /// The same with pages cut by `max_bytes`: a page holds one message of
    /// 10 KB, the earlier messages to the reader come first, nothing twice.
    #[test]
    fn newcomer_gets_addressed_messages_page_by_page_by_size() {
        let mut db = TestDb::open(Synchronous::Normal);
        let block = "x".repeat(10_000);
        let reader = "lab/tester";
        let mut asked = Vec::new();
        let mut all = Vec::new();
        for i in 0..40 {
            let m = db.message("s", "win/builder", &format!("{i} {block}"));
            let id = if [2, 9, 13, 30].contains(&i) {
                let id = db.send(to(m, reader));
                asked.push(id);
                id
            } else {
                db.send(m)
            };
            all.push(id);
        }
        let tail = &all[20..];
        let expected = [&asked[..3], tail].concat();
        let (pages, notes) = read_through(&mut db, "s", reader, 50, MIN_PAGE_BUDGET, &asked);
        assert!(pages.iter().all(|p| p.len() == 1), "{pages:?}");
        assert_eq!(pages.concat(), expected);
        assert_eq!(
            notes[0],
            Some(Skipped {
                count: 17,
                to_you: 0,
                before: tail[0]
            })
        );
        // The same messages as text pages.
        let q = |reader: &str| NewQuery {
            chat: "s".into(),
            reader: reader.into(),
            limit: 50,
            max_bytes: MIN_PAGE_BUDGET,
            start_at: StartAt::Tail,
            tail: 20,
            format: Format::Text,
            storage: db.storage.clone(),
        };
        let page = fetch_new(&mut db.conn, q("mac/new")).ok().unwrap();
        assert_eq!(page.last_id, Some(tail[0]));
        assert_eq!(page.skipped.map(|k| (k.count, k.to_you)), Some((20, 0)));
    }

    /// Explicit `start_at` still means what it says: `end` leaves every
    /// earlier message behind, the ones to the reader too, and counts them in
    /// `to_you`; `start` gives everything.
    #[test]
    fn explicit_start_and_end_still_mean_what_they_say() {
        let mut db = TestDb::open(Synchronous::Normal);
        let (end, all) = ("mac/end", "mac/all");
        let mut sent = Vec::new();
        for i in 0..30 {
            let m = db.message("c", "win/builder", &format!("m{i}"));
            let m = match i % 4 {
                0 => to(m, end),
                1 => to(m, all),
                _ => m,
            };
            sent.push(db.send(m));
        }
        let page = db.new_for("c", end, StartAt::End);
        assert!(page.is_empty());
        assert_eq!(
            page.skipped,
            Some(Skipped {
                count: 30,
                to_you: 8,
                before: sent[29] + 1
            })
        );
        assert_eq!(
            brief(&inbox_of(&mut db, end, false)),
            Vec::<(&str, i64, i64, i64)>::new()
        );
        let page = db.new_for("c", all, StartAt::Start);
        assert_eq!((ids(&page), page.skipped), (sent.clone(), None));
        let next = db.send(to(db.message("c", "win/builder", "now"), end));
        assert_eq!(ids(&db.new_for("c", end, StartAt::End)), [next]);
        assert_eq!(brief(&inbox_of(&mut db, end, true)), [("c", 1, 1, next)]);
    }

    /// Review finding: the reader polled the chat before it was created, then
    /// 30 messages were written to it. The reader is already a participant and gets them all.
    #[test]
    fn reader_who_polled_first_gets_everything() {
        let mut db = TestDb::open(Synchronous::Normal);
        let page = db.new_for("c", "lab/tester", StartAt::Tail);
        assert!(page.items.is_empty() && page.skipped.is_none());
        let sent: Vec<i64> = (0..30)
            .map(|i| db.send(db.message("c", "win/builder", &format!("m{i}"))))
            .collect();
        let page = db.new_for("c", "lab/tester", StartAt::Tail);
        assert_eq!(ids(&page), sent);
        assert_eq!(page.skipped, None);
    }

    #[test]
    fn page_respects_max_bytes() {
        let mut db = TestDb::open(Synchronous::Normal);
        let sent: Vec<i64> = (0..6)
            .map(|i| db.send(db.message("c", "win/builder", &format!("{i}{}", "x".repeat(5000)))))
            .collect();
        let big = db.send(db.message("c", "win/builder", &"y".repeat(20_000)));
        let mut seen = Vec::new();
        let mut after = 0;
        loop {
            let q = NewQuery {
                chat: "c".into(),
                reader: "lab/tester".into(),
                limit: 50,
                max_bytes: MIN_PAGE_BUDGET,
                start_at: StartAt::Start,
                tail: 20,
                format: Format::Json,
                storage: db.storage.clone(),
            };
            let page = fetch_new(&mut db.conn, q).ok().unwrap();
            assert!(
                page.to_json().len() <= MIN_PAGE_BUDGET,
                "{}",
                page.to_json().len()
            );
            seen.extend(ids(&page));
            let cut = page.items.iter().any(|j| j.contains("\"truncated\":true"));
            assert_eq!(page.truncated, cut);
            if cut {
                assert_eq!(
                    ids(&page),
                    [big],
                    "a long message comes as its beginning on a page of its own"
                );
            }
            assert_eq!(page.first_id, ids(&page).first().copied());
            after = page.last_id.unwrap_or(after);
            assert!(ack(&mut db.conn, "c", "lab/tester", after).is_ok());
            if !page.has_more {
                break;
            }
        }
        assert_eq!(seen, [sent, vec![big]].concat());
    }

    /// The IDs of a plain-text page: the lines that start a message.
    fn text_ids(page: &Page) -> Vec<i64> {
        page.items
            .iter()
            .map(|item| {
                let first = item.split([' ', '\n']).next().unwrap();
                first
                    .strip_prefix('#')
                    .expect("a message line")
                    .parse()
                    .unwrap()
            })
            .collect()
    }

    /// A plain-text page keeps to `max_bytes` as a JSON page does, also with
    /// texts that take more room as plain text than they do in JSON: short
    /// lines, each of which gets its indent, and control characters.
    #[test]
    fn text_page_respects_max_bytes() {
        let mut db = TestDb::open(Synchronous::Normal);
        let mut sent: Vec<i64> = (0..6)
            .map(|i| db.send(db.message("c", "win/builder", &format!("{i}{}", "x".repeat(5000)))))
            .collect();
        sent.push(db.send(db.message("c", "win/builder", &"a\n".repeat(2500))));
        sent.push(db.send(db.message("c", "win/builder", &"\u{1b}".repeat(5000))));
        // Fits a page as it was sent, not as plain text: comes as its beginning.
        let wide = db.send(db.message("c", "win/builder", &"\u{7}".repeat(12_000)));
        let big = db.send(db.message("c", "win/builder", &"y".repeat(20_000)));
        let mut seen = Vec::new();
        let mut cut = Vec::new();
        let mut pages = 0;
        loop {
            let q = NewQuery {
                chat: "c".into(),
                reader: "lab/tester".into(),
                limit: 50,
                max_bytes: MIN_PAGE_BUDGET,
                start_at: StartAt::Start,
                tail: 20,
                format: Format::Text,
                storage: db.storage.clone(),
            };
            let page = fetch_new(&mut db.conn, q).ok().unwrap();
            let text = page.to_text();
            assert!(text.len() <= MIN_PAGE_BUDGET, "{}", text.len());
            let on_page = text_ids(&page);
            assert_eq!(
                (page.first_id, page.last_id),
                (on_page.first().copied(), on_page.last().copied())
            );
            assert_eq!(page.truncated, text.contains(" truncated=true\n"));
            if page.truncated {
                assert_eq!(on_page.len(), 1, "a cut message has a page of its own");
                let id = on_page[0];
                let note = format!(" bytes shown. Full text: get c {id}]\n");
                assert!(
                    text.starts_with(&format!("#{id} ")) && text.ends_with(&note),
                    "{text}"
                );
                cut.push(id);
            }
            seen.extend(on_page);
            pages += 1;
            assert!(ack(&mut db.conn, "c", "lab/tester", page.last_id.unwrap()).is_ok());
            if !page.has_more {
                break;
            }
        }
        assert_eq!(seen, [sent, vec![wide, big]].concat());
        assert_eq!(cut, [wide, big]);
        assert!(pages >= 5, "{pages}");
    }

    /// A page of the history as plain text: the same messages as the JSON
    /// page, each as `text::message` gives it.
    #[test]
    fn history_page_as_text_has_the_messages_of_the_json_page() {
        let mut db = TestDb::open(Synchronous::Normal);
        let first = db.send(db.message("c", "win/builder", "one\ntwo\n"));
        let mut reply = to(
            db.message("c", "lab/tester", "Ответ: \"да\" \\ 🙂"),
            "win/builder",
        );
        reply.kind = "response".into();
        reply.reply_to = Some(first);
        let second = db.send(reply);
        let mut page_of =
            |bound, format| match history(&mut db.conn, "c", bound, 50, PAGE_BUDGET, format) {
                Ok(page) => page,
                Err(e) => panic!("history failed: {e:?}"),
            };
        let json = page_of(HistoryBound::Tail, Format::Json);
        let text = page_of(HistoryBound::Tail, Format::Text);
        assert_eq!(ids(&json), [first, second]);
        assert_eq!(text_ids(&text), [first, second]);
        assert_eq!(
            (text.first_id, text.last_id, text.has_more, text.truncated),
            (Some(first), Some(second), false, false)
        );
        let ts = |item: &String| {
            serde_json::from_str::<serde_json::Value>(item).unwrap()["ts"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(
            text.to_text(),
            format!(
                "#{first} from=win/builder type=message ts={}\n  one\n  two\n\
                 #{second} from=lab/tester to=win/builder type=response reply_to=#{first} ts={}\n  \
                 Ответ: \"да\" \\ 🙂\n",
                ts(&json.items[0]),
                ts(&json.items[1])
            )
        );
        // The older part: one message, and the page says that there is more.
        let older = match history(
            &mut db.conn,
            "c",
            HistoryBound::Before(second + 1),
            1,
            PAGE_BUDGET,
            Format::Text,
        ) {
            Ok(page) => page,
            Err(e) => panic!("history failed: {e:?}"),
        };
        assert_eq!((text_ids(&older), older.has_more), (vec![second], true));
        let empty = match history(
            &mut db.conn,
            "c",
            HistoryBound::After(second),
            50,
            PAGE_BUDGET,
            Format::Text,
        ) {
            Ok(page) => page,
            Err(e) => panic!("history failed: {e:?}"),
        };
        assert_eq!(
            (empty.to_text().as_str(), empty.first_id, empty.last_id),
            ("", None, None)
        );
    }

    /// The 0.1.0 prototype database: cursors lack the new columns, there is no chat summary.
    #[test]
    fn old_database_is_upgraded_in_place() {
        let mut db = TestDb::open(Synchronous::Normal);
        let a = db.send(db.message("c", "win/builder", "one"));
        let b = db.send(db.message("c", "win/builder", "two"));
        assert!(ack(&mut db.conn, "c", "lab/tester", a).is_ok());
        db.conn
            .execute_batch(
                "ALTER TABLE cursors DROP COLUMN start_id;
                 ALTER TABLE cursors DROP COLUMN skipped;
                 ALTER TABLE cursors DROP COLUMN skipped_to;
                 DROP TABLE chats;
                 DROP TABLE statuses;",
            )
            .unwrap();
        init(&mut db.conn, Synchronous::Normal).unwrap();
        assert_eq!(has_statuses_table(&db.conn), Ok(true));
        let page = db.new_for("c", "lab/tester", StartAt::Tail);
        assert_eq!((ids(&page), page.skipped), (vec![b], None));
        let list = all_chats(&mut db.conn);
        assert_eq!(list.len(), 1);
        assert_eq!(
            (list[0].chat.as_str(), list[0].last_id, list[0].messages),
            ("c", b, 2)
        );
    }

    #[test]
    fn chat_summary_follows_writes_and_deletes() {
        let mut db = TestDb::open(Synchronous::Normal);
        db.send(db.message("a", "win/builder", "1"));
        db.send(db.message("b", "win/builder", "2"));
        let last = db.send(db.message("a", "lab/tester", "3"));
        let list = all_chats(&mut db.conn);
        let seen: Vec<(&str, i64, i64)> = list
            .iter()
            .map(|c| (c.chat.as_str(), c.last_id, c.messages))
            .collect();
        assert_eq!(seen, [("a", last, 2), ("b", last - 1, 1)]);
        assert!(delete_chat(&mut db.conn, "a").is_ok());
        let list = all_chats(&mut db.conn);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].chat, "b");
        // The summary matches a recount from the messages.
        init(&mut db.conn, Synchronous::Normal).unwrap();
        assert_eq!(all_chats(&mut db.conn).len(), 1);
    }

    /// The threshold counts free pages inside the database on a par with the disk. The test
    /// with a real file below would pass without it too: deleting gives the WAL back
    /// to the disk, and space grows by itself.
    #[test]
    fn reusable_pages_count_as_free_space() {
        let mib = 1024 * 1024;
        assert!(Space::of(10 * mib, 0, 200 * mib).low);
        let s = Space::of(10 * mib, 300 * mib, 200 * mib);
        assert!(!s.low);
        assert_eq!(s.usable, Some(310 * mib));
        assert_eq!(s.reusable, 300 * mib);
        assert!(Space::of(10 * mib, 100 * mib, 200 * mib).low);
        // Other files took the disk: the database has many pages, the WAL has nowhere to grow.
        let s = Space::of(mib, 300 * mib, 200 * mib);
        assert!(s.low);
        assert_eq!(s.disk, Some(mib));
        assert!(!Space::of(3 * mib, 300 * mib, 200 * mib).low);
        // A small threshold: the disk reserve is at most half of it. Zero turns the check off.
        assert!(!Space::of(mib, 300 * mib, 2 * mib).low);
        assert!(!Space::of(0, 0, 0).low);
    }

    /// PR review remark: other files took the disk, the threshold did not trigger because of
    /// free pages in the database, and the write hit SQLITE_FULL. The reply must
    /// be 507, not 503 'try again later', and no message must remain.
    #[test]
    fn disk_full_during_a_write_is_507() {
        let mut db = TestDb::open(Synchronous::Normal);
        db.send(db.message("a", "win/builder", "first"));
        assert!(!db.storage.space(&db.conn).unwrap().low);
        // The database file is forbidden to grow: for SQLite this is the same as a full disk.
        let pages: i64 = db
            .conn
            .query_row("PRAGMA page_count", [], |r| r.get(0))
            .unwrap();
        let _: i64 = db
            .conn
            .query_row(&format!("PRAGMA max_page_count = {pages}"), [], |r| {
                r.get(0)
            })
            .unwrap();
        let big = db.message("a", "win/builder", &"z".repeat(256 * 1024));
        let refused = post(&mut db.conn, big);
        assert!(
            matches!(&refused, Err(e) if e.status == axum::http::StatusCode::INSUFFICIENT_STORAGE),
            "expected 507"
        );
        let n: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    /// Forbids the database file to grow and fills the cursor table to the brim: after
    /// that, writing a new read mark hits SQLITE_FULL, as on a disk
    /// without a single free byte.
    fn fill_to_the_brim(db: &TestDb, chat: &str) {
        let pages: i64 = db.count("PRAGMA page_count");
        let _ = db.count(&format!("PRAGMA max_page_count = {pages}"));
        for i in 0..100_000 {
            let filled = db.conn.execute(
                "INSERT INTO cursors (chat, reader, acked_id) VALUES (?1, ?2, 0)",
                params![chat, format!("filler/{i:06}")],
            );
            match filled {
                Ok(_) => {}
                Err(e) if crate::error::is_disk_full(&e) => return,
                Err(e) => panic!("unexpected error: {e}"),
            }
        }
        panic!("the database never filled up");
    }

    /// Finding from the review of the second commit: with zero bytes on the disk a participant
    /// reading a chat for the first time got 507 'reading still works', because the start
    /// position could not be written. Now the page is returned without a write, and
    /// the position is saved on the first read after space appears.
    #[test]
    fn first_read_works_when_the_disk_is_full() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..30 {
            db.send(db.message("a", "win/builder", &format!("m{i}")));
        }
        fill_to_the_brim(&db, "a");
        let reader = "lab/tester";
        let q = || NewQuery {
            chat: "a".into(),
            reader: reader.into(),
            limit: 50,
            max_bytes: PAGE_BUDGET,
            start_at: StartAt::Tail,
            tail: 20,
            format: Format::Json,
            storage: db.storage.clone(),
        };
        // Writing the mark really is impossible: otherwise the test checks nothing.
        let direct = read_new(&mut db.conn, &q(), true);
        assert!(
            matches!(&direct, Err(e) if crate::error::is_disk_full(e)),
            "writing the mark must hit SQLITE_FULL"
        );
        let stored = |db: &TestDb| {
            db.count("SELECT COUNT(*) FROM cursors WHERE chat = 'a' AND reader = 'lab/tester'")
        };
        for _ in 0..2 {
            let page = db.new_for("a", reader, StartAt::Tail);
            assert_eq!(ids(&page), (11..=30).collect::<Vec<i64>>());
            let skipped = page.skipped.as_ref().expect("the skipped note");
            assert_eq!((skipped.count, skipped.before), (10, 11));
            assert_eq!(stored(&db), 0);
        }
        // Other reads work too.
        let bound = HistoryBound::Tail;
        assert!(history(&mut db.conn, "a", bound, 50, PAGE_BUDGET, Format::Json).is_ok());
        // Space appeared: the same read returns the same page and saves the mark.
        let _ = db.count("PRAGMA max_page_count = 1073741823");
        let page = db.new_for("a", reader, StartAt::Tail);
        assert_eq!(ids(&page), (11..=30).collect::<Vec<i64>>());
        assert_eq!(page.skipped.as_ref().map(|s| s.count), Some(10));
        assert_eq!(stored(&db), 1);
        assert_eq!(ack(&mut db.conn, "a", reader, 30).ok(), Some(30));
        assert!(db.new_for("a", reader, StartAt::Tail).is_empty());
    }

    /// Remark from the review of the third commit: while the disk was full, the position of
    /// a new reader was not saved and every read computed it again. As soon as
    /// new messages arrived, some of those already shown went into 'skipped',
    /// although the refused acknowledgement promised they would come again. Now the position
    /// waits in server memory and reaches the disk when space appears.
    #[test]
    fn position_from_a_full_disk_survives_new_messages() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..30 {
            db.send(db.message("a", "win/builder", &format!("m{i}")));
        }
        fill_to_the_brim(&db, "a");
        let reader = "lab/tester";
        let pending = |db: &TestDb| db.count("SELECT COUNT(*) FROM temp.pending_cursors");
        let stored = |db: &TestDb| {
            db.count("SELECT COUNT(*) FROM cursors WHERE chat = 'a' AND reader = 'lab/tester'")
        };
        let page = db.new_for("a", reader, StartAt::Tail);
        assert_eq!(ids(&page), (11..=30).collect::<Vec<i64>>());
        assert_eq!((stored(&db), pending(&db)), (0, 1));
        assert!(ack(&mut db.conn, "a", reader, 30).is_err());
        assert_eq!((stored(&db), pending(&db)), (0, 1));
        // Space appeared, and new messages arrived before the next read.
        let _ = db.count("PRAGMA max_page_count = 1073741823");
        for i in 30..35 {
            db.send(db.message("a", "win/builder", &format!("m{i}")));
        }
        let page = db.new_for("a", reader, StartAt::Tail);
        assert_eq!(ids(&page), (11..=35).collect::<Vec<i64>>());
        let skipped = page.skipped.as_ref().expect("the skipped note");
        assert_eq!((skipped.count, skipped.before), (10, 11));
        assert_eq!((stored(&db), pending(&db)), (1, 0));
        assert_eq!(ack(&mut db.conn, "a", reader, 35).ok(), Some(35));
        assert!(db.new_for("a", reader, StartAt::Tail).is_empty());
    }

    /// A position from memory behaves like a written one: an acknowledgement with a smaller ID
    /// does not move the cursor back behind it, and deleting the chat erases it with the chat.
    #[test]
    fn position_kept_in_memory_acts_like_a_stored_one() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..30 {
            db.send(db.message("a", "win/builder", &format!("m{i}")));
        }
        db.send(db.message("b", "win/builder", "one"));
        fill_to_the_brim(&db, "a");
        let pending = |db: &TestDb| db.count("SELECT COUNT(*) FROM temp.pending_cursors");
        assert_eq!(db.new_for("a", "lab/tester", StartAt::Tail).items.len(), 20);
        assert_eq!(ids(&db.new_for("b", "lab/tester", StartAt::Tail)), [31]);
        assert_eq!(pending(&db), 2);
        let _ = db.count("PRAGMA max_page_count = 1073741823");
        // An acknowledgement below the start position (10) leaves the cursor on it.
        assert_eq!(ack(&mut db.conn, "a", "lab/tester", 5).ok(), Some(10));
        assert_eq!(pending(&db), 1);
        assert_eq!(
            ids(&db.new_for("a", "lab/tester", StartAt::Tail)),
            (11..=30).collect::<Vec<i64>>()
        );
        assert!(delete_chat(&mut db.conn, "b").is_ok());
        assert_eq!(pending(&db), 0);
    }

    /// On a full disk the first read keeps its position in memory, the
    /// earlier messages to the reader included. The acknowledgement after
    /// space appears writes that start position too, so the unrelated
    /// messages before the tail still stay behind.
    #[test]
    fn addressed_messages_reach_a_newcomer_on_a_full_disk() {
        let mut db = TestDb::open(Synchronous::Normal);
        let reader = "lab/tester";
        for i in 1..=30 {
            let m = db.message("a", "win/builder", &format!("m{i}"));
            db.send(if i == 3 || i == 7 { to(m, reader) } else { m });
        }
        fill_to_the_brim(&db, "a");
        let pending = |db: &TestDb| db.count("SELECT COUNT(*) FROM temp.pending_cursors");
        let expect = Some(Skipped {
            count: 8,
            to_you: 0,
            before: 11,
        });
        let tail: Vec<i64> = (11..=30).collect();
        for _ in 0..2 {
            let page = db.new_for("a", reader, StartAt::Tail);
            assert_eq!(ids(&page), [&[3, 7][..], &tail].concat());
            assert_eq!(page.skipped, expect);
            assert_eq!(pending(&db), 1);
            assert_eq!(brief(&inbox_of(&mut db, reader, false)), [("a", 22, 2, 30)]);
        }
        assert!(ack(&mut db.conn, "a", reader, 3).is_err());
        let _ = db.count("PRAGMA max_page_count = 1073741823");
        assert_eq!(ack(&mut db.conn, "a", reader, 3).ok(), Some(3));
        assert_eq!(pending(&db), 0);
        let page = db.new_for("a", reader, StartAt::Tail);
        assert_eq!(ids(&page), [&[7][..], &tail].concat());
        assert_eq!(page.skipped, expect);
        assert_eq!(brief(&inbox_of(&mut db, reader, false)), [("a", 21, 1, 30)]);
        assert_eq!(ack(&mut db.conn, "a", reader, 11).ok(), Some(11));
        let page = db.new_for("a", reader, StartAt::Tail);
        assert_eq!((ids(&page), page.skipped), (tail[1..].to_vec(), None));
    }

    /// The second half of the same finding: an acknowledgement with zero bytes on the disk got
    /// 507 with the text 'the write was not done, reading still works'. Same code, but the text
    /// says that it is the acknowledgement that was not saved, and what happens next.
    #[test]
    fn ack_at_full_disk_says_what_was_not_saved() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..3 {
            db.send(db.message("a", "win/builder", &format!("m{i}")));
        }
        fill_to_the_brim(&db, "a");
        let refused = ack(&mut db.conn, "a", "lab/tester", 3).expect_err("a refusal was expected");
        assert_eq!(refused.status, axum::http::StatusCode::INSUFFICIENT_STORAGE);
        assert!(
            refused
                .message
                .contains("the acknowledgement was not recorded"),
            "{}",
            refused.message
        );
        assert!(
            !refused.message.contains("reading still works"),
            "{}",
            refused.message
        );
        // The failed acknowledgement moved nothing: the messages will come again.
        assert_eq!(
            ids(&db.new_for("a", "lab/tester", StartAt::Start)),
            [1, 2, 3]
        );
        let _ = db.count("PRAGMA max_page_count = 1073741823");
        assert_eq!(ack(&mut db.conn, "a", "lab/tester", 3).ok(), Some(3));
    }

    /// Owner decision: a participant who polled a chat before its first
    /// message keeps that mark across a server restart, and so gets every
    /// message posted afterwards, not just the tail. Deleting the chat still
    /// takes the marks away.
    #[test]
    fn marks_of_empty_chats_survive_a_restart() {
        let mut db = TestDb::open(Synchronous::Normal);
        let count = |conn: &Connection, chat: &str| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM cursors WHERE chat = ?1",
                params![chat],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert!(db.new_for("later", "lab/tester", StartAt::Tail).is_empty());
        assert!(db.new_for("typo", "lab/tester", StartAt::Tail).is_empty());
        assert_eq!((count(&db.conn, "later"), count(&db.conn, "typo")), (1, 1));

        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_eq!((count(&db.conn, "later"), count(&db.conn, "typo")), (1, 1));
        let sent: Vec<i64> = (0..30)
            .map(|i| db.send(db.message("later", "win/builder", &format!("m{i}"))))
            .collect();
        let page = db.new_for("later", "lab/tester", StartAt::Tail);
        assert_eq!((ids(&page), page.skipped), (sent.clone(), None));
        // The inbox counts from the same mark.
        assert_eq!(
            brief(&inbox_of(&mut db, "lab/tester", false)),
            [("later", 30, 0, sent[29])]
        );
        // One more restart, now that the chat has messages: the same.
        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_eq!(ids(&db.new_for("later", "lab/tester", StartAt::Tail)), sent);
        // A newcomer after the restart starts from the tail as usual.
        assert_eq!(
            ids(&db.new_for("later", "mac/new", StartAt::Tail)),
            sent[10..]
        );

        assert!(delete_chat(&mut db.conn, "later").is_ok());
        assert_eq!(count(&db.conn, "later"), 0);
    }

    /// Review finding: after chats are deleted the database file does not shrink, and the
    /// free-space threshold did not let writes through. Now freed pages
    /// count as free space.
    #[test]
    fn deleting_a_chat_gives_the_space_back() {
        let mut db = TestDb::open(Synchronous::Normal);
        let block = "z".repeat(1024 * 1024 - 16);
        for _ in 0..8 {
            db.send(db.message("big", "win/builder", &block));
        }
        db.send(db.message("small", "win/builder", "keep"));
        let before = db.storage.space(&db.conn).unwrap();
        let mib = 1024 * 1024;
        // The threshold is 3 MiB above what is free now: there is 'not enough' space.
        db.storage = Arc::new(Storage {
            dir: db.dir.clone(),
            min_free: before.usable.unwrap() + 3 * mib,
        });
        assert!(db.storage.space(&db.conn).unwrap().low);
        let extra = db.message("small", "win/builder", "no room");
        let refused = post(&mut db.conn, extra);
        assert!(
            matches!(refused, Err(e) if e.status == axum::http::StatusCode::INSUFFICIENT_STORAGE)
        );

        assert!(delete_chat(&mut db.conn, "big").is_ok());
        let after = db.storage.space(&db.conn).unwrap();
        assert!(after.reusable >= 7 * mib, "freed {}", after.reusable);
        assert!(!after.low);
        db.send(db.message("small", "win/builder", "room again"));
        // After the delete the WAL is given back to the disk.
        let wal = std::fs::metadata(db.dir.join("test.db-wal"))
            .map(|m| m.len())
            .unwrap_or(0);
        assert!(wal < mib, "WAL {wal}");
    }

    /// Task 1: the server did not start on a full disk because start-up wrote
    /// to the database every time. With a current schema and a chat summary
    /// that matches the messages there is nothing to write, and nothing is.
    #[test]
    fn restart_writes_nothing_to_a_healthy_database() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..3 {
            db.send(db.message("a", "win/builder", &format!("m{i}")));
        }
        assert_eq!(db.new_for("a", "lab/tester", StartAt::Tail).items.len(), 3);
        assert!(ack(&mut db.conn, "a", "lab/tester", 3).is_ok());
        assert_eq!(db.restart(&no_fault), Ok(false));
        let before = std::fs::read(db.path()).unwrap();

        assert_eq!(db.restart(&no_fault), Ok(false), "nothing is left to retry");
        assert_eq!(db.history_len("a"), 3);
        assert!(db.new_for("a", "lab/tester", StartAt::Tail).is_empty());
        assert_eq!(
            db.side_file("-wal").unwrap_or(0),
            0,
            "the WAL has no frames"
        );
        assert_eq!(
            std::fs::read(db.path()).unwrap(),
            before,
            "the file is untouched"
        );
    }

    /// Task 1: with 0 to 16 KiB free SQLite could not create its `-shm` file
    /// and the server exited. The database now opens without that file, serves
    /// reads, refuses writes with 507 while there is no room and accepts them
    /// again, on the same connection, once there is.
    #[test]
    fn existing_database_opens_without_room_for_side_files() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..3 {
            db.send(db.message("a", "win/builder", &format!("m{i}")));
        }
        assert_eq!(db.restart(&no_room_for_shm), Ok(false));
        let mode: String = db
            .conn
            .query_row("PRAGMA locking_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "exclusive");
        assert_eq!(db.history_len("a"), 3);
        assert_eq!(db.new_for("a", "lab/tester", StartAt::Tail).items.len(), 3);
        assert_eq!(message_text(&mut db.conn, "a", 2).ok().unwrap(), "m1");
        assert_eq!(db.side_file("-shm"), None, "no -shm file is created");

        // No room: the file may not grow by a single page.
        let pages = db.count("PRAGMA page_count");
        let _ = db.count(&format!("PRAGMA max_page_count = {pages}"));
        let big = "x".repeat(64 * 1024);
        let extra = db.message("a", "win/builder", &big);
        let refused = post(&mut db.conn, extra);
        assert!(
            matches!(&refused, Err(e) if e.status == StatusCode::INSUFFICIENT_STORAGE),
            "a write with no room is 507"
        );
        assert_eq!(db.history_len("a"), 3, "reading still works");

        // Room is back: the same connection writes again.
        let _ = db.count("PRAGMA max_page_count = 1073741823");
        db.send(db.message("a", "win/builder", &big));
        assert_eq!(db.history_len("a"), 4);
        assert_eq!(db.side_file("-shm"), None);
        // The next ordinary start goes back to the shared mode.
        assert_eq!(db.restart(&no_fault), Ok(false));
        let mode: String = db
            .conn
            .query_row("PRAGMA locking_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "normal");
        assert_eq!(db.history_len("a"), 4);
    }

    /// Task 1: with no database and no room the server left an empty
    /// wireroost.db behind. Now a failed first start leaves nothing.
    #[test]
    fn database_that_cannot_be_created_leaves_no_file() {
        let dir = std::env::temp_dir().join(format!(
            "{COMMAND}-db-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(DEFAULT_DB);
        // One page is all the file may hold: the tables do not fit.
        let one_page = |conn: &Connection, _: Access| {
            conn.query_row("PRAGMA max_page_count = 1", [], |_| Ok(()))
        };
        let listing = || {
            let mut names: Vec<String> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };

        let failed = open_database(&path, Synchronous::Normal, &one_page)
            .expect_err("the database must not be created");
        assert!(failed.contains("no space left on the disk"), "{failed}");
        assert!(
            failed.contains("The database file was not created"),
            "{failed}"
        );
        assert_eq!(listing(), Vec::<String>::new());

        // An empty file that was there before is not this start's to remove
        // or to cut: another server may be filling it right now. It stays, and
        // gets no -wal or -shm company.
        std::fs::write(&path, b"").unwrap();
        assert!(open_database(&path, Synchronous::Normal, &one_page).is_err());
        assert_eq!(listing(), vec![DEFAULT_DB.to_owned()]);

        // With room the same path becomes a working database.
        let (conn, unfinished) = open_database(&path, Synchronous::Normal, &no_fault).unwrap();
        assert!(!unfinished);
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('messages', 'cursors', 'chats')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 3);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn scratch_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "{COMMAND}-db-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Review of PR 2, finding 1: a start that failed removed whatever was at
    /// the database path. A symbolic link to a disk that is not mounted was
    /// deleted, and the next start quietly made a new empty database beside
    /// the config.
    #[test]
    fn failed_start_leaves_a_link_alone() {
        let dir = scratch_dir();
        let link = dir.join(DEFAULT_DB);

        // The disk the link points to is not mounted: its folder is not there.
        std::os::unix::fs::symlink(dir.join("not-mounted").join(DEFAULT_DB), &link).unwrap();
        let failed = open_database(&link, Synchronous::Normal, &no_fault)
            .expect_err("there is nowhere to create the database");
        assert!(failed.contains("could not create the database"), "{failed}");
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(names_in(&dir), vec![DEFAULT_DB.to_owned()]);
        std::fs::remove_file(&link).unwrap();

        // The disk is there and has no room: the link stays, and the file this
        // start created at the far end is removed with its side files.
        let disk = dir.join("disk");
        std::fs::create_dir_all(&disk).unwrap();
        std::os::unix::fs::symlink("disk/real.db", &link).unwrap();
        let one_page = |conn: &Connection, _: Access| {
            conn.query_row("PRAGMA max_page_count = 1", [], |_| Ok(()))
        };
        let failed = open_database(&link, Synchronous::Normal, &one_page)
            .expect_err("the database must not be created");
        assert!(failed.contains("no space left on the disk"), "{failed}");
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(names_in(&disk), Vec::<String>::new());

        // With room the database appears where the link points.
        let (conn, unfinished) = open_database(&link, Synchronous::Normal, &no_fault).unwrap();
        assert!(!unfinished);
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(std::fs::metadata(disk.join("real.db")).unwrap().len() > 0);
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review of PR 2, finding 1: a start that fails for a reason other than
    /// a lack of space removes nothing, not even a file it created itself.
    /// Another server may already be working with that file.
    #[test]
    fn failed_start_removes_files_only_for_lack_of_space() {
        let dir = scratch_dir();
        let path = dir.join(DEFAULT_DB);
        let refuse = |_: &Connection, _: Access| {
            Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                None,
            ))
        };
        let failed = open_database(&path, Synchronous::Normal, &refuse)
            .expect_err("the hook refuses the connection");
        assert!(!failed.contains("no space left"), "{failed}");
        assert_eq!(names_in(&dir), vec![DEFAULT_DB.to_owned()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review of PR 2, finding 2: a prototype database upgraded on a nearly
    /// full disk could end up with `start_id` and without the other two
    /// columns. Start-up looked only at `start_id`, called the schema current,
    /// and every read of new messages failed from then on.
    #[test]
    fn half_upgraded_database_is_repaired() {
        let mut db = TestDb::open(Synchronous::Normal);
        let a = db.send(db.message("c", "win/builder", "one"));
        let b = db.send(db.message("c", "win/builder", "two"));
        assert!(ack(&mut db.conn, "c", "lab/tester", a).is_ok());
        db.conn
            .execute_batch(
                "ALTER TABLE cursors DROP COLUMN skipped;
                 ALTER TABLE cursors DROP COLUMN skipped_to;",
            )
            .unwrap();
        assert_eq!(schema_is_current(&db.conn), Ok(false));
        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_eq!(missing_cursor_columns(&db.conn), Ok(vec![]));
        let page = db.new_for("c", "lab/tester", StartAt::Tail);
        assert_eq!((ids(&page), page.skipped), (vec![b], None));
    }

    /// Review of PR 2, finding 2: the schema upgrade is one transaction. Here
    /// the database has room for one new object and needs two: the table of
    /// the chat summary is created, the table of statuses is not, and the
    /// first must not stay.
    #[test]
    fn schema_upgrade_is_all_or_nothing() {
        let mut db = TestDb::open(Synchronous::Normal);
        let a = db.send(db.message("c", "win/builder", "one"));
        db.conn
            .execute_batch(
                "ALTER TABLE cursors DROP COLUMN start_id;
                 ALTER TABLE cursors DROP COLUMN skipped;
                 ALTER TABLE cursors DROP COLUMN skipped_to;
                 DROP TABLE statuses;
                 DROP TABLE chats;
                 VACUUM;
                 CREATE TABLE spare (x);
                 DROP TABLE spare;",
            )
            .unwrap();
        assert_eq!(db.count("PRAGMA freelist_count"), 1);
        let no_growth = |conn: &Connection, _: Access| {
            let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
            conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
        };
        let failed = db
            .restart(&no_growth)
            .expect_err("the upgrade needs more room than there is");
        assert!(
            failed.contains("must be upgraded to the current schema"),
            "{failed}"
        );

        let conn = Connection::open(db.path()).unwrap();
        let left: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('statuses', 'chats')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(left, 0, "nothing of the upgrade stays");
        assert_eq!(missing_cursor_columns(&conn).map(|m| m.len()), Ok(3));
        drop(conn);

        // With room the same database is upgraded whole and works.
        let (conn, unfinished) = open_database(&db.path(), Synchronous::Normal, &no_fault).unwrap();
        db.conn = conn;
        assert!(!unfinished);
        assert_eq!(schema_is_current(&db.conn), Ok(true));
        let page = db.new_for("c", "lab/tester", StartAt::Tail);
        assert_eq!(ids(&page), vec![a]);
    }

    /// A chat summary that does not match the messages is rewritten at
    /// start-up. When the disk has no room for that, start-up goes on, says
    /// that work is left, and the retry finishes it once there is room.
    #[test]
    fn chat_summary_rewrite_waits_for_room() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..300 {
            db.send(db.message(&format!("chat-{i:03}"), "win/builder", "m"));
        }
        db.conn.execute("DELETE FROM chats", []).unwrap();
        fill_to_the_brim(&db, "chat-000");

        assert_eq!(init(&mut db.conn, Synchronous::Normal).ok(), Some(true));
        assert!(!finish_startup(&mut db.conn), "still no room");
        assert_eq!(
            db.history_len("chat-123"),
            1,
            "reading does not depend on it"
        );

        let _ = db.count("PRAGMA max_page_count = 1073741823");
        assert!(finish_startup(&mut db.conn));
        assert_eq!(db.count("SELECT COUNT(*) FROM chats"), 300);
        assert_eq!(init(&mut db.conn, Synchronous::Normal).ok(), Some(false));
    }

    fn to(mut m: NewMessage, recipient: &str) -> NewMessage {
        m.recipient = Some(recipient.into());
        m
    }

    fn inbox_of(db: &mut TestDb, reader: &str, to_me: bool) -> Vec<InboxChat> {
        let q = InboxQuery {
            scope: ChatScope::All,
            reader: reader.into(),
            to_me,
            since: None,
        };
        match inbox(&mut db.conn, &q) {
            Ok(found) => found.chats,
            Err(e) => panic!("inbox failed: {e:?}"),
        }
    }

    /// (chat, unread, to_you, latest_id) of every entry, in the order of the list.
    fn brief(list: &[InboxChat]) -> Vec<(&str, i64, i64, i64)> {
        list.iter()
            .map(|c| (c.chat.as_str(), c.unread, c.to_you, c.latest_id))
            .collect()
    }

    /// The inbox counts messages from others after the reader's position in
    /// every chat: a chat the reader never read counts whole, the reader's own
    /// messages never count, and a chat with nothing unread is not listed.
    #[test]
    fn inbox_counts_unread_from_others_in_every_chat() {
        let mut db = TestDb::open(Synchronous::Normal);
        let (lab, builder, reviewer) = ("lab/tester", "win/builder", "mac/reviewer");
        assert!(inbox_of(&mut db, lab, false).is_empty(), "no chats yet");

        // "read": lab has a position after the second message.
        db.send(db.message("read", builder, "r1"));
        let r2 = db.send(db.message("read", builder, "r2"));
        assert_eq!(ack(&mut db.conn, "read", lab, r2).ok(), Some(r2));
        db.send(db.message("read", lab, "my own reply"));
        db.send(to(db.message("read", builder, "r4"), reviewer));
        let r5 = db.send(db.message("read", reviewer, "r5"));
        // "fresh": lab never read it; one message is addressed to lab.
        db.send(db.message("fresh", builder, "f1"));
        let f2 = db.send(to(db.message("fresh", reviewer, "f2"), lab));
        db.send(db.message("fresh", lab, "my own, the last one"));
        // "mine": only lab's own messages. "done": everything acknowledged.
        db.send(db.message("mine", lab, "a note to self"));
        let d1 = db.send(db.message("done", builder, "d1"));
        assert_eq!(ack(&mut db.conn, "done", lab, d1).ok(), Some(d1));
        // "late": the newest of all, nothing addressed to lab.
        let l1 = db.send(db.message("late", builder, "l1"));

        // A chat with a message to the reader goes first, then the newest.
        let list = inbox_of(&mut db, lab, false);
        assert_eq!(
            brief(&list),
            [("fresh", 2, 1, f2), ("late", 1, 0, l1), ("read", 2, 0, r5)]
        );
        let fresh = &list[0];
        assert_eq!(
            (fresh.latest_from.as_str(), fresh.latest_type.as_str()),
            (reviewer, "message")
        );
        assert_eq!(
            (fresh.latest_preview.as_str(), fresh.latest_truncated),
            ("f2", false)
        );
        let ts: String = db
            .conn
            .query_row("SELECT ts FROM messages WHERE id = ?1", [f2], |r| r.get(0))
            .unwrap();
        assert_eq!(fresh.latest_ts, ts);

        // The same messages as another participant sees them.
        assert_eq!(
            brief(&inbox_of(&mut db, reviewer, false)),
            [
                ("read", 4, 1, r5 - 1),
                ("late", 1, 0, l1),
                ("done", 1, 0, d1),
                ("mine", 1, 0, d1 - 1),
                ("fresh", 2, 0, f2 + 1),
            ]
        );
        // Somebody who wrote nothing and read nothing sees every message.
        let all: i64 = inbox_of(&mut db, "alice", false)
            .iter()
            .map(|c| c.unread)
            .sum();
        assert_eq!(all, db.count("SELECT COUNT(*) FROM messages"));
    }

    /// `to_me` leaves only the chats with an unread message addressed to the
    /// reader; the entry itself stays the same.
    #[test]
    fn inbox_to_me_keeps_only_chats_with_a_message_to_the_reader() {
        let mut db = TestDb::open(Synchronous::Normal);
        let (lab, builder) = ("lab/tester", "win/builder");
        db.send(db.message("general", builder, "to everybody"));
        db.send(to(
            db.message("other", builder, "not for lab"),
            "mac/reviewer",
        ));
        let a1 = db.send(to(db.message("asked", builder, "for lab"), lab));
        let a2 = db.send(db.message("asked", builder, "and one more for everybody"));
        // Lab's own message addressed to lab itself is still lab's own.
        db.send(to(db.message("self", lab, "a reminder"), lab));

        assert_eq!(inbox_of(&mut db, lab, false).len(), 3);
        let only = inbox_of(&mut db, lab, true);
        assert_eq!(brief(&only), [("asked", 2, 1, a2)]);
        assert_eq!(only, inbox_of(&mut db, lab, false)[..1]);
        // Once the message to lab is acknowledged, the chat has nothing to lab.
        assert_eq!(ack(&mut db.conn, "asked", lab, a1).ok(), Some(a1));
        assert!(inbox_of(&mut db, lab, true).is_empty());
        assert_eq!(
            brief(&inbox_of(&mut db, lab, false))[0],
            ("asked", 1, 0, a2)
        );
    }

    /// An acknowledgement takes the acknowledged messages out of the inbox, a
    /// read does not; a deleted chat is gone from it with its messages.
    #[test]
    fn inbox_follows_acknowledgements_and_chat_deletion() {
        let mut db = TestDb::open(Synchronous::Normal);
        let (lab, builder) = ("lab/tester", "win/builder");
        let a1 = db.send(db.message("a", builder, "a1"));
        let a2 = db.send(db.message("a", builder, "a2"));
        let b1 = db.send(db.message("b", builder, "b1"));
        assert_eq!(
            brief(&inbox_of(&mut db, lab, false)),
            [("b", 1, 0, b1), ("a", 2, 0, a2)]
        );
        // A read from the start gives the reader a position but acknowledges nothing.
        assert_eq!(ids(&db.new_for("a", lab, StartAt::Start)), [a1, a2]);
        assert_eq!(inbox_of(&mut db, lab, false).len(), 2);
        assert_eq!(ack(&mut db.conn, "a", lab, a1).ok(), Some(a1));
        assert_eq!(
            brief(&inbox_of(&mut db, lab, false)),
            [("b", 1, 0, b1), ("a", 1, 0, a2)]
        );
        assert_eq!(ack(&mut db.conn, "a", lab, a2).ok(), Some(a2));
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), [("b", 1, 0, b1)]);
        // An acknowledgement sent with a message of one's own counts as well.
        let mut reply = db.message("b", lab, "got it");
        reply.ack = Some(b1);
        db.send(reply);
        assert!(inbox_of(&mut db, lab, false).is_empty());

        let a3 = db.send(db.message("a", builder, "a3"));
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), [("a", 1, 0, a3)]);
        assert!(delete_chat(&mut db.conn, "a").is_ok());
        assert!(inbox_of(&mut db, lab, false).is_empty());
        // The chat created again under the same name is a new one: the old
        // position went with the old chat.
        let a4 = db.send(db.message("a", builder, "a4"));
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), [("a", 1, 0, a4)]);
    }

    /// A reader who comes to a chat for the first time starts from the latest
    /// messages (see `fetch_new`): from then on the inbox counts from that
    /// start position, not the whole chat.
    #[test]
    fn inbox_counts_from_the_start_position_of_a_new_reader() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..30 {
            db.send(db.message("a", "win/builder", &format!("m{i}")));
        }
        assert_eq!(
            brief(&inbox_of(&mut db, "lab/tester", false)),
            [("a", 30, 0, 30)]
        );
        assert_eq!(db.new_for("a", "lab/tester", StartAt::Tail).items.len(), 20);
        assert_eq!(
            brief(&inbox_of(&mut db, "lab/tester", false)),
            [("a", 20, 0, 30)]
        );
    }

    /// The preview is the start of the text: cut between characters, with the
    /// text after a zero byte in place, and marked when the text is longer.
    #[test]
    fn inbox_preview_is_cut_between_characters() {
        let mut db = TestDb::open(Synchronous::Normal);
        let lab = "lab/tester";
        let preview_of = |db: &mut TestDb, body: &str| {
            db.send(db.message("p", "win/builder", body));
            let list = inbox_of(db, lab, false);
            (list[0].latest_preview.clone(), list[0].latest_truncated)
        };
        // Three bytes, then two-byte characters: the cut falls inside a character.
        let long = format!("ab\0{}", "я".repeat(40_000));
        let (preview, truncated) = preview_of(&mut db, &long);
        assert!(preview.starts_with("ab\0яяя"), "{preview:?}");
        assert_eq!(preview.len(), INBOX_PREVIEW_BYTES - 1);
        assert!(long.starts_with(&preview) && truncated);
        // Four-byte characters, and a text of exactly the limit.
        let (preview, truncated) = preview_of(&mut db, &"🙂".repeat(INBOX_PREVIEW_BYTES));
        assert_eq!(preview, "🙂".repeat(INBOX_PREVIEW_BYTES / 4));
        assert!(truncated);
        let exact = "x".repeat(INBOX_PREVIEW_BYTES);
        assert_eq!(preview_of(&mut db, &exact), (exact.clone(), false));
        let (preview, truncated) = preview_of(&mut db, &format!("{exact}y"));
        assert_eq!((preview, truncated), (exact, true));
        assert_eq!(
            preview_of(&mut db, "short\0\n"),
            ("short\0\n".into(), false)
        );
    }

    /// The inbox only reads the database: it leaves no position behind, so the
    /// first read of a chat after it is still a first read, the database files
    /// stay as they were, and it answers the same on a disk with no room for a
    /// single write. What it keeps for itself is in memory.
    #[test]
    fn inbox_writes_nothing_and_works_on_a_full_disk() {
        let mut db = TestDb::open(Synchronous::Normal);
        let (lab, builder) = ("lab/tester", "win/builder");
        for i in 0..30 {
            db.send(db.message("a", builder, &format!("m{i}")));
        }
        let b1 = db.send(to(db.message("b", builder, "for lab"), lab));
        let positions = |db: &TestDb| {
            (
                db.count("SELECT COUNT(*) FROM cursors"),
                db.count("SELECT COUNT(*) FROM temp.pending_cursors"),
            )
        };
        let _ = db.count("PRAGMA wal_checkpoint(TRUNCATE)");
        let files = |db: &TestDb| {
            let bytes = std::fs::read(db.path()).unwrap();
            (bytes, db.side_file("-wal"))
        };
        let before = files(&db);
        let expected = [("b", 1, 1, b1), ("a", 30, 0, 30)];
        for to_me in [false, true, false] {
            let list = inbox_of(&mut db, lab, to_me);
            assert_eq!(brief(&list), expected[..if to_me { 1 } else { 2 }]);
        }
        assert_eq!(positions(&db), (0, 0));
        assert!(files(&db) == before, "the database files must not change");
        assert_eq!(db.count("SELECT COUNT(*) FROM temp.inbox_counts"), 2);

        fill_to_the_brim(&db, "a");
        let written = positions(&db);
        // Writing really is impossible: otherwise the test checks nothing.
        assert!(ack(&mut db.conn, "b", lab, b1).is_err());
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), expected);
        assert_eq!(brief(&inbox_of(&mut db, lab, true)), expected[..1]);
        assert_eq!(positions(&db), written);
        // The first read of a chat on the full disk keeps its start position
        // in memory; the inbox counts from it like from a written one.
        assert_eq!(db.new_for("a", lab, StartAt::Tail).items.len(), 20);
        assert_eq!(positions(&db), (written.0, 1));
        assert_eq!(
            brief(&inbox_of(&mut db, lab, false)),
            [("b", 1, 1, b1), ("a", 20, 0, 30)]
        );
        // Space is back: the position reaches the disk, the count is the same.
        let _ = db.count("PRAGMA max_page_count = 1073741823");
        assert_eq!(ack(&mut db.conn, "a", lab, 25).ok(), Some(25));
        assert_eq!(
            brief(&inbox_of(&mut db, lab, false)),
            [("b", 1, 1, b1), ("a", 5, 0, 30)]
        );
    }

    /// A waiting caller passes the largest ID it has seen: the chats are gone
    /// through again only when a newer message from another participant is
    /// there (with `to_me`, one addressed to the reader).
    #[test]
    fn inbox_of_a_waiting_caller_looks_only_at_newer_messages() {
        let mut db = TestDb::open(Synchronous::Normal);
        let (lab, builder) = ("lab/tester", "win/builder");
        let look = |db: &mut TestDb, to_me: bool, since: Option<i64>| {
            let q = InboxQuery {
                scope: ChatScope::All,
                reader: lab.into(),
                to_me,
                since,
            };
            let found = inbox(&mut db.conn, &q).expect("the inbox");
            (
                found.chats.iter().map(|c| c.latest_id).collect::<Vec<_>>(),
                found.seen,
            )
        };
        assert_eq!(look(&mut db, false, None), (vec![], 0));
        assert_eq!(look(&mut db, false, Some(0)), (vec![], 0));
        // The reader's own message is no news.
        let own = db.send(db.message("a", lab, "my own"));
        assert_eq!(look(&mut db, false, Some(0)), (vec![], own));
        // A message for somebody else is news, but not with `to_me`.
        let other = db.send(to(db.message("a", builder, "x"), "mac/reviewer"));
        assert_eq!(look(&mut db, true, Some(own)), (vec![], other));
        assert_eq!(look(&mut db, false, Some(own)), (vec![other], other));
        let mine = db.send(to(db.message("b", builder, "y"), lab));
        assert_eq!(look(&mut db, true, Some(other)), (vec![mine], mine));
        // Nothing newer than what was seen: nothing is reported, whatever is unread.
        assert_eq!(look(&mut db, false, Some(mine)), (vec![], mine));
        assert_eq!(look(&mut db, false, None), (vec![mine, other], mine));
    }

    /// The unread summary counted straight from the messages, with nothing
    /// kept from earlier calls: what `inbox` must always agree with.
    fn recounted(db: &TestDb, reader: &str, to_me: bool) -> Vec<(String, i64, i64, i64)> {
        let mut stmt = db
            .conn
            .prepare(
                "SELECT m.chat, COUNT(*), SUM(m.recipient IS ?1), MAX(m.id) FROM messages m
                 LEFT JOIN cursors c ON c.chat = m.chat AND c.reader = ?1
                 LEFT JOIN temp.pending_cursors p ON p.chat = m.chat AND p.reader = ?1
                 WHERE m.sender <> ?1
                   AND m.id > COALESCE(c.acked_id, p.acked_id, 0)
                   AND (m.id > COALESCE(c.start_id, p.start_id, 0) OR m.recipient IS ?1)
                 GROUP BY m.chat",
            )
            .unwrap();
        let mut list: Vec<(String, i64, i64, i64)> = stmt
            .query_map([reader], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        list.retain(|c| !to_me || c.2 > 0);
        list.sort_by(|a, b| (b.2 > 0).cmp(&(a.2 > 0)).then(b.3.cmp(&a.3)));
        list
    }

    /// External review finding: message IDs are shared by all chats, and an
    /// acknowledgement of an ID from another chat that was below the last ID
    /// of this one was taken, moving the cursor past unread messages. Now the
    /// ID must be a message of this chat; an older one of the chat is still
    /// accepted and leaves the cursor where it is.
    #[test]
    fn ack_must_name_a_message_of_the_chat() {
        let mut db = TestDb::open(Synchronous::Normal);
        let (lab, builder) = ("lab/tester", "win/builder");
        let d1 = db.send(db.message("driver", builder, "101"));
        let d2 = db.send(db.message("driver", builder, "102"));
        let w3 = db.send(db.message("review", builder, "103"));
        let d4 = db.send(db.message("driver", builder, "104"));
        let refused = ack(&mut db.conn, "driver", lab, w3).expect_err("a refusal");
        assert_eq!(refused.status, StatusCode::BAD_REQUEST);
        assert_eq!(
            refused.message,
            format!(
                "ack: message {w3} is not in this chat; acknowledge the ID of a message of this chat"
            )
        );
        // The same through a message that acknowledges: nothing is written.
        let mut reply = db.message("driver", lab, "done");
        reply.ack = Some(w3);
        let refused = post(&mut db.conn, reply).err().expect("a refusal");
        assert_eq!(refused.status, StatusCode::BAD_REQUEST);
        assert_eq!(
            db.count("SELECT COUNT(*) FROM messages WHERE chat = 'driver'"),
            3
        );
        assert_eq!(db.count("SELECT COUNT(*) FROM cursors"), 0);
        // Nothing was skipped.
        assert_eq!(
            ids(&db.new_for("driver", lab, StartAt::Start)),
            [d1, d2, d4]
        );
        assert_eq!(
            brief(&inbox_of(&mut db, lab, false)),
            [("driver", 3, 0, d4), ("review", 1, 0, w3)]
        );
        // A message of the chat is taken; an older one again changes nothing.
        assert_eq!(ack(&mut db.conn, "driver", lab, d2).ok(), Some(d2));
        assert_eq!(ack(&mut db.conn, "driver", lab, d1).ok(), Some(d2));
        assert_eq!(ack(&mut db.conn, "driver", lab, d2).ok(), Some(d2));
        assert_eq!(ids(&db.new_for("driver", lab, StartAt::Start)), [d4]);
        // The other errors are as they were.
        let past = ack(&mut db.conn, "driver", lab, d4 + 1).expect_err("a refusal");
        assert_eq!(
            past.message,
            format!(
                "ack: id {} is out of range, the last ID of this chat is {d4}",
                d4 + 1
            )
        );
        let mut first = db.message("empty", lab, "the first one");
        first.ack = Some(d1);
        let empty = post(&mut db.conn, first).err().expect("a refusal");
        assert_eq!(
            empty.message,
            "ack: this chat has no messages yet, nothing to acknowledge"
        );
    }

    /// A message to a name the configuration no longer has is refused, but a
    /// repeat of one saved before the name was removed gets its ID.
    #[test]
    fn repeat_is_recognized_before_the_recipient_check() {
        let mut db = TestDb::open(Synchronous::Normal);
        let keyed = |db: &TestDb, key: &str, body: &str, known: bool| {
            let mut m = to(db.message("c", "win/builder", body), "lab/tester");
            m.idempotency_key = Some(key.into());
            m.recipient_known = known;
            m
        };
        let id = db.send(keyed(&db, "k1", "hello", true));
        let again = keyed(&db, "k1", "hello", false);
        assert!(matches!(
            post(&mut db.conn, again),
            Ok(PostOutcome::Repeat(again)) if again == id
        ));
        let changed = keyed(&db, "k1", "other", false);
        let changed = post(&mut db.conn, changed).err();
        assert_eq!(changed.map(|e| e.status), Some(StatusCode::CONFLICT));
        let new = keyed(&db, "k2", "hello", false);
        let new = post(&mut db.conn, new).err();
        assert_eq!(
            new.map(|e| (e.status, e.message)),
            Some((
                StatusCode::BAD_REQUEST,
                "to: participant 'lab/tester' is not in the server configuration".to_owned()
            ))
        );
        assert_eq!(db.count("SELECT COUNT(*) FROM messages"), 1);
    }

    /// The counts the inbox keeps between calls never change its answer.
    /// Messages, acknowledgements, first reads, deleted chats and inbox calls
    /// come in a mixed order for several readers; after every step the inbox
    /// of every reader is the same as a count made from the messages alone.
    #[test]
    fn inbox_with_kept_counts_agrees_with_a_recount() {
        let mut db = TestDb::open(Synchronous::Normal);
        let people = ["lab/tester", "win/builder", "mac/reviewer", "alice"];
        let chat_names = ["a", "b", "c", "d", "e"];
        // A fixed sequence of numbers: the test runs the same way every time.
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = move |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as usize
        };
        // The IDs of the messages of a chat, and the largest ID of all.
        let ids_of = |db: &TestDb, chat: &str| -> Vec<i64> {
            let mut stmt = db
                .conn
                .prepare("SELECT id FROM messages WHERE chat = ?1 ORDER BY id")
                .unwrap();
            stmt.query_map([chat], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        let largest = |db: &TestDb| db.count("SELECT COALESCE(MAX(id), 0) FROM messages");
        let mut refused = 0;
        let mut listed = 0;
        for step in 0..3000 {
            let (who, chat) = (people[next(4)], chat_names[next(5)]);
            match next(20) {
                // A message, to everybody or to somebody.
                0..=8 => {
                    let mut m = db.message(chat, who, "text");
                    if next(3) == 0 {
                        m.recipient = Some(people[next(4)].into());
                    }
                    db.send(m);
                }
                // A message that acknowledges something on the way, or an
                // acknowledgement alone: of any message of the chat, or now
                // and then of any ID at all. Only a message of the chat is
                // taken; any other ID, one of another chat included, is
                // refused and changes nothing.
                9..=13 => {
                    let here = ids_of(&db, chat);
                    let all = largest(&db);
                    if all > 0 {
                        let id = if here.is_empty() || next(4) == 0 {
                            1 + next(all as usize) as i64
                        } else {
                            here[next(here.len())]
                        };
                        let taken = if next(5) == 0 {
                            let mut m = db.message(chat, who, "reply");
                            m.ack = Some(id);
                            post(&mut db.conn, m).is_ok()
                        } else {
                            ack(&mut db.conn, chat, who, id).is_ok()
                        };
                        assert_eq!(taken, here.contains(&id), "step {step}: ack {id} in {chat}");
                        refused += usize::from(!taken);
                    }
                }
                // A read: for a newcomer it sets the start position.
                14..=15 => {
                    let start_at = [StartAt::Tail, StartAt::Start, StartAt::End][next(3)];
                    let q = NewQuery {
                        chat: chat.into(),
                        reader: who.into(),
                        limit: 50,
                        max_bytes: PAGE_BUDGET,
                        start_at,
                        tail: 3,
                        format: Format::Json,
                        storage: db.storage.clone(),
                    };
                    assert!(fetch_new(&mut db.conn, q).is_ok());
                }
                // The chat is deleted; the next message creates it again.
                16 => {
                    if next(4) == 0 {
                        let _ = delete_chat(&mut db.conn, chat);
                    }
                }
                // Somebody asks for the inbox: the counts of this reader are brought up to date.
                _ => {
                    let _ = inbox_of(&mut db, who, next(2) == 0);
                }
            }
            // Not everybody asks after every step, so the kept counts of the
            // readers fall behind by different amounts.
            for reader in people {
                if next(3) != 0 {
                    continue;
                }
                let to_me = next(2) == 0;
                let found = inbox_of(&mut db, reader, to_me);
                let got: Vec<(String, i64, i64, i64)> = found
                    .iter()
                    .map(|c| (c.chat.clone(), c.unread, c.to_you, c.latest_id))
                    .collect();
                assert_eq!(
                    got,
                    recounted(&db, reader, to_me),
                    "step {step}, {reader}, to_me={to_me}"
                );
                listed += got.len();
            }
        }
        assert!(listed > 3000, "the lists must not be empty: {listed}");
        assert!(refused > 50, "IDs of other chats must be tried: {refused}");
        assert!(db.count("SELECT COUNT(*) FROM temp.inbox_counts") > 10);
        // Chats were deleted on the way, so count the messages ever written.
        assert!(db.count("SELECT seq FROM sqlite_sequence WHERE name = 'messages'") > 1000);
    }

    /// A second call does not read the messages the first one counted: it
    /// takes the count that was kept and adds what is new. The test shows it
    /// by removing counted messages behind the server's back, which nothing
    /// in the server ever does: the count stays.
    #[test]
    fn inbox_does_not_read_counted_messages_again() {
        let mut db = TestDb::open(Synchronous::Normal);
        let (lab, builder) = ("lab/tester", "win/builder");
        for i in 0..30 {
            db.send(db.message("a", builder, &format!("m{i}")));
        }
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), [("a", 30, 0, 30)]);
        db.conn
            .execute(
                "DELETE FROM messages WHERE id BETWEEN 3 AND 20 AND id <> 5",
                [],
            )
            .unwrap();
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), [("a", 30, 0, 30)]);
        // New messages are added to the kept count...
        db.send(db.message("a", lab, "my own"));
        let last = db.send(to(db.message("a", builder, "one more"), lab));
        assert_eq!(brief(&inbox_of(&mut db, lab, true)), [("a", 31, 1, last)]);
        // ...and an acknowledgement near the start takes out of it the
        // messages it covers: of the first five, two are no longer there.
        // (An acknowledgement must name a message that is there: 5 is kept.)
        assert_eq!(ack(&mut db.conn, "a", lab, 5).ok(), Some(5));
        assert_eq!(
            brief(&inbox_of(&mut db, lab, false)),
            [("a", 31 - (5 - 2), 1, last)]
        );
        // An acknowledgement near the end leaves less to count than to take
        // out, so what is left is counted: messages 26 to 30 and the last one.
        assert_eq!(ack(&mut db.conn, "a", lab, 25).ok(), Some(25));
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), [("a", 6, 1, last)]);
        // What is kept is in memory only: a restart counts from the messages.
        db.restart(&no_fault).unwrap();
        assert_eq!(db.count("SELECT COUNT(*) FROM temp.inbox_counts"), 0);
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), [("a", 6, 1, last)]);
        // Acknowledging everything empties the list whatever was kept.
        assert_eq!(ack(&mut db.conn, "a", lab, last).ok(), Some(last));
        assert!(inbox_of(&mut db, lab, false).is_empty());
    }

    /// The reader acknowledges messages that arrived after the last look at
    /// the inbox: they were never counted and must not be counted now, and
    /// what was counted before them is acknowledged too.
    #[test]
    fn inbox_kept_counts_follow_an_acknowledgement_past_them() {
        let mut db = TestDb::open(Synchronous::Normal);
        let (lab, builder) = ("lab/tester", "win/builder");
        for i in 0..3 {
            db.send(db.message("a", builder, &format!("m{i}")));
        }
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), [("a", 3, 0, 3)]);
        let fourth = db.send(db.message("a", builder, "m3"));
        db.send(db.message("a", builder, "m4"));
        db.send(db.message("a", builder, "m5"));
        let fifth = db.send(db.message("a", builder, "m6"));
        assert_eq!(ack(&mut db.conn, "a", lab, fourth).ok(), Some(fourth));
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), [("a", 3, 0, fifth)]);
        assert!(inbox_of(&mut db, lab, true).is_empty());
        assert_eq!(ack(&mut db.conn, "a", lab, fifth - 1).ok(), Some(fifth - 1));
        // The same when the newest messages of all were in a chat that is gone.
        let other = db.send(db.message("b", builder, "in another chat"));
        assert_eq!(inbox_of(&mut db, lab, false).len(), 2);
        assert!(delete_chat(&mut db.conn, "b").is_ok());
        assert_eq!(brief(&inbox_of(&mut db, lab, false)), [("a", 1, 0, fifth)]);
        let sixth = db.send(to(db.message("a", builder, "m5"), lab));
        assert!(sixth > other);
        assert_eq!(ack(&mut db.conn, "a", lab, fifth).ok(), Some(fifth));
        assert_eq!(brief(&inbox_of(&mut db, lab, true)), [("a", 1, 1, sixth)]);
        assert_eq!(ack(&mut db.conn, "a", lab, sixth).ok(), Some(sixth));
        assert!(inbox_of(&mut db, lab, false).is_empty());
    }

    // -----------------------------------------------------------------------
    // Read positions and requests without an answer

    const LAB: &str = "lab/tester";
    const BUILDER: &str = "win/builder";

    fn roster(names: &[(&str, bool)]) -> Vec<(String, bool)> {
        names.iter().map(|(n, o)| ((*n).to_owned(), *o)).collect()
    }

    /// (name, removed, acked_id, state, unread) of every reader.
    fn positions(
        db: &mut TestDb,
        chat: &str,
        names: &[(&str, bool)],
    ) -> Vec<(String, bool, i64, &'static str, i64)> {
        match readers(&mut db.conn, chat, &roster(names)) {
            Ok(list) => list
                .into_iter()
                .map(|r| (r.name, r.removed, r.acked_id, r.state, r.unread))
                .collect(),
            Err(e) => panic!("readers failed: {e:?}"),
        }
    }

    fn row(
        name: &str,
        removed: bool,
        acked: i64,
        state: &'static str,
        unread: i64,
    ) -> (String, bool, i64, &'static str, i64) {
        (name.to_owned(), removed, acked, state, unread)
    }

    #[test]
    fn readers_are_read_behind_or_not_read() {
        let mut db = TestDb::open(Synchronous::Normal);
        let both = [(LAB, true), (BUILDER, false), ("mac/new", false)];
        let first = db.send(db.message("c", BUILDER, "one"));
        let second = db.send(db.message("c", BUILDER, "two"));
        // Nobody has read the chat: a participant without a position counts it whole.
        assert_eq!(
            positions(&mut db, "c", &both),
            [
                row(LAB, false, 0, "not_read", 2),
                row(BUILDER, false, 0, "not_read", 0),
                row("mac/new", false, 0, "not_read", 2),
            ]
        );
        assert_eq!(ids(&db.new_for("c", LAB, StartAt::Tail)), [first, second]);
        assert_eq!(ack(&mut db.conn, "c", LAB, second).ok(), Some(second));
        assert_eq!(
            positions(&mut db, "c", &both)[0],
            row(LAB, false, second, "read", 0)
        );
        let third = db.send(db.message("c", BUILDER, "three"));
        assert_eq!(
            positions(&mut db, "c", &both)[0],
            row(LAB, false, second, "behind", 1)
        );
        // The reader's own later message is not something to read.
        let own = db.send(db.message("c", LAB, "mine"));
        assert_eq!(ack(&mut db.conn, "c", LAB, third).ok(), Some(third));
        assert_eq!(
            positions(&mut db, "c", &both)[0],
            row(LAB, false, third, "read", 0)
        );
        // The other side reads up to the first message: it has the rest to read.
        assert_eq!(ack(&mut db.conn, "c", BUILDER, first).ok(), Some(first));
        assert_eq!(
            positions(&mut db, "c", &both)[1],
            row(BUILDER, false, first, "behind", 1)
        );
        assert_eq!(ack(&mut db.conn, "c", BUILDER, own).ok(), Some(own));
        assert_eq!(
            positions(&mut db, "c", &both)[1],
            row(BUILDER, false, own, "read", 0)
        );
        // The order is the one given; nothing was written to the database.
        let rows = db.count("SELECT COUNT(*) FROM cursors");
        let other = [("mac/new", false), (BUILDER, false), (LAB, true)];
        let names: Vec<String> = positions(&mut db, "c", &other)
            .into_iter()
            .map(|r| r.0)
            .collect();
        assert_eq!(names, ["mac/new", BUILDER, LAB]);
        assert_eq!(db.count("SELECT COUNT(*) FROM cursors"), rows);
        let owners: Vec<bool> = readers(&mut db.conn, "c", &roster(&both))
            .unwrap()
            .iter()
            .map(|r| r.owner)
            .collect();
        assert_eq!(owners, [true, false, false]);
    }

    /// A wait in a chat without messages writes a position of 0. The chat is
    /// not there yet (`404`, like its history); once a message from someone
    /// else comes, the waiter is behind, not `not_read`.
    #[test]
    fn readers_of_an_empty_chat() {
        let mut db = TestDb::open(Synchronous::Normal);
        assert!(db.new_for("e", LAB, StartAt::Tail).is_empty());
        assert_eq!(
            db.count("SELECT COUNT(*) FROM cursors WHERE chat = 'e' AND acked_id = 0"),
            1
        );
        let both = [(LAB, true), (BUILDER, false)];
        let err = readers(&mut db.conn, "e", &roster(&both)).expect_err("no such chat");
        assert_eq!(err.status, StatusCode::NOT_FOUND);
        db.send(db.message("e", BUILDER, "hello"));
        assert_eq!(
            positions(&mut db, "e", &both),
            [
                row(LAB, false, 0, "behind", 1),
                row(BUILDER, false, 0, "not_read", 0)
            ]
        );
    }

    /// Readers no longer in the configuration come after the participants, by
    /// name; a name that is back is a participant again, with its position.
    #[test]
    fn removed_readers_come_last() {
        let mut db = TestDb::open(Synchronous::Normal);
        let id = db.send(db.message("c", BUILDER, "one"));
        for reader in ["zz/gone", "aa/gone", LAB] {
            assert_eq!(ack(&mut db.conn, "c", reader, id).ok(), Some(id));
        }
        let later = db.send(db.message("c", BUILDER, "two"));
        assert_eq!(
            positions(&mut db, "c", &[(BUILDER, false)]),
            [
                row(BUILDER, false, 0, "not_read", 0),
                row("aa/gone", true, id, "behind", 1),
                row(LAB, true, id, "behind", 1),
                row("zz/gone", true, id, "behind", 1),
            ]
        );
        // Removed readers are never owners, whatever they were.
        let list = readers(&mut db.conn, "c", &roster(&[(BUILDER, false)])).unwrap();
        assert!(list.iter().all(|r| !r.owner));
        // Back under the same name: a participant with the position it had.
        assert_eq!(ack(&mut db.conn, "c", LAB, later).ok(), Some(later));
        assert_eq!(
            positions(&mut db, "c", &[(LAB, true), (BUILDER, false)])[..3],
            [
                row(LAB, false, later, "read", 0),
                row(BUILDER, false, 0, "not_read", 0),
                row("aa/gone", true, id, "behind", 1),
            ]
        );
    }

    /// A chat deleted and made again starts with no positions: nobody has read
    /// the new one.
    #[test]
    fn readers_of_a_chat_made_again() {
        let mut db = TestDb::open(Synchronous::Normal);
        let id = db.send(db.message("c", BUILDER, "one"));
        assert_eq!(ack(&mut db.conn, "c", LAB, id).ok(), Some(id));
        assert_eq!(ack(&mut db.conn, "c", "old/one", id).ok(), Some(id));
        let both = [(LAB, true), (BUILDER, false)];
        assert_eq!(
            positions(&mut db, "c", &both)[0],
            row(LAB, false, id, "read", 0)
        );
        assert!(delete_chat(&mut db.conn, "c").is_ok());
        let err = readers(&mut db.conn, "c", &roster(&both)).expect_err("deleted");
        assert_eq!(err.status, StatusCode::NOT_FOUND);
        let again = db.send(db.message("c", BUILDER, "again"));
        assert!(again > id);
        assert_eq!(
            positions(&mut db, "c", &both),
            [
                row(LAB, false, 0, "not_read", 1),
                row(BUILDER, false, 0, "not_read", 0)
            ]
        );
    }

    /// A start position kept in memory on a full disk counts like a written
    /// one, and reading the positions writes nothing, so it works while the
    /// disk is full.
    #[test]
    fn readers_on_a_full_disk() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..30 {
            db.send(db.message("a", BUILDER, &format!("m{i}")));
        }
        fill_to_the_brim(&db, "a");
        assert_eq!(db.new_for("a", LAB, StartAt::Tail).items.len(), 20);
        assert_eq!(db.count("SELECT COUNT(*) FROM temp.pending_cursors"), 1);
        let pages = db.count("PRAGMA page_count");
        let both = [(LAB, true), (BUILDER, false)];
        let list = positions(&mut db, "a", &both);
        assert_eq!(list[0], row(LAB, false, 10, "behind", 20));
        assert_eq!(list[1], row(BUILDER, false, 0, "not_read", 0));
        // The fillers have positions too: they are removed readers here.
        assert!(list[2..].iter().all(|r| r.1 && r.0.starts_with("filler/")));
        assert_eq!(db.count("PRAGMA page_count"), pages);
    }

    fn request_to(db: &TestDb, chat: &str, from: &str, to: Option<&str>, body: &str) -> NewMessage {
        let mut m = db.message(chat, from, body);
        m.kind = "request".into();
        m.recipient = to.map(str::to_owned);
        m
    }

    fn reply(db: &TestDb, chat: &str, from: &str, to: Option<i64>) -> NewMessage {
        let mut m = db.message(chat, from, "reply");
        m.reply_to = to;
        m
    }

    fn open_ids(db: &mut TestDb, q: RequestsQuery) -> (Vec<i64>, bool) {
        let (list, more) = requests(&mut db.conn, &q).unwrap();
        (list.iter().map(|r| r.id).collect(), more)
    }

    fn all_requests() -> RequestsQuery {
        RequestsQuery {
            scope: ChatScope::All,
            chat: None,
            to: None,
            from: None,
            before: None,
            limit: MAX_REQUESTS,
        }
    }

    /// What counts as an answer: a reply with `reply_to` from someone other
    /// than the sender; for a request to a participant, from that participant.
    #[test]
    fn requests_without_an_answer() {
        let mut db = TestDb::open(Synchronous::Normal);
        let third = "mac/new";
        // To everyone, answered by anyone else.
        let everyone = db.send(request_to(&db, "a", LAB, None, "anyone?"));
        // To everyone, answered by nobody but its sender.
        let only_self = db.send(request_to(&db, "a", LAB, None, "me?"));
        db.send(reply(&db, "a", LAB, Some(only_self)));
        // To BUILDER, answered by it.
        let answered = db.send(request_to(&db, "a", LAB, Some(BUILDER), "you?"));
        // To BUILDER, answered by a third participant only.
        let by_third = db.send(request_to(&db, "a", LAB, Some(BUILDER), "you, really?"));
        db.send(reply(&db, "a", third, Some(by_third)));
        // To BUILDER, answered without `reply_to`.
        let loose = db.send(request_to(&db, "a", LAB, Some(BUILDER), "hello?"));
        db.send(reply(&db, "a", BUILDER, None));
        // A plain message with a reply is not a request.
        let plain = db.send(db.message("a", LAB, "not a request"));
        db.send(reply(&db, "a", BUILDER, Some(plain)));
        db.send(reply(&db, "a", third, Some(everyone)));
        db.send(reply(&db, "a", BUILDER, Some(answered)));
        assert_eq!(
            open_ids(&mut db, all_requests()),
            (vec![loose, by_third, only_self], false)
        );
        // Answered by the addressee now: gone.
        db.send(reply(&db, "a", BUILDER, Some(by_third)));
        assert_eq!(
            open_ids(&mut db, all_requests()),
            (vec![loose, only_self], false)
        );
    }

    #[test]
    fn requests_have_their_fields() {
        let mut db = TestDb::open(Synchronous::Normal);
        let long = "й".repeat(150);
        let to_all = db.send(request_to(&db, "a", LAB, None, "short"));
        let to_one = db.send(request_to(&db, "b", BUILDER, Some(LAB), &long));
        let (list, more) = requests(&mut db.conn, &all_requests()).unwrap();
        assert!(!more);
        assert_eq!(list.len(), 2);
        let (b, a) = (&list[0], &list[1]);
        assert_eq!(
            (b.id, b.chat.as_str(), b.from.as_str()),
            (to_one, "b", BUILDER)
        );
        assert_eq!(b.to.as_deref(), Some(LAB));
        assert_eq!(b.preview, "й".repeat(100));
        assert!(b.truncated);
        assert_eq!(b.read_by_addressee, Some(false));
        assert_eq!(
            (a.id, a.chat.as_str(), a.to.as_deref()),
            (to_all, "a", None)
        );
        assert_eq!((a.preview.as_str(), a.truncated), ("short", false));
        assert_eq!(a.read_by_addressee, None);
        assert!(a.ts.ends_with('Z'), "{}", a.ts);
        // Read by the addressee: its position reached the request.
        let later = db.send(db.message("b", BUILDER, "later"));
        assert_eq!(ack(&mut db.conn, "b", LAB, later).ok(), Some(later));
        let (list, _) = requests(&mut db.conn, &all_requests()).unwrap();
        assert_eq!(list[0].read_by_addressee, Some(true));
    }

    #[test]
    fn requests_by_filter_and_page() {
        let mut db = TestDb::open(Synchronous::Normal);
        let mut made = Vec::new();
        for i in 0..60 {
            let (chat, from, to) = match i % 3 {
                0 => ("a", LAB, Some(BUILDER)),
                1 => ("b", BUILDER, Some(LAB)),
                _ => ("a", BUILDER, None),
            };
            made.push((
                db.send(request_to(&db, chat, from, to, "r")),
                chat,
                from,
                to,
            ));
        }
        let newest: Vec<i64> = made.iter().rev().map(|m| m.0).collect();
        let (first, more) = open_ids(&mut db, all_requests());
        assert_eq!((first.as_slice(), more), (&newest[..50], true));
        let (rest, more) = open_ids(
            &mut db,
            RequestsQuery {
                before: Some(*first.last().unwrap()),
                ..all_requests()
            },
        );
        assert_eq!((rest.as_slice(), more), (&newest[50..], false));
        type Made<'a> = (i64, &'a str, &'a str, Option<&'a str>);
        let pick = |f: &dyn Fn(&Made) -> bool| -> Vec<i64> {
            made.iter().rev().filter(|m| f(m)).map(|m| m.0).collect()
        };
        let q = RequestsQuery {
            chat: Some("a".into()),
            ..all_requests()
        };
        assert_eq!(open_ids(&mut db, q).0, pick(&|m| m.1 == "a"));
        let q = RequestsQuery {
            to: Some(LAB.into()),
            ..all_requests()
        };
        assert_eq!(open_ids(&mut db, q).0, pick(&|m| m.3 == Some(LAB)));
        let q = RequestsQuery {
            from: Some(BUILDER.into()),
            chat: Some("a".into()),
            limit: 5,
            ..all_requests()
        };
        let (got, more) = open_ids(&mut db, q);
        assert_eq!(got, pick(&|m| m.2 == BUILDER && m.1 == "a")[..5]);
        assert!(more);
        let q = RequestsQuery {
            from: Some("no/such".into()),
            ..all_requests()
        };
        assert_eq!(open_ids(&mut db, q), (vec![], false));
    }

    /// A position kept in memory on a full disk counts for `read_by_addressee`
    /// like a written one, and listing the requests writes nothing.
    #[test]
    fn requests_on_a_full_disk() {
        let mut db = TestDb::open(Synchronous::Normal);
        let asked = db.send(request_to(&db, "a", BUILDER, Some(LAB), "please"));
        for i in 0..30 {
            db.send(db.message("a", BUILDER, &format!("m{i}")));
        }
        fill_to_the_brim(&db, "a");
        let read = |db: &mut TestDb| {
            requests(&mut db.conn, &all_requests()).unwrap().0[0].read_by_addressee
        };
        assert_eq!(read(&mut db), Some(false));
        // A first read from the end passes the request by: its position is beyond it.
        assert!(db.new_for("a", LAB, StartAt::End).is_empty());
        assert_eq!(db.count("SELECT COUNT(*) FROM temp.pending_cursors"), 1);
        let pages = db.count("PRAGMA page_count");
        assert_eq!(read(&mut db), Some(true));
        assert_eq!(open_ids(&mut db, all_requests()), (vec![asked], false));
        assert_eq!(db.count("PRAGMA page_count"), pages);
    }

    /// The indexes of requests and replies come with an upgrade that the
    /// server can do without: a database from an earlier version starts on a
    /// full disk without them, the queries work, and they are made once there
    /// is room.
    #[test]
    fn lookup_indexes_wait_for_room() {
        let mut db = TestDb::open(Synchronous::Normal);
        let open = db.send(request_to(&db, "c", LAB, Some(BUILDER), "open"));
        let done = db.send(request_to(&db, "c", LAB, Some(BUILDER), "done"));
        db.send(reply(&db, "c", BUILDER, Some(done)));
        let indexes = |db: &TestDb| {
            db.count(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE name IN ('messages_requests', 'messages_replies')",
            )
        };
        assert_eq!(indexes(&db), 2);
        db.conn
            .execute_batch(
                "DROP INDEX messages_requests;
                 DROP INDEX messages_replies;
                 VACUUM;",
            )
            .unwrap();
        let no_growth = |conn: &Connection, _: Access| {
            let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
            conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
        };
        assert_eq!(db.restart(&no_growth), Ok(true), "starts, with work left");
        assert_eq!(indexes(&db), 0);
        assert_eq!(open_ids(&mut db, all_requests()), (vec![open], false));
        assert!(!finish_startup(&mut db.conn), "still no room");
        assert_eq!(indexes(&db), 0);
        let _ = db.count("PRAGMA max_page_count = 1073741823");
        assert!(finish_startup(&mut db.conn));
        assert_eq!(indexes(&db), 2);
        assert_eq!(open_ids(&mut db, all_requests()), (vec![open], false));
        // A start with the indexes in place writes nothing for them.
        assert_eq!(db.restart(&no_growth), Ok(false));
    }

    fn status(state: &str, description: &str, updated_at: i64) -> Status {
        Status {
            state: state.into(),
            description: description.into(),
            updated_at,
        }
    }

    /// The statuses as `statuses` holds them on disk.
    fn statuses_on_disk(db: &TestDb) -> Vec<(String, String)> {
        let mut st = db
            .conn
            .prepare("SELECT name, state FROM main.statuses ORDER BY name")
            .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn names_of(found: Vec<(String, Status)>) -> Vec<String> {
        found.into_iter().map(|(name, _)| name).collect()
    }

    /// A database of the previous version has no table of statuses. It gets
    /// one at the next start, and an older server still finds the schema it
    /// knows: the change is one new table and nothing else.
    #[test]
    fn older_database_gets_the_table_of_statuses() {
        let mut db = TestDb::open(Synchronous::Normal);
        let a = db.send(db.message("c", "win/builder", "one"));
        assert!(ack(&mut db.conn, "c", "lab/tester", a).is_ok());
        db.conn.execute_batch("DROP TABLE statuses;").unwrap();
        assert_eq!(
            schema_is_current(&db.conn),
            Ok(true),
            "as the previous version made it"
        );
        assert_eq!(
            stored_statuses(&db.conn),
            Ok(vec![]),
            "nothing to load, no error"
        );

        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_eq!(has_statuses_table(&db.conn), Ok(true));
        assert_eq!(schema_is_current(&db.conn), Ok(true));
        assert!(save_status(
            &mut db.conn,
            LAB,
            Some(&status("working", "on it", 7))
        ));
        assert_eq!(db.history_len("c"), 1);
        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_eq!(
            stored_statuses(&db.conn),
            Ok(vec![(LAB.to_owned(), status("working", "on it", 7))])
        );
        // What the previous version reads at its start is all still there.
        let objects = db.count(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE name IN ('messages', 'messages_chat_id', 'messages_idempotency', 'cursors', 'chats')",
        );
        assert_eq!(objects, 5);
    }

    /// A database of the previous version that starts on a full disk starts
    /// without the table of statuses. Statuses are kept in memory meanwhile,
    /// and are written once the table could be made.
    #[test]
    fn statuses_wait_for_the_table_on_a_full_disk() {
        let mut db = TestDb::open(Synchronous::Normal);
        db.send(db.message("c", "win/builder", "one"));
        db.conn
            .execute_batch("DROP TABLE statuses; VACUUM;")
            .unwrap();
        let no_growth = |conn: &Connection, _: Access| {
            let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
            conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
        };
        assert_eq!(db.restart(&no_growth), Ok(true), "starts, with work left");
        assert_eq!(has_statuses_table(&db.conn), Ok(false));
        assert!(!save_status(
            &mut db.conn,
            LAB,
            Some(&status("blocked", "no room", 1))
        ));
        assert!(!save_status(
            &mut db.conn,
            BUILDER,
            Some(&status("idle", "", 2))
        ));
        assert!(!forget_statuses_of(&mut db.conn, &[BUILDER.to_owned()]));
        assert_eq!(
            stored_statuses(&db.conn),
            Ok(vec![(LAB.to_owned(), status("blocked", "no room", 1))]),
            "what is kept in memory counts"
        );
        assert!(!finish_startup(&mut db.conn), "still no room");
        assert!(!flush_statuses(&mut db.conn));

        // Review of PR 15, finding 2: with room again, the flush itself
        // creates the table; it does not wait for the start-up upkeep.
        let _ = db.count("PRAGMA max_page_count = 1073741823");
        assert!(flush_statuses(&mut db.conn));
        assert_eq!(has_statuses_table(&db.conn), Ok(true));
        assert_eq!(
            statuses_on_disk(&db),
            [(LAB.to_owned(), "blocked".to_owned())]
        );
        assert!(finish_startup(&mut db.conn));
        assert_eq!(db.count("SELECT COUNT(*) FROM temp.pending_statuses"), 0);
        assert_eq!(db.restart(&no_growth), Ok(false), "nothing is left to do");
        assert_eq!(names_of(stored_statuses(&db.conn).unwrap()), [LAB]);
    }

    /// Review of PR 15, findings 1 and 2: the upkeep postponed by a start on a
    /// full disk, and the statuses kept in memory meanwhile, are retried by the
    /// database thread on its own, without any request, and the table of
    /// statuses is made once room appears.
    #[tokio::test]
    async fn the_database_thread_retries_without_requests() {
        let mut db = TestDb::open(Synchronous::Normal);
        db.send(db.message("c", BUILDER, "one"));
        db.conn
            .execute_batch(
                "DROP TABLE statuses;
                 CREATE TABLE spare (x);
                 INSERT INTO spare VALUES (zeroblob(65536));
                 VACUUM;",
            )
            .unwrap();
        let path = db.path();
        let closed = std::mem::replace(&mut db.conn, Connection::open_in_memory().unwrap());
        closed.close().unwrap();
        let no_growth = |conn: &Connection, _: Access| {
            let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
            conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
        };
        let retry = std::time::Duration::from_millis(100);
        let (server, thread) = Db::start(&path, Synchronous::Normal, &no_growth, retry).unwrap();
        let saved = server
            .call(|conn| {
                Ok(save_status(
                    conn,
                    LAB,
                    Some(&status("blocked", "no room", 1)),
                ))
            })
            .await
            .unwrap();
        assert!(!saved, "no room for the table");
        let other = Connection::open(&path).unwrap();
        other
            .busy_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let stored = |other: &Connection| -> Option<String> {
            other
                .query_row("SELECT state FROM statuses WHERE name = ?1", [LAB], |r| {
                    r.get(0)
                })
                .ok()
        };
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(stored(&other), None);
        // Room inside the file, made by another program: no request reaches the server.
        other.execute_batch("DROP TABLE spare;").unwrap();
        let mut found = None;
        for _ in 0..50 {
            found = stored(&other);
            if found.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert_eq!(found.as_deref(), Some("blocked"));
        drop(server);
        thread.join().unwrap();
    }

    /// On a full disk a status and the delete of one wait in memory, the
    /// latest change of each participant winning, and all of them are written
    /// together once there is room. A restart before that loses them.
    #[test]
    fn status_changes_wait_in_memory_on_a_full_disk() {
        let mut db = TestDb::open(Synchronous::Normal);
        assert!(save_status(
            &mut db.conn,
            LAB,
            Some(&status("working", "a", 1))
        ));
        assert!(save_status(
            &mut db.conn,
            BUILDER,
            Some(&status("idle", "b", 1))
        ));
        // No page is free: the next status needs a new one.
        let pages = db.count("PRAGMA page_count");
        let _ = db.count(&format!("PRAGMA max_page_count = {pages}"));
        for i in 0.. {
            let filled = db.conn.execute(
                "INSERT INTO statuses (name, state, description, updated_at) VALUES (?1, 'idle', '', 0)",
                [format!("filler/{i:06}")],
            );
            match filled {
                Ok(_) => {}
                Err(e) if is_disk_full(&e) => break,
                Err(e) => panic!("{e}"),
            }
        }
        let fillers = db.count("SELECT COUNT(*) FROM statuses WHERE name LIKE 'filler/%'");
        // Longer than what a delete frees: they do not fit even then.
        let long = "d".repeat(400);
        assert!(!save_status(
            &mut db.conn,
            "mac/new",
            Some(&status("blocked", &long, 2))
        ));
        assert!(!forget_statuses_of(&mut db.conn, &[LAB.to_owned()]));
        assert!(!save_status(
            &mut db.conn,
            BUILDER,
            Some(&status("working", &long, 3))
        ));
        // Removed and added again: the delete replaces what was waiting.
        assert!(!forget_statuses_of(&mut db.conn, &["mac/new".to_owned()]));
        let shown = |db: &TestDb| -> Vec<(String, Status)> {
            stored_statuses(&db.conn)
                .unwrap()
                .into_iter()
                .filter(|(name, _)| !name.starts_with("filler/"))
                .collect()
        };
        assert_eq!(
            shown(&db),
            [(BUILDER.to_owned(), status("working", &long, 3))]
        );
        assert_eq!(
            statuses_on_disk(&db)
                .into_iter()
                .filter(|(name, _)| !name.starts_with("filler/"))
                .collect::<Vec<_>>(),
            [
                (LAB.to_owned(), "working".to_owned()),
                (BUILDER.to_owned(), "idle".to_owned())
            ]
        );
        assert_eq!(db.count("SELECT COUNT(*) FROM temp.pending_statuses"), 3);

        let _ = db.count("PRAGMA max_page_count = 1073741823");
        assert!(flush_statuses(&mut db.conn));
        assert_eq!(db.count("SELECT COUNT(*) FROM temp.pending_statuses"), 0);
        let _ = db
            .conn
            .execute("DELETE FROM statuses WHERE name LIKE 'filler/%'", []);
        assert!(fillers > 0);
        assert_eq!(
            statuses_on_disk(&db),
            [(BUILDER.to_owned(), "working".to_owned())]
        );
        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_eq!(
            shown(&db),
            [(BUILDER.to_owned(), status("working", &long, 3))]
        );

        // A change kept in memory does not outlive a restart.
        let pages = db.count("PRAGMA page_count");
        let _ = db.count(&format!("PRAGMA max_page_count = {pages}"));
        let mut lost = false;
        for i in 0..10_000 {
            if !save_status(
                &mut db.conn,
                &format!("mac/{i:05}"),
                Some(&status("idle", "", 4)),
            ) {
                lost = true;
                break;
            }
        }
        assert!(lost, "the disk filled up");
        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_eq!(db.count("SELECT COUNT(*) FROM temp.pending_statuses"), 0);
        assert!(stored_statuses(&db.conn).unwrap().len() < 10_000);
    }

    /// The requests and their replies are looked up through the indexes, not
    /// by reading every message.
    /// The query plan of a statement of requests, one step a line.
    fn plan_of(db: &TestDb, sql: &str) -> String {
        plan_for(db, sql, None)
    }

    fn plan_for(db: &TestDb, sql: &str, chat: Option<&str>) -> String {
        let mut st = db
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let rows = st
            .query_map(
                params![
                    chat,
                    None::<String>,
                    None::<String>,
                    51,
                    100,
                    204,
                    None::<String>,
                    0
                ],
                |r| r.get::<_, String>(3),
            )
            .unwrap();
        rows.map(Result::unwrap).collect::<Vec<_>>().join("\n")
    }

    /// A caller who may use some chats gets full pages of them: what is
    /// elsewhere takes no place on a page, and does not show in `has_more`.
    #[test]
    fn lists_of_a_scope_are_full_pages() {
        let mut db = TestDb::open(Synchronous::Normal);
        let scope = || ChatScope::Only(vec!["open".into(), "open-*".into()]);
        let mut open = Vec::new();
        for i in 0..6 {
            let chat = if i % 2 == 0 { "open" } else { "open-docs" };
            open.push(db.send(request_to(&db, chat, LAB, None, "find me")));
            for chat in ["closed", "opener", "a-open"] {
                db.send(request_to(&db, chat, LAB, None, "find me"));
            }
        }
        open.reverse();
        for index in [true, false] {
            if !index {
                db.conn
                    .execute_batch("DROP INDEX messages_replies")
                    .unwrap();
            }
            let mut page = |limit, before| {
                let q = RequestsQuery {
                    scope: scope(),
                    limit,
                    before,
                    ..all_requests()
                };
                let (rows, more) = requests(&mut db.conn, &q).ok().unwrap();
                (rows.iter().map(|r| r.id).collect::<Vec<_>>(), more)
            };
            assert_eq!(page(4, None), (open[..4].to_vec(), true));
            assert_eq!(page(4, Some(open[3])), (open[4..].to_vec(), false));
            assert_eq!(page(6, None), (open.clone(), false));
        }
        let mut page = |limit, before, budget| {
            let q = SearchQuery {
                scope: scope(),
                limit,
                before,
                budget,
                ..find("find me")
            };
            let p = search(&mut db.conn, &q).ok().unwrap();
            let ids: Vec<_> = p.results.iter().map(|r| r.id).collect();
            (ids, p.has_more, p.next_before)
        };
        assert_eq!(
            page(4, None, SEARCH_BUDGET),
            (open[..4].to_vec(), true, Some(open[3]))
        );
        assert_eq!(
            page(4, Some(open[3]), SEARCH_BUDGET),
            (open[4..].to_vec(), false, None)
        );
        // A small budget: the pages together still have every message once.
        let (mut all, mut before) = (Vec::new(), None);
        loop {
            let (ids, more, next) = page(50, before, 3 * SEARCH_ROW_COST);
            all.extend(ids);
            assert_eq!(more, next.is_some());
            before = next;
            if !more {
                break;
            }
        }
        assert_eq!(all, open);
        // A scope without a chat in it.
        let q = SearchQuery {
            scope: ChatScope::Only(vec!["none".into()]),
            ..find("find me")
        };
        let p = search(&mut db.conn, &q).ok().unwrap();
        assert!(p.results.is_empty() && !p.has_more);
    }

    /// The text of a message outside the scope is not read: it costs a search
    /// no more than a message the other filters leave out.
    #[test]
    fn a_search_does_not_read_texts_outside_the_scope() {
        let mut db = TestDb::open(Synchronous::Normal);
        let wanted = db.send(db.message("open", LAB, "needle"));
        for _ in 0..5 {
            db.send(db.message("closed", LAB, &"needle ".repeat(1000)));
        }
        let mut find_in = |scope| {
            let q = SearchQuery {
                scope,
                budget: 6 * SEARCH_ROW_COST + 100,
                ..find("needle")
            };
            let p = search(&mut db.conn, &q).ok().unwrap();
            (
                p.results.iter().map(|r| r.id).collect::<Vec<_>>(),
                p.has_more,
            )
        };
        assert_eq!(
            find_in(ChatScope::Only(vec!["open".into()])),
            (vec![wanted], false)
        );
        let (all, more) = find_in(ChatScope::All);
        assert!(!all.contains(&wanted) && more);
    }

    /// `n` messages in one go, in the database and in the list of chats.
    fn fill_chat(db: &TestDb, chat: &str, n: i64, body: &str) {
        db.conn
            .execute(
                "WITH RECURSIVE i(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM i WHERE n < ?2)
                 INSERT INTO messages (chat, sender, kind, body, size, ts)
                 SELECT ?1, 'win/builder', 'message', ?3, length(?3), '2026-12-22T00:00:00Z' FROM i",
                params![chat, n, body],
            )
            .unwrap();
        db.conn.execute("DELETE FROM chats", []).unwrap();
        db.conn
            .execute(
                "INSERT INTO chats (chat, last_id, last_ts, messages)
                 SELECT chat, max(id), max(ts), count(*) FROM messages GROUP BY chat",
                [],
            )
            .unwrap();
    }

    fn only(chats: &[&str]) -> ChatScope {
        ChatScope::Only(chats.iter().map(|c| c.to_string()).collect())
    }

    /// More messages outside the scope than one call may look at: they do not
    /// show, not even as an empty page that has more.
    #[test]
    fn messages_outside_the_scope_cost_a_search_nothing() {
        let mut db = TestDb::open(Synchronous::Normal);
        let wanted = db.send(db.message("mine", LAB, "needle"));
        let outside = (SEARCH_BUDGET / SEARCH_ROW_COST) as i64 + 1;
        fill_chat(&db, "other", outside, "needle");
        let scoped = |chats: &[&str]| SearchQuery {
            scope: only(chats),
            ..find("needle")
        };
        assert_eq!(
            found(&mut db, &scoped(&["mine"])),
            (vec![wanted], false, None)
        );
        assert_eq!(
            found(&mut db, &scoped(&["min*"])),
            (vec![wanted], false, None)
        );
        let in_chat = SearchQuery {
            chat: Some("mine".into()),
            ..scoped(&["mine"])
        };
        assert_eq!(found(&mut db, &in_chat), (vec![wanted], false, None));
        // No chat at all, and no message with the text.
        assert_eq!(
            found(&mut db, &scoped(&["none", "no-*"])),
            (vec![], false, None)
        );
        let nothing = SearchQuery {
            text: "pin".into(),
            ..scoped(&["mine"])
        };
        assert_eq!(found(&mut db, &nothing), (vec![], false, None));
        // A chat outside the scope is refused before; asked for all the same,
        // it has nothing.
        let elsewhere = SearchQuery {
            chat: Some("other".into()),
            ..scoped(&["mine"])
        };
        assert_eq!(found(&mut db, &elsewhere), (vec![], false, None));
    }

    /// Every page of a search in a scope is the page of a database that has
    /// only the chats of the scope: the same results, `has_more` and
    /// `next_before`, whatever the filters, the limit and the budget.
    #[test]
    fn a_scope_searches_as_if_nothing_else_were_there() {
        let mut db = TestDb::open(Synchronous::Normal);
        let mut state = 1u64;
        let mut pick = move |n: u64| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) % n
        };
        let chats = [
            "driver", "driver-a", "driver-b", "drive", "drivers", "z", "a",
        ];
        for i in 0..400 {
            let chat = chats[pick(chats.len() as u64) as usize];
            let inside = chat.starts_with("driver-") || chat == "a";
            let mut body = format!("m{i} ");
            if pick(3) == 0 {
                body.push_str("Needle ");
            }
            // Outside the scope the texts are large.
            body.push_str(&"x".repeat(if inside { pick(900) } else { 5000 } as usize));
            let mut m = db.message(chat, if pick(2) == 0 { LAB } else { BUILDER }, &body);
            m.kind = if pick(3) == 0 { "result" } else { "message" }.into();
            m.recipient = (pick(3) == 0).then(|| "lab/tester".into());
            db.send(m);
        }
        let mut alone = TestDb::open(Synchronous::Normal);
        alone
            .conn
            .execute("ATTACH ?1 AS whole", [db.path().to_str().unwrap()])
            .unwrap();
        alone
            .conn
            .execute_batch(
                "INSERT INTO messages SELECT * FROM whole.messages
                     WHERE chat LIKE 'driver-%' OR chat = 'a';
                 INSERT INTO chats SELECT * FROM whole.chats
                     WHERE chat LIKE 'driver-%' OR chat = 'a';",
            )
            .unwrap();
        let every: Vec<i64> = {
            let q = "SELECT id FROM messages WHERE body LIKE '%needle%' ORDER BY id DESC";
            let mut st = alone.conn.prepare(q).unwrap();
            let ids = st.query_map([], |r| r.get(0)).unwrap();
            ids.map(Result::unwrap).collect()
        };
        assert!(every.len() > 30, "{}", every.len());
        let some = |s: &str| Some(s.to_owned());
        for (chat, from, to, kind) in [
            (None, None, None, None),
            (some("driver-a"), None, None, None),
            (None, some(LAB), None, None),
            (None, None, some("lab/tester"), None),
            (None, None, None, some("result")),
            (
                some("a"),
                some(BUILDER),
                some("lab/tester"),
                some("message"),
            ),
        ] {
            for limit in [1, 7, MAX_SEARCH_RESULTS] {
                for budget in [1, 3 * SEARCH_ROW_COST, 5000, SEARCH_BUDGET] {
                    let query = |scope, before| SearchQuery {
                        scope,
                        chat: chat.clone(),
                        from: from.clone(),
                        to: to.clone(),
                        kind: kind.clone(),
                        before,
                        limit,
                        budget,
                        ..find("needle")
                    };
                    let (mut before, mut seen) = (None, Vec::new());
                    loop {
                        let scoped = query(only(&["driver-*", "a", "nowhere"]), before);
                        let page = search(&mut db.conn, &scoped).unwrap();
                        let expected =
                            search(&mut alone.conn, &query(ChatScope::All, before)).unwrap();
                        assert_eq!(
                            page, expected,
                            "{chat:?} {from:?} {limit} {budget} {before:?}"
                        );
                        seen.extend(page.results.iter().map(|h| h.id));
                        before = page.next_before;
                        if !page.has_more {
                            break;
                        }
                    }
                    if (&chat, &from, &to, &kind) == (&None, &None, &None, &None) {
                        assert_eq!(seen, every, "each once, newest first");
                    }
                }
            }
        }
    }

    #[test]
    fn requests_use_the_indexes() {
        let db = TestDb::open(Synchronous::Normal);
        let plan = |chat: Option<&str>| plan_for(&db, REQUESTS_SQL, chat);
        for chat in [None, Some("a")] {
            let plan = plan(chat);
            assert!(
                plan.contains("SEARCH m USING INDEX messages_requests"),
                "{plan}"
            );
            assert!(
                plan.contains("SEARCH r USING INDEX messages_replies"),
                "{plan}"
            );
            // The list of allowed chats is gone through once, not per request.
            assert!(plan.contains("SCAN json_each"), "{plan}");
            assert!(!plan.contains("CORRELATED LIST"), "{plan}");
            assert_eq!(plan.matches("SCAN").count(), 1, "{plan}");
            // The newest come first as the index gives them: a full page
            // ends the call, nothing is sorted.
            assert!(!plan.contains("TEMP B-TREE"), "{plan}");
        }
    }

    /// A database without the indexes of requests and replies (an earlier
    /// version started on a full disk) gives the same requests, and finding
    /// them reads each message a bounded number of times: the replies are not
    /// looked up again for every request.
    #[test]
    fn requests_without_the_indexes() {
        let mut db = TestDb::open(Synchronous::Normal);
        let third = "mac/new";
        // Every kind of reply in two chats: from the addressee, from a third
        // participant, from the sender, without `reply_to`, none.
        for i in 0..200 {
            let chat = if i % 2 == 0 { "a" } else { "b" };
            let to = match i % 3 {
                0 => None,
                1 => Some(BUILDER),
                _ => Some(LAB),
            };
            let id = db.send(request_to(&db, chat, LAB, to, &format!("r{i}")));
            match i % 5 {
                0 => {}
                1 => drop(db.send(reply(&db, chat, BUILDER, Some(id)))),
                2 => drop(db.send(reply(&db, chat, third, Some(id)))),
                3 => drop(db.send(reply(&db, chat, LAB, Some(id)))),
                _ => drop(db.send(reply(&db, chat, BUILDER, None))),
            }
        }
        let queries = || {
            let mut all = vec![all_requests()];
            for limit in [1, 7, 50] {
                all.push(RequestsQuery {
                    limit,
                    before: Some(300),
                    ..all_requests()
                });
            }
            all.push(RequestsQuery {
                chat: Some("b".into()),
                ..all_requests()
            });
            all.push(RequestsQuery {
                to: Some(BUILDER.into()),
                ..all_requests()
            });
            all.push(RequestsQuery {
                from: Some(BUILDER.into()),
                ..all_requests()
            });
            all
        };
        let answers = |db: &mut TestDb| -> Vec<(Vec<OpenRequest>, bool)> {
            let mut out = Vec::new();
            let mut q = queries();
            // Every page of the whole list, too.
            q.extend((0..10).map(|_| all_requests()));
            let mut before = None;
            for (n, mut q) in q.into_iter().enumerate() {
                if n >= 7 {
                    q.before = before;
                }
                let page = requests(&mut db.conn, &q).unwrap();
                if n >= 7 {
                    before = page.0.last().map(|r| r.id);
                }
                out.push(page);
            }
            out
        };
        let with = answers(&mut db);
        assert!(
            with[0].0.len() == 50 && with[0].1,
            "enough open requests to page through"
        );
        assert_eq!(requests_sql(&db.conn), Ok(REQUESTS_SQL));
        db.conn
            .execute_batch("DROP INDEX messages_requests; DROP INDEX messages_replies;")
            .unwrap();
        assert_eq!(requests_sql(&db.conn), Ok(REQUESTS_SQL_UNINDEXED));
        assert_eq!(answers(&mut db), with);

        // The newest requests all answered, so the search goes through them
        // all to find the open ones further back.
        for i in 0..1000 {
            let id = db.send(request_to(
                &db,
                "c",
                LAB,
                Some(BUILDER),
                &format!("done {i}"),
            ));
            db.send(reply(&db, "c", BUILDER, Some(id)));
        }
        assert_eq!(answers(&mut db), with);
        // The work of the query: SQLite's own count of the steps it made.
        let steps = |db: &TestDb, sql: &str| -> i32 {
            let mut st = db.conn.prepare(sql).unwrap();
            let p = params![
                None::<String>,
                None::<String>,
                None::<String>,
                51,
                i64::MAX,
                204,
                None::<String>,
                0
            ];
            let n = st.query_map(p, |_| Ok(())).unwrap().count();
            assert!(n > 0);
            st.get_status(rusqlite::StatementStatus::VmStep)
        };
        let messages = db.count("SELECT COUNT(*) FROM messages") as i32;
        let single_pass = steps(&db, REQUESTS_SQL_UNINDEXED);
        assert!(
            single_pass < 200 * messages,
            "{single_pass} steps for {messages} messages"
        );
        // The query made for the indexes needs far more here: it reads every
        // message again for each request.
        let correlated = steps(&db, REQUESTS_SQL);
        assert!(
            correlated > 20 * single_pass,
            "{correlated} against {single_pass}"
        );
        let plan = plan_of(&db, REQUESTS_SQL_UNINDEXED);
        assert!(!plan.contains("CORRELATED"), "{plan}");
    }

    // -----------------------------------------------------------------------
    // Search

    fn find(text: &str) -> SearchQuery {
        SearchQuery {
            scope: ChatScope::All,
            text: text.into(),
            chat: None,
            from: None,
            to: None,
            kind: None,
            before: None,
            limit: MAX_SEARCH_RESULTS,
            budget: SEARCH_BUDGET,
        }
    }

    /// IDs of the results, `has_more` and `next_before`.
    fn found(db: &mut TestDb, q: &SearchQuery) -> (Vec<i64>, bool, Option<i64>) {
        let page = search(&mut db.conn, q).unwrap();
        (
            page.results.iter().map(|h| h.id).collect(),
            page.has_more,
            page.next_before,
        )
    }

    fn found_ids(db: &mut TestDb, text: &str) -> Vec<i64> {
        found(db, &find(text)).0
    }

    #[test]
    fn search_ignores_case() {
        let mut db = TestDb::open(Synchronous::Normal);
        let upper = db.send(db.message("a", LAB, "Error: disk"));
        let lower = db.send(db.message("a", LAB, "an error here"));
        let shout = db.send(db.message("b", BUILDER, "ERROR"));
        let ru_upper = db.send(db.message("a", LAB, "Ошибка сборки"));
        let ru_lower = db.send(db.message("b", LAB, "снова ошибка"));
        let ru_shout = db.send(db.message("a", LAB, "ОШИБКА"));
        db.send(db.message("a", LAB, "nothing to see"));
        for q in ["error", "Error", "ERROR", "eRrOr"] {
            assert_eq!(found_ids(&mut db, q), vec![shout, lower, upper], "{q}");
        }
        for q in ["ошибка", "Ошибка", "ОШИБКА", "оШиБкА"] {
            assert_eq!(
                found_ids(&mut db, q),
                vec![ru_shout, ru_lower, ru_upper],
                "{q}"
            );
        }
        // Text around the match keeps its case in the snippet.
        let page = search(&mut db.conn, &find("ОШИБКА")).unwrap();
        assert_eq!(page.results[2].snippet, "Ошибка сборки");
        assert_eq!(page.results[1].snippet, "снова ошибка");
    }

    #[test]
    fn search_finds_part_of_a_word() {
        let mut db = TestDb::open(Synchronous::Normal);
        let build = db.send(db.message("a", LAB, "build 3.8.4.13 is ready"));
        let other = db.send(db.message("a", LAB, "build 3.8.5 is ready"));
        assert_eq!(found_ids(&mut db, "3.8.4"), vec![build]);
        assert_eq!(found_ids(&mut db, "uild 3.8"), vec![other, build]);
        assert_eq!(found_ids(&mut db, "3.8.4.13 is"), vec![build]);
        assert_eq!(found_ids(&mut db, "3.8.4.14"), Vec::<i64>::new());
    }

    /// `%`, `_` and `\` are characters like any other, and so are quotes,
    /// spaces and characters outside ASCII.
    #[test]
    fn search_takes_every_character_literally() {
        let mut db = TestDb::open(Synchronous::Normal);
        let percent = db.send(db.message("a", LAB, "load 100% done"));
        let under = db.send(db.message("a", LAB, "set a_b now"));
        let slash = db.send(db.message("a", LAB, r"path C:\temp\x"));
        let quotes = db.send(db.message("a", LAB, r#"he said "go" and 'stop'"#));
        let spaces = db.send(db.message("a", LAB, "two  spaces\tand a tab"));
        let emoji = db.send(db.message("a", LAB, "ready 🙂 Ёлка"));
        let plain = db.send(db.message("a", LAB, "load 100 done, set ab now"));
        assert_eq!(found_ids(&mut db, "%"), vec![percent]);
        assert_eq!(found_ids(&mut db, "100%"), vec![percent]);
        assert_eq!(found_ids(&mut db, "_"), vec![under]);
        assert_eq!(found_ids(&mut db, "a_b"), vec![under]);
        assert_eq!(found_ids(&mut db, "\\"), vec![slash]);
        assert_eq!(found_ids(&mut db, r"C:\TEMP\"), vec![slash]);
        assert_eq!(found_ids(&mut db, r#""go""#), vec![quotes]);
        assert_eq!(found_ids(&mut db, "'stop'"), vec![quotes]);
        assert_eq!(found_ids(&mut db, "two  spaces"), vec![spaces]);
        assert_eq!(found_ids(&mut db, "two spaces"), Vec::<i64>::new());
        assert_eq!(found_ids(&mut db, "\tand"), vec![spaces]);
        assert_eq!(found_ids(&mut db, "🙂 ёлка"), vec![emoji]);
        assert_eq!(found_ids(&mut db, "load 100"), vec![plain, percent]);
    }

    /// The whole text is searched, also far beyond the preview of a long
    /// message and beyond what one page of the history shows of it.
    #[test]
    fn search_reads_the_whole_text() {
        let mut db = TestDb::open(Synchronous::Normal);
        let tail = format!("{}NEEDLE at the end", "x".repeat(MAX_BODY - 100));
        let far = db.send(db.message("a", LAB, &tail));
        let middle = format!("{}needle{}", "й".repeat(40_000), "y".repeat(5_000));
        let mid = db.send(db.message("b", LAB, &middle));
        db.send(db.message("a", LAB, &"x".repeat(MAX_BODY - 10)));
        let page = search(&mut db.conn, &find("needle")).unwrap();
        assert_eq!(page.results.len(), 2);
        let (m, f) = (&page.results[0], &page.results[1]);
        assert_eq!((m.id, f.id), (mid, far));
        assert_eq!(f.size, tail.len() as i64);
        assert_eq!(m.size, middle.len() as i64);
        assert!(f.snippet.ends_with("NEEDLE at the end"), "{}", f.snippet);
        assert_eq!(f.snippet.len(), SNIPPET_BYTES);
        assert!(f.cut_before && !f.cut_after);
        assert!(m.snippet.contains("needle"), "{}", m.snippet);
        assert!(m.snippet.len() <= SNIPPET_BYTES);
        assert!(m.cut_before && m.cut_after);
    }

    /// The fields of a result, in their order.
    #[test]
    fn search_results_have_their_fields() {
        let mut db = TestDb::open(Synchronous::Normal);
        let asked = db.send(request_to(&db, "a", LAB, Some(BUILDER), "check the build"));
        let mut answer = reply(&db, "a", BUILDER, Some(asked));
        answer.body = "the build is fine".into();
        let answered = db.send(answer);
        let page = search(&mut db.conn, &find("BUILD")).unwrap();
        let (b, a) = (&page.results[0], &page.results[1]);
        assert_eq!(
            (b.id, b.chat.as_str(), b.from.as_str(), b.to.as_deref()),
            (answered, "a", BUILDER, None)
        );
        assert_eq!((b.kind.as_str(), b.reply_to), ("message", Some(asked)));
        assert_eq!((b.size, b.snippet.as_str()), (17, "the build is fine"));
        assert_eq!(
            (a.id, a.chat.as_str(), a.from.as_str(), a.to.as_deref()),
            (asked, "a", LAB, Some(BUILDER))
        );
        assert_eq!((a.kind.as_str(), a.reply_to), ("request", None));
        assert!(a.ts.ends_with('Z') && a.ts.len() >= 20, "{}", a.ts);
        assert!(!a.cut_before && !a.cut_after);
        let json = serde_json::to_string(&page).unwrap();
        let fields = [
            "\"id\"",
            "\"chat\"",
            "\"from\"",
            "\"to\"",
            "\"type\"",
            "\"reply_to\"",
            "\"ts\"",
            "\"size\"",
            "\"snippet\"",
            "\"has_more\"",
            "\"next_before\"",
        ];
        let at: Vec<usize> = fields.iter().map(|f| json.find(f).unwrap()).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{json}");
        assert!(!json.contains("cut_"), "{json}");
    }

    #[test]
    fn snippets_hold_the_match() {
        // A short text is whole.
        assert_eq!(snippet("a short one", 2, 7), ("a short one", false, false));
        // A long text: the match in the middle, room shared.
        let text = format!("{}MATCH{}", "a".repeat(500), "b".repeat(500));
        let (s, before, after) = snippet(&text, 500, 505);
        assert_eq!(s.len(), SNIPPET_BYTES);
        assert_eq!(s, format!("{}MATCH{}", "a".repeat(97), "b".repeat(98)));
        assert!(before && after);
        // Near the start, the unused room goes after the match.
        let text = format!("xyMATCH{}", "b".repeat(500));
        let (s, before, after) = snippet(&text, 2, 7);
        assert_eq!(s, &text[..SNIPPET_BYTES]);
        assert!(!before && after);
        // Near the end, before it.
        let text = format!("{}MATCHyz", "a".repeat(500));
        let (s, before, after) = snippet(&text, 500, 505);
        assert_eq!(s, &text[text.len() - SNIPPET_BYTES..]);
        assert!(before && !after);
        // The ends are cut between characters: the snippet only gets shorter.
        let text = format!("{}MATCH{}", "й".repeat(300), "ё".repeat(300));
        let (s, _, _) = snippet(&text, 600, 605);
        assert!(s.contains("MATCH") && s.len() <= SNIPPET_BYTES && s.len() >= 198);
        assert!(s.starts_with('й') && s.ends_with('ё'), "{s}");
        let text = format!("{}MATCH{}", "🙂".repeat(100), "🙂".repeat(100));
        let (s, _, _) = snippet(&text, 400, 405);
        assert!(s.contains("MATCH") && s.len() <= SNIPPET_BYTES, "{s}");
        // A match longer than the snippet: its start.
        let long = "ж".repeat(150);
        let text = format!("ab{long}cd");
        let (s, before, after) = snippet(&text, 2, 302);
        assert_eq!(s, "ж".repeat(100));
        assert!(before && after);
    }

    /// The match is found in the lowered text and mapped back to the
    /// original, also where lowering changes the length of a character.
    #[test]
    fn matches_map_back_to_the_original_text() {
        assert_eq!(find_folded("Hello World", "world"), Some((6, 11)));
        assert_eq!(find_folded("Привет Мир", "мир"), Some((13, 19)));
        // KELVIN SIGN (3 bytes) lowers to "k" (1 byte).
        let text = "\u{212a}\u{212a} Mark";
        assert_eq!(find_folded(text, "mark"), Some((7, 11)));
        assert_eq!(find_folded(text, "kk"), Some((0, 6)));
        // CAPITAL I WITH DOT ABOVE lowers to two characters: a match of
        // either takes in the whole character.
        let text = "aİb";
        assert_eq!(find_folded(text, "i"), Some((1, 3)));
        assert_eq!(find_folded(text, "\u{307}b"), Some((1, 4)));
        assert_eq!(find_folded("abc", "abcd"), None);
        assert_eq!(find_folded("", "a"), None);
    }

    #[test]
    fn search_by_filter() {
        let mut db = TestDb::open(Synchronous::Normal);
        let gone = "old/agent";
        let mut made = Vec::new();
        for i in 0..24 {
            let chat = ["a", "b", "c"][i % 3];
            let from = [LAB, BUILDER, gone, LAB][i % 4];
            let to = [None, Some(BUILDER), Some(LAB)][i / 8];
            let kind = ["message", "request"][i % 2];
            let mut m = db.message(chat, from, &format!("hit {i}"));
            m.recipient = to.map(str::to_owned);
            m.kind = kind.into();
            made.push((db.send(m), chat, from, to, kind));
        }
        db.send(db.message("a", LAB, "no match"));
        type Made<'a> = (i64, &'a str, &'a str, Option<&'a str>, &'a str);
        let pick = |f: &dyn Fn(&Made) -> bool| -> Vec<i64> {
            made.iter().rev().filter(|m| f(m)).map(|m| m.0).collect()
        };
        assert_eq!(found_ids(&mut db, "HIT"), pick(&|_| true));
        let q = |chat: Option<&str>, from: Option<&str>, to: Option<&str>, kind: Option<&str>| {
            SearchQuery {
                chat: chat.map(str::to_owned),
                from: from.map(str::to_owned),
                to: to.map(str::to_owned),
                kind: kind.map(str::to_owned),
                ..find("hit")
            }
        };
        let got = found(&mut db, &q(Some("a"), None, None, None)).0;
        assert_eq!(got, pick(&|m| m.1 == "a"));
        let got = found(&mut db, &q(None, Some(gone), None, None)).0;
        assert_eq!(got, pick(&|m| m.2 == gone));
        assert!(!got.is_empty());
        let got = found(&mut db, &q(None, None, Some(LAB), None)).0;
        assert_eq!(got, pick(&|m| m.3 == Some(LAB)));
        let got = found(&mut db, &q(None, None, None, Some("request"))).0;
        assert_eq!(got, pick(&|m| m.4 == "request"));
        let got = found(&mut db, &q(Some("b"), Some(BUILDER), None, Some("message"))).0;
        assert_eq!(
            got,
            pick(&|m| m.1 == "b" && m.2 == BUILDER && m.4 == "message")
        );
        let got = found(&mut db, &q(Some("c"), Some(LAB), Some(BUILDER), None)).0;
        assert_eq!(
            got,
            pick(&|m| m.1 == "c" && m.2 == LAB && m.3 == Some(BUILDER))
        );
        assert!(!got.is_empty());
        // A chat that does not exist: nothing, not an error.
        assert_eq!(
            found(&mut db, &q(Some("no-such-chat"), None, None, None)),
            (vec![], false, None)
        );
        assert_eq!(
            found(&mut db, &q(None, Some("no/such"), None, None)),
            (vec![], false, None)
        );
    }

    #[test]
    fn search_pages() {
        let mut db = TestDb::open(Synchronous::Normal);
        let mut hits = Vec::new();
        for i in 0..101 {
            hits.push(db.send(db.message(["a", "b"][i % 2], LAB, &format!("hit {i}"))));
            db.send(db.message("a", LAB, "miss"));
        }
        hits.reverse();
        let (first, more, next) = found(&mut db, &find("hit"));
        assert_eq!((first.as_slice(), more), (&hits[..50], true));
        assert_eq!(next, Some(hits[49]));
        let (second, more, next) = found(
            &mut db,
            &SearchQuery {
                before: next,
                ..find("hit")
            },
        );
        assert_eq!(
            (second.as_slice(), more, next),
            (&hits[50..100], true, Some(hits[99]))
        );
        let (third, more, next) = found(
            &mut db,
            &SearchQuery {
                before: next,
                ..find("hit")
            },
        );
        assert_eq!((third, more, next), (vec![hits[100]], false, None));
        // Exactly as many matches as the limit: no more.
        let (got, more, next) = found(
            &mut db,
            &SearchQuery {
                before: Some(hits[49]),
                limit: 51,
                ..find("hit")
            },
        );
        assert_eq!((got.as_slice(), more, next), (&hits[50..], false, None));
        let exact = SearchQuery {
            before: Some(hits[48]),
            ..find("hit")
        };
        let (got, more, next) = found(&mut db, &exact);
        assert_eq!((got.len(), more, next), (50, true, Some(hits[98])));
        let exact = SearchQuery {
            before: Some(hits[50]),
            ..find("hit")
        };
        let (got, more, next) = found(&mut db, &exact);
        assert_eq!((got.as_slice(), more, next), (&hits[51..], false, None));
        let small = SearchQuery {
            limit: 1,
            ..find("hit")
        };
        assert_eq!(found(&mut db, &small), (vec![hits[0]], true, Some(hits[0])));
    }

    /// A call reads about as much as its budget allows and says where to go
    /// on; going on finds every match once, newest first.
    #[test]
    fn search_stops_at_its_budget() {
        let mut db = TestDb::open(Synchronous::Normal);
        let mut all = Vec::new();
        let mut hits = Vec::new();
        for i in 0..40 {
            let body = if i % 7 == 0 {
                format!("hit {}", "z".repeat(1000))
            } else {
                "z".repeat(1000)
            };
            let id = db.send(db.message("a", LAB, &body));
            all.push(id);
            if i % 7 == 0 {
                hits.push(id);
            }
        }
        all.reverse();
        hits.reverse();
        // Three messages a call.
        let budget = 3 * (1000 + SEARCH_ROW_COST);
        let q = |before| SearchQuery {
            before,
            budget,
            ..find("hit")
        };
        let (got, more, next) = found(&mut db, &q(None));
        assert_eq!((got, more, next), (vec![], true, Some(all[2])));
        let mut before = None;
        let mut seen = Vec::new();
        let mut calls = 0;
        loop {
            let (got, more, next) = found(&mut db, &q(before));
            calls += 1;
            seen.extend(got);
            if !more {
                assert_eq!(next, None);
                break;
            }
            assert!(next < before.or(Some(i64::MAX)), "goes back");
            before = next;
        }
        assert_eq!(seen, hits);
        assert_eq!(calls, 14);
        // Messages the filters leave out count too, but less.
        let only_builder = SearchQuery {
            from: Some(BUILDER.into()),
            budget: 10 * SEARCH_ROW_COST,
            ..find("hit")
        };
        assert_eq!(found(&mut db, &only_builder), (vec![], true, Some(all[9])));
        // The budget does not stop a call that has reached the end.
        let last = SearchQuery {
            before: Some(all[37]),
            budget: 2 * (1004 + SEARCH_ROW_COST),
            ..find("hit")
        };
        assert_eq!(found(&mut db, &last), (vec![hits[5]], false, None));
    }

    /// A chat deleted between two pages: the next page goes on without it.
    #[test]
    fn search_after_a_chat_is_deleted() {
        let mut db = TestDb::open(Synchronous::Normal);
        let mut kept = Vec::new();
        for i in 0..60 {
            let chat = if i % 2 == 0 { "keep" } else { "gone" };
            let id = db.send(db.message(chat, LAB, "hit"));
            if chat == "keep" {
                kept.push(id);
            }
        }
        kept.reverse();
        let in_gone = SearchQuery {
            chat: Some("gone".into()),
            limit: 10,
            ..find("hit")
        };
        let (_, more, next) = found(&mut db, &in_gone);
        assert!(more);
        let (_, more, next_all) = found(&mut db, &find("hit"));
        assert!(more);
        delete_chat(&mut db.conn, "gone").unwrap();
        let after = SearchQuery {
            before: next,
            ..in_gone
        };
        assert_eq!(found(&mut db, &after), (vec![], false, None));
        let after = SearchQuery {
            before: next_all,
            ..find("hit")
        };
        let below = next_all.unwrap();
        let rest: Vec<i64> = kept.iter().copied().filter(|&id| id < below).collect();
        assert_eq!(found(&mut db, &after), (rest, false, None));
    }

    /// Searching writes nothing: it works on a full disk, and the file and
    /// the positions kept in memory stay as they are.
    #[test]
    fn search_on_a_full_disk() {
        let mut db = TestDb::open(Synchronous::Normal);
        let hit = db.send(db.message("a", BUILDER, "the Build failed"));
        for i in 0..30 {
            db.send(db.message("a", BUILDER, &format!("m{i}")));
        }
        fill_to_the_brim(&db, "a");
        assert!(!db.new_for("a", LAB, StartAt::Start).is_empty());
        let pending = || "SELECT acked_id FROM temp.pending_cursors";
        let before = (
            db.count("PRAGMA page_count"),
            db.count("PRAGMA data_version"),
            db.count(pending()),
            db.count("SELECT COUNT(*) FROM cursors"),
        );
        let wal = db.side_file("-wal");
        assert_eq!(found_ids(&mut db, "build"), vec![hit]);
        let in_chat = SearchQuery {
            chat: Some("a".into()),
            ..find("M29")
        };
        assert_eq!(found(&mut db, &in_chat).0.len(), 1);
        let after = (
            db.count("PRAGMA page_count"),
            db.count("PRAGMA data_version"),
            db.count(pending()),
            db.count("SELECT COUNT(*) FROM cursors"),
        );
        assert_eq!(before, after);
        assert_eq!(db.side_file("-wal"), wal);
    }

    #[test]
    fn search_in_a_chat_uses_its_index() {
        let db = TestDb::open(Synchronous::Normal);
        let plan = |sql: &str| {
            let mut st = db
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap();
            let none = None::<String>;
            let params: [&dyn rusqlite::ToSql; 6] = [&100, &"a", &none, &none, &none, &"[\"a\"]"];
            let count = st.parameter_count();
            let rows = st
                .query_map(&params[..count], |r| r.get::<_, String>(3))
                .unwrap();
            rows.map(Result::unwrap).collect::<Vec<_>>().join("\n")
        };
        let in_chat = plan(SEARCH_IN_CHAT_SQL);
        assert!(
            in_chat.contains("USING INDEX messages_chat_id"),
            "{in_chat}"
        );
        assert!(!in_chat.contains("TEMP B-TREE"), "{in_chat}");
        let all = plan(SEARCH_SQL);
        assert!(all.contains("INTEGER PRIMARY KEY"), "{all}");
        assert!(!all.contains("TEMP B-TREE"), "{all}");
        // Nothing is scanned but the list of chats and the queue, and the
        // queue is not filled before the first row is read.
        let in_chats = plan(SEARCH_IN_CHATS_SQL);
        assert!(in_chats.contains("CO-ROUTINE latest"), "{in_chats}");
        let lookup = "SEARCH messages USING COVERING INDEX messages_chat_id (chat=? AND id<?)";
        assert_eq!(in_chats.matches(lookup).count(), 2, "{in_chats}");
        assert!(
            in_chats.contains("SEARCH m USING INTEGER PRIMARY KEY"),
            "{in_chats}"
        );
        assert!(!in_chats.contains("SCAN m"), "{in_chats}");
        assert!(!in_chats.contains("TEMP B-TREE"), "{in_chats}");
    }

    // -----------------------------------------------------------------------
    // Schema version and installation identity (D1, D2)

    fn pragma(conn: &Connection, name: &str) -> i64 {
        conn.query_row(&format!("PRAGMA main.{name}"), [], |r| r.get(0))
            .unwrap()
    }

    fn file_sha(path: &Path) -> String {
        crate::util::sha256_hex(&std::fs::read(path).unwrap())
    }

    /// Every row of a table, in a fixed order, as SQLite values.
    fn rows(conn: &Connection, sql: &str) -> Vec<Vec<rusqlite::types::Value>> {
        let mut stmt = conn.prepare(sql).unwrap();
        let columns = stmt.column_count();
        stmt.query_map([], |r| {
            (0..columns)
                .map(|i| r.get::<_, rusqlite::types::Value>(i))
                .collect()
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    fn definitions(conn: &Connection) -> Vec<Vec<rusqlite::types::Value>> {
        rows(
            conn,
            "SELECT type, name, sql FROM sqlite_master WHERE name <> 'meta' ORDER BY type, name",
        )
    }

    fn assert_stamped(conn: &Connection) -> String {
        assert_eq!(pragma(conn, "user_version"), CURRENT_SCHEMA_VERSION as i64);
        assert_eq!(
            pragma(conn, "application_id"),
            WIREROOST_APPLICATION_ID as i64
        );
        let identity = read_identity(conn).unwrap();
        assert_eq!(identity.schema_version, CURRENT_SCHEMA_VERSION);
        let id = identity.installation_id.expect("an installation ID");
        assert!(valid_installation_id(&id), "{id}");
        assert_eq!(id.len(), 32);
        assert_eq!(
            rows(conn, "SELECT key FROM meta"),
            vec![vec![rusqlite::types::Value::Text("installation_id".into())]]
        );
        id
    }

    /// Takes a stamped database back to what 0.2.0 wrote: no `meta`, both
    /// pragmas 0.
    fn make_pre_d1(conn: &Connection) {
        conn.execute_batch(
            "DROP TABLE meta;
             PRAGMA main.application_id = 0;
             PRAGMA main.user_version = 0;",
        )
        .unwrap();
    }

    /// A database with messages, a cursor, a chat summary and a status.
    fn populated() -> TestDb {
        let mut db = TestDb::open(Synchronous::Normal);
        let a = db.send(db.message("c", BUILDER, "one"));
        db.send(to(db.message("c", LAB, "two"), BUILDER));
        db.send(db.message("d", LAB, "three"));
        ack(&mut db.conn, "c", LAB, a).unwrap();
        db.new_for("d", BUILDER, StartAt::Tail);
        assert!(save_status(
            &mut db.conn,
            LAB,
            Some(&status("working", "a", 7))
        ));
        db
    }

    const ALL_ROWS: [&str; 4] = [
        "SELECT * FROM messages ORDER BY id",
        "SELECT * FROM cursors ORDER BY chat, reader",
        "SELECT * FROM chats ORDER BY chat",
        "SELECT * FROM statuses ORDER BY name",
    ];

    fn every_row(conn: &Connection) -> Vec<Vec<Vec<rusqlite::types::Value>>> {
        ALL_ROWS.iter().map(|sql| rows(conn, sql)).collect()
    }

    #[test]
    fn a_new_database_is_stamped_with_the_version_and_an_id() {
        let db = TestDb::open(Synchronous::Normal);
        assert_stamped(&db.conn);

        // Created by `open_database` from nothing, and from an SQLite file
        // that has no tables.
        let dir = db.dir.join("new");
        std::fs::create_dir_all(&dir).unwrap();
        let (conn, unfinished) =
            open_database(&dir.join("a.db"), Synchronous::Normal, &no_fault).unwrap();
        assert!(!unfinished);
        let first = assert_stamped(&conn);
        let empty = dir.join("b.db");
        Connection::open(&empty)
            .unwrap()
            .execute_batch("CREATE TABLE x (a); DROP TABLE x;")
            .unwrap();
        assert!(std::fs::metadata(&empty).unwrap().len() > 0);
        let (conn, _) = open_database(&empty, Synchronous::Normal, &no_fault).unwrap();
        assert_ne!(assert_stamped(&conn), first, "each database its own ID");
        assert_eq!(schema_is_current(&conn), Ok(true));
    }

    #[test]
    fn a_database_from_before_schema_versions_is_upgraded_and_no_row_changes() {
        let mut db = populated();
        make_pre_d1(&db.conn);
        let before = every_row(&db.conn);
        let shapes = definitions(&db.conn);
        assert_eq!(classify(&db.conn), Ok(None));
        assert_eq!(db.restart(&no_fault), Ok(false));
        let id = assert_stamped(&db.conn);
        assert_eq!(every_row(&db.conn), before);
        assert_eq!(definitions(&db.conn), shapes, "the tables keep their shape");
        // The next start writes nothing and keeps the ID.
        let sha = {
            db.restart(&no_fault).unwrap();
            assert_eq!(assert_stamped(&db.conn), id);
            let closed = std::mem::replace(&mut db.conn, Connection::open_in_memory().unwrap());
            closed.close().unwrap();
            file_sha(&db.path())
        };
        db.restart(&no_fault).unwrap();
        let closed = std::mem::replace(&mut db.conn, Connection::open_in_memory().unwrap());
        closed.close().unwrap();
        assert_eq!(file_sha(&db.path()), sha);
    }

    /// The 0.1.0 prototype: no later `cursors` columns and no `statuses`.
    #[test]
    fn a_prototype_database_is_upgraded_and_keeps_its_rows() {
        let mut db = populated();
        make_pre_d1(&db.conn);
        db.conn
            .execute_batch(
                "DROP TABLE statuses;
                 DROP INDEX messages_requests;
                 DROP INDEX messages_replies;
                 ALTER TABLE cursors DROP COLUMN start_id;
                 ALTER TABLE cursors DROP COLUMN skipped;
                 ALTER TABLE cursors DROP COLUMN skipped_to;",
            )
            .unwrap();
        let messages = rows(&db.conn, ALL_ROWS[0]);
        let cursors = rows(&db.conn, ALL_ROWS[1]);
        let chats = rows(&db.conn, ALL_ROWS[2]);
        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_stamped(&db.conn);
        assert_eq!(rows(&db.conn, ALL_ROWS[0]), messages);
        assert_eq!(
            rows(
                &db.conn,
                "SELECT chat, reader, acked_id FROM cursors ORDER BY chat, reader"
            ),
            cursors
        );
        assert_eq!(rows(&db.conn, ALL_ROWS[2]), chats);
        assert_eq!(schema_is_current(&db.conn), Ok(true));
        assert_eq!(has_statuses_table(&db.conn), Ok(true));
    }

    #[test]
    fn the_installation_id_stays_and_a_deleted_one_is_made_once() {
        let mut db = populated();
        let id = assert_stamped(&db.conn);
        for _ in 0..2 {
            assert_eq!(db.restart(&no_fault), Ok(false));
            assert_eq!(assert_stamped(&db.conn), id);
        }
        // Removed by hand: a new one, made once and then kept.
        db.conn
            .execute("DELETE FROM meta WHERE key = 'installation_id'", [])
            .unwrap();
        assert_eq!(read_identity(&db.conn).unwrap().installation_id, None);
        assert_eq!(db.restart(&no_fault), Ok(false));
        let renewed = assert_stamped(&db.conn);
        assert_ne!(renewed, id);
        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_eq!(assert_stamped(&db.conn), renewed);
        // The whole table removed by hand: the same.
        db.conn.execute_batch("DROP TABLE meta;").unwrap();
        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_stamped(&db.conn);
        // A version-1 database marked with application_id 0 is tolerated as
        // it is.
        db.conn
            .execute_batch("PRAGMA main.application_id = 0;")
            .unwrap();
        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_eq!(pragma(&db.conn, "application_id"), 0);
    }

    /// Closes the test database, makes `change` to it, and checks that a
    /// start refuses it with `expected` in the message and leaves the file as
    /// it was.
    fn refused_unchanged(db: &mut TestDb, change: &str, expected: &[&str]) {
        let closed = std::mem::replace(&mut db.conn, Connection::open_in_memory().unwrap());
        closed.close().unwrap();
        let conn = Connection::open(db.path()).unwrap();
        conn.execute_batch(change).unwrap();
        conn.close().unwrap();
        let sha = file_sha(&db.path());
        let before = marks(&db.path());
        let failed =
            open_database(&db.path(), Synchronous::Normal, &no_fault).expect_err("refused");
        assert_eq!(marks(&db.path()), before, "{change}: version and ID");
        for text in expected {
            assert!(failed.contains(text), "{change}: {failed}");
        }
        assert!(
            failed.contains(&db.path().display().to_string()),
            "{failed}"
        );
        assert_eq!(file_sha(&db.path()), sha, "{change}: the file is unchanged");
        assert_eq!(db.side_file("-wal"), None, "{change}");
        assert_eq!(db.side_file("-shm"), None, "{change}");
        // The same through the exclusive way in, the one for a full disk.
        let conn = Connection::open(db.path()).unwrap();
        conn.pragma_update(None, "locking_mode", "EXCLUSIVE")
            .unwrap();
        assert!(classify(&conn).unwrap().is_some(), "{change}");
        drop(conn);
        assert_eq!(file_sha(&db.path()), sha);
    }

    /// The schema version, the application ID and the stored installation
    /// ID, read without changing anything.
    fn marks(path: &Path) -> (i64, i64, Option<String>) {
        let conn = Connection::open_with_flags(
            immutable_uri(path),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )
        .unwrap();
        let id = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'installation_id'",
                [],
                |r| r.get(0),
            )
            .ok();
        (
            pragma(&conn, "user_version"),
            pragma(&conn, "application_id"),
            id,
        )
    }

    fn rollback_journal(db: &TestDb) {
        // Back to a rollback journal, so that the file alone is the database.
        db.conn
            .execute_batch("PRAGMA journal_mode = DELETE;")
            .unwrap();
    }

    #[test]
    fn a_database_of_a_newer_version_is_refused_and_left_as_it_is() {
        for (version, more) in [(3, ""), (1000, ""), (3, "PRAGMA application_id = 7;")] {
            let mut db = populated();
            rollback_journal(&db);
            refused_unchanged(
                &mut db,
                &format!("PRAGMA user_version = {version}; {more}"),
                &[
                    &format!("has schema version {version}, but this {COMMAND} "),
                    &format!("{} supports schema version 2", env!("CARGO_PKG_VERSION")),
                    "upgrade",
                ],
            );
        }
    }

    /// Takes a test database back to schema version 1, as 0.3.3 left it.
    /// `docs/deployment.md` gives the same statements for going back to it.
    const TO_V1: &str = "DROP TABLE attachments; PRAGMA user_version = 1;";

    /// Takes the test database back to before schema versions.
    const PRE_D1: &str = "DROP TABLE meta; PRAGMA user_version = 0; PRAGMA application_id = 0;";

    #[test]
    fn a_database_that_is_not_ours_is_refused_and_left_as_it_is() {
        let cases: [(&str, &str); 6] = [
            (
                "PRAGMA application_id = 305419896;",
                "application_id 0x12345678",
            ),
            (
                "PRAGMA user_version = 0; PRAGMA application_id = -1;",
                "application_id 0xffffffff",
            ),
            (
                "DROP TABLE meta; PRAGMA user_version = 0; PRAGMA application_id = 0; \
                 CREATE TABLE users (name TEXT);",
                "such as the table users",
            ),
            ("PRAGMA user_version = -1;", "schema version -1"),
            (
                "DROP TABLE meta; PRAGMA user_version = 0; PRAGMA application_id = 0; \
                 DROP TABLE messages;",
                "no messages table",
            ),
            (
                "UPDATE meta SET value = 'not-an-id' WHERE key = 'installation_id';",
                "installation_id",
            ),
        ];
        for (change, why) in cases {
            let mut db = populated();
            rollback_journal(&db);
            refused_unchanged(&mut db, change, &[why]);
        }
        // A foreign database that was never ours: only a `users` table.
        let db = TestDb::open(Synchronous::Normal);
        let path = db.dir.join("foreign.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE users (name TEXT); INSERT INTO users VALUES ('a');")
            .unwrap();
        conn.close().unwrap();
        let sha = file_sha(&path);
        let failed = open_database(&path, Synchronous::Normal, &no_fault).expect_err("refused");
        assert!(
            failed.contains(&format!("is not a {PRODUCT} database")) && failed.contains("users"),
            "{failed}"
        );
        assert_eq!(file_sha(&path), sha);
        // A file that is not SQLite keeps its old error.
        let junk = db.dir.join("junk.db");
        std::fs::write(&junk, vec![b'x'; 4096]).unwrap();
        let failed = open_database(&junk, Synchronous::Normal, &no_fault).expect_err("refused");
        assert!(failed.contains("file is not a database"), "{failed}");
        assert!(std::fs::metadata(db.dir.join("junk.db-wal")).is_err());
        assert!(std::fs::metadata(db.dir.join("junk.db-shm")).is_err());
    }

    /// Review of PR 20: a table or index of the schema in another shape is
    /// refused with a reason, before anything is written, whatever the
    /// version; and a database at the current version without the mark of
    /// this server is held to the list of objects like one from before.
    #[test]
    fn a_database_whose_tables_have_another_shape_is_refused() {
        let pre = PRE_D1;
        let cases: Vec<(String, &str)> = vec![
            // At version 1, marked as ours.
            (
                "DROP TABLE meta; CREATE TABLE meta (k TEXT, v TEXT);".into(),
                "the table meta has no column key",
            ),
            (
                "DROP TABLE cursors; CREATE TABLE cursors (chat TEXT, acked_id INTEGER);".into(),
                "the table cursors has no column reader",
            ),
            (
                "ALTER TABLE chats DROP COLUMN messages;".into(),
                "the table chats has no column messages",
            ),
            (
                "ALTER TABLE statuses DROP COLUMN description;".into(),
                "the table statuses has no column description",
            ),
            (
                "DROP INDEX messages_replies; DROP INDEX messages_requests; \
                 ALTER TABLE messages DROP COLUMN ack_in_request;"
                    .into(),
                "the table messages has no column ack_in_request",
            ),
            (
                "DROP INDEX messages_idempotency;".into(),
                "it has no index messages_idempotency",
            ),
            (
                "DROP INDEX messages_replies; CREATE INDEX messages_replies ON chats (last_id);"
                    .into(),
                "messages_replies is not an index of the table messages",
            ),
            (
                "DROP TABLE statuses; CREATE VIEW statuses AS SELECT 1 AS name;".into(),
                "statuses is a view, not a table",
            ),
            (
                "ALTER TABLE messages RENAME TO kept; \
                 CREATE VIEW messages AS SELECT * FROM kept;"
                    .into(),
                "no messages table",
            ),
            // At version 1 without the mark: the list of objects applies.
            (
                "PRAGMA application_id = 0; CREATE TABLE users (name TEXT);".into(),
                "such as the table users",
            ),
            // Before schema versions.
            (
                format!("{pre} DROP TABLE cursors; CREATE TABLE cursors (chat TEXT);"),
                "the table cursors has no column reader",
            ),
            (
                format!(
                    "{pre} DROP INDEX messages_replies; DROP INDEX messages_requests; \
                     ALTER TABLE messages DROP COLUMN recipient;"
                ),
                "the table messages has no column recipient",
            ),
            (
                format!(
                    "{pre} ALTER TABLE messages RENAME TO kept; \
                     CREATE VIEW messages AS SELECT * FROM kept;"
                ),
                "such as the view messages",
            ),
            (
                format!("{pre} CREATE VIEW extra AS SELECT 1;"),
                "such as the view extra",
            ),
        ];
        for (change, why) in &cases {
            let mut db = populated();
            rollback_journal(&db);
            refused_unchanged(&mut db, change, &[why, "is not a WireRoost database"]);
        }
        // A database of another program that happens to have a `messages`
        // table, the only thing it has.
        let db = TestDb::open(Synchronous::Normal);
        let path = db.dir.join("other.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE messages (id INTEGER PRIMARY KEY, text TEXT);
             INSERT INTO messages (text) VALUES ('hello');",
        )
        .unwrap();
        conn.close().unwrap();
        let sha = file_sha(&path);
        let failed = open_database(&path, Synchronous::Normal, &no_fault).expect_err("refused");
        assert!(
            failed.contains("the table messages has no column chat"),
            "{failed}"
        );
        assert_eq!(file_sha(&path), sha);
        // The prototype's `cursors`, without the later columns, still passes.
        let mut db = populated();
        db.conn
            .execute_batch(&format!(
                "{pre} ALTER TABLE cursors DROP COLUMN start_id;
                 ALTER TABLE cursors DROP COLUMN skipped;
                 ALTER TABLE cursors DROP COLUMN skipped_to;
                 DROP TABLE chats; DROP TABLE statuses;
                 DROP INDEX messages_requests; DROP INDEX messages_replies;"
            ))
            .unwrap();
        assert_eq!(classify(&db.conn), Ok(None));
        assert_eq!(db.restart(&no_fault), Ok(false));
        assert_stamped(&db.conn);
    }

    /// The side files next to a test database, with their sizes.
    fn side_files(db: &TestDb) -> Vec<(&'static str, Option<u64>)> {
        ["-wal", "-shm", "-journal"]
            .into_iter()
            .map(|suffix| (suffix, db.side_file(suffix)))
            .collect()
    }

    /// Review of PR 20: a database in WAL mode that is refused gets no
    /// `-wal` or `-shm` file, and one with a write-ahead log keeps it as it
    /// is and out of the file.
    #[test]
    fn a_refused_database_in_wal_mode_gets_and_loses_no_side_files() {
        // Closed cleanly in WAL mode: no side files, the file is the database.
        let cases = [
            ("PRAGMA user_version = 3;", "has schema version 3"),
            (
                "PRAGMA application_id = 305419896;",
                "application_id 0x12345678",
            ),
            (
                "DROP TABLE meta; PRAGMA user_version = 0; PRAGMA application_id = 0; \
                 CREATE TABLE users (name TEXT);",
                "such as the table users",
            ),
        ];
        for (change, why) in cases {
            let mut db = populated();
            let closed = std::mem::replace(&mut db.conn, Connection::open_in_memory().unwrap());
            closed.close().unwrap();
            let conn = Connection::open(db.path()).unwrap();
            conn.execute_batch(change).unwrap();
            let mode: String = conn
                .query_row("PRAGMA journal_mode", [], |r| r.get(0))
                .unwrap();
            assert_eq!(mode, "wal");
            conn.close().unwrap();
            assert_eq!(
                side_files(&db),
                [("-wal", None), ("-shm", None), ("-journal", None)]
            );
            let sha = file_sha(&db.path());
            let failed =
                open_database(&db.path(), Synchronous::Normal, &no_fault).expect_err("refused");
            assert!(failed.contains(why), "{change}: {failed}");
            assert_eq!(file_sha(&db.path()), sha, "{change}");
            assert_eq!(
                side_files(&db),
                [("-wal", None), ("-shm", None), ("-journal", None)],
                "{change}: no side file is made"
            );
        }
        // A foreign database that was made in WAL mode.
        let db = TestDb::open(Synchronous::Normal);
        let path = db.dir.join("foreign-wal.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE users (name TEXT);")
            .unwrap();
        conn.close().unwrap();
        let sha = file_sha(&path);
        let failed = open_database(&path, Synchronous::Normal, &no_fault).expect_err("refused");
        assert!(failed.contains("such as the table users"), "{failed}");
        assert_eq!(file_sha(&path), sha);
        for suffix in ["-wal", "-shm"] {
            assert!(std::fs::metadata(db.dir.join(format!("foreign-wal.db{suffix}"))).is_err());
        }

        // A write-ahead log with content: an incompatible `meta` table that
        // is only in the log. Reading the log is needed to refuse; the log
        // and the index stay where they are, and the file is unchanged.
        let mut db = populated();
        let closed = std::mem::replace(&mut db.conn, Connection::open_in_memory().unwrap());
        closed.close().unwrap();
        let other = Connection::open(db.path()).unwrap();
        other
            .set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .unwrap();
        other
            .execute_batch(
                "PRAGMA wal_autocheckpoint = 0;
                 DROP TABLE meta; CREATE TABLE meta (k TEXT, v TEXT);",
            )
            .unwrap();
        other.close().unwrap();
        let wal = db.dir.join("test.db-wal");
        let log = file_sha(&wal);
        assert!(db.side_file("-wal").unwrap() > 0);
        assert!(db.side_file("-shm").is_some());
        let sha = file_sha(&db.path());
        let failed =
            open_database(&db.path(), Synchronous::Normal, &no_fault).expect_err("refused");
        assert!(
            failed.contains("the table meta has no column key"),
            "{failed}"
        );
        assert_eq!(file_sha(&db.path()), sha, "the file is unchanged");
        assert_eq!(file_sha(&wal), log, "the log is unchanged");
        assert!(db.side_file("-shm").is_some(), "the index stays");
        assert_eq!(db.side_file("-journal"), None);
    }

    /// Rollback to 0.2.0: what that build checks before it writes anything
    /// still finds every object, so it opens a stamped database as it is.
    #[test]
    fn a_stamped_database_passes_the_checks_of_the_build_before() {
        let db = populated();
        assert_stamped(&db.conn);
        assert_eq!(schema_is_current(&db.conn), Ok(true));
        assert_eq!(has_statuses_table(&db.conn), Ok(true));
        let objects: i64 = db.count(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE name IN ('messages', 'messages_chat_id', 'messages_idempotency', 'cursors', 'chats')",
        );
        assert_eq!(objects, 5);
    }

    fn no_growth(conn: &Connection, _: Access) -> rusqlite::Result<()> {
        let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
        conn.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
    }

    /// A stamped database needs no write to open, so it opens on a full disk.
    /// One from before schema versions opens there too, unstamped; it is
    /// stamped once there is room.
    #[test]
    fn the_stamp_waits_for_room_and_a_stamped_database_needs_none() {
        let mut db = populated();
        db.conn.execute_batch("VACUUM;").unwrap();
        let id = assert_stamped(&db.conn);
        assert_eq!(db.restart(&no_growth), Ok(false), "nothing to write");
        assert_eq!(assert_stamped(&db.conn), id);
        assert_eq!(db.history_len("c"), 2, "reading works");

        make_pre_d1(&db.conn);
        db.conn.execute_batch("VACUUM;").unwrap();
        let before = every_row(&db.conn);
        assert_eq!(db.restart(&no_growth), Ok(true), "the stamp waits");
        let waiting = read_identity(&db.conn).unwrap();
        assert_eq!(
            waiting,
            Identity {
                schema_version: 0,
                installation_id: None
            }
        );
        assert!(!has_table(&db.conn, "meta").unwrap(), "nothing half-done");
        assert_eq!(pragma(&db.conn, "application_id"), 0);
        assert_eq!(db.history_len("c"), 2, "reading works");
        assert!(!finish_startup(&mut db.conn), "still no room");

        let _ = db.count("PRAGMA max_page_count = 1073741823");
        assert!(finish_startup(&mut db.conn));
        let stamped = assert_stamped(&db.conn);
        assert_ne!(stamped, id, "a new ID: the old one was deleted with meta");
        assert_eq!(every_row(&db.conn), before);
        assert_eq!(db.restart(&no_growth), Ok(false));
        assert_eq!(assert_stamped(&db.conn), stamped);
    }

    /// The database thread stamps a database that start-up could not, on its
    /// own, and `Db::identity` shows the result.
    #[tokio::test]
    async fn the_database_thread_stamps_when_room_appears() {
        let mut db = populated();
        make_pre_d1(&db.conn);
        // A large message whose pages another program frees later.
        db.conn
            .execute(
                "INSERT INTO messages (chat, sender, kind, body, size, ts)
                 VALUES ('filler', 'x', 'message', hex(randomblob(40000)), 80000, 't')",
                [],
            )
            .unwrap();
        db.conn.execute_batch("VACUUM;").unwrap();
        let path = db.path();
        let closed = std::mem::replace(&mut db.conn, Connection::open_in_memory().unwrap());
        closed.close().unwrap();
        let retry = std::time::Duration::from_millis(100);
        let (server, thread) = Db::start(&path, Synchronous::Normal, &no_growth, retry).unwrap();
        assert_eq!(
            server.identity(),
            Identity {
                schema_version: 0,
                installation_id: None
            }
        );
        let other = Connection::open(&path).unwrap();
        other
            .busy_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        other
            .execute("DELETE FROM messages WHERE chat = 'filler'", [])
            .unwrap();
        let mut identity = server.identity();
        for _ in 0..50 {
            if identity.schema_version == CURRENT_SCHEMA_VERSION {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            identity = server.identity();
        }
        assert_eq!(identity.schema_version, CURRENT_SCHEMA_VERSION);
        let id = identity.installation_id.expect("an ID");
        assert_eq!(assert_stamped(&other), id);
        drop(server);
        thread.join().unwrap();
    }

    /// A newer server's write still in the write-ahead log: reading it is
    /// enough to refuse, and closing does not fold it into the file.
    #[test]
    fn a_refused_database_keeps_a_write_ahead_log_out_of_the_file() {
        let mut db = populated();
        let closed = std::mem::replace(&mut db.conn, Connection::open_in_memory().unwrap());
        closed.close().unwrap();
        let newer = Connection::open(db.path()).unwrap();
        newer
            .set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .unwrap();
        newer
            .execute_batch("PRAGMA wal_autocheckpoint = 0; PRAGMA user_version = 3;")
            .unwrap();
        newer.close().unwrap();
        let wal = db.side_file("-wal").expect("the write is in the log");
        assert!(wal > 0);
        let sha = file_sha(&db.path());
        let failed =
            open_database(&db.path(), Synchronous::Normal, &no_fault).expect_err("refused");
        assert!(failed.contains("schema version 3"), "{failed}");
        assert_eq!(file_sha(&db.path()), sha, "the file is unchanged");
        assert_eq!(db.side_file("-wal"), Some(wal), "the log is left as it was");
    }

    /// Rebuilds a table with the same rows under a new definition, as
    /// `CREATE TABLE ... AS` would not keep the columns' types.
    fn rebuild(table: &str, definition: &str, indexes: &str) -> String {
        format!(
            "CREATE TABLE rebuilt {definition};
             INSERT INTO rebuilt SELECT * FROM {table};
             DROP TABLE {table};
             ALTER TABLE rebuilt RENAME TO {table};
             {indexes}"
        )
    }

    const MESSAGES_COLUMNS: &str = "chat TEXT NOT NULL, sender TEXT NOT NULL, session_id TEXT,
        recipient TEXT, kind TEXT NOT NULL, reply_to INTEGER, body TEXT NOT NULL,
        size INTEGER NOT NULL, ts TEXT NOT NULL, idempotency_key TEXT, ack_in_request INTEGER";

    const MESSAGES_INDEXES: &str = "CREATE INDEX messages_chat_id ON messages (chat, id);
        CREATE UNIQUE INDEX messages_idempotency ON messages (sender, chat, idempotency_key)
            WHERE idempotency_key IS NOT NULL;";

    fn messages_with_id(id: &str) -> String {
        rebuild(
            "messages",
            &format!("({id}, {MESSAGES_COLUMNS})"),
            MESSAGES_INDEXES,
        )
    }

    /// Review of PR 20: the server's statements need keys and indexes of a
    /// certain shape, not only the columns: `ON CONFLICT (chat)` fails on a
    /// `chats` without a key, and every new message with it. Each case
    /// starts from a database the server made, keeps every column name, and
    /// changes one constraint; each is refused before anything is written,
    /// at version 1 and before schema versions alike.
    #[test]
    fn a_database_without_the_keys_the_statements_need_is_refused() {
        let pre = PRE_D1;
        let chats_without_key = rebuild(
            "chats",
            "(chat TEXT, last_id INTEGER NOT NULL, last_ts TEXT NOT NULL, messages INTEGER NOT NULL)",
            "",
        );
        let cases: Vec<(String, &str)> = vec![
            (
                chats_without_key.clone(),
                "the table chats has no PRIMARY KEY or UNIQUE constraint on (chat)",
            ),
            (
                format!("{pre} {chats_without_key}"),
                "the table chats has no PRIMARY KEY or UNIQUE constraint on (chat)",
            ),
            (
                rebuild(
                    "chats",
                    "(chat TEXT PRIMARY KEY COLLATE NOCASE, last_id INTEGER NOT NULL,
                      last_ts TEXT NOT NULL, messages INTEGER NOT NULL) WITHOUT ROWID",
                    "",
                ),
                "the table chats has no PRIMARY KEY or UNIQUE constraint on (chat)",
            ),
            (
                rebuild(
                    "cursors",
                    "(chat TEXT NOT NULL, reader TEXT NOT NULL, acked_id INTEGER NOT NULL,
                      start_id INTEGER, skipped INTEGER NOT NULL DEFAULT 0,
                      skipped_to INTEGER NOT NULL DEFAULT 0)",
                    "",
                ),
                "the table cursors has no PRIMARY KEY or UNIQUE constraint on (chat, reader)",
            ),
            (
                rebuild(
                    "cursors",
                    "(chat TEXT NOT NULL, reader TEXT NOT NULL, acked_id INTEGER NOT NULL,
                      start_id INTEGER, skipped INTEGER NOT NULL DEFAULT 0,
                      skipped_to INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (chat, reader, acked_id))
                      WITHOUT ROWID",
                    "",
                ),
                "the table cursors has no PRIMARY KEY or UNIQUE constraint on (chat, reader)",
            ),
            (
                "CREATE UNIQUE INDEX one_per_reader ON cursors (reader);".into(),
                "the table cursors has a unique index one_per_reader besides its key",
            ),
            (
                rebuild(
                    "cursors",
                    "(chat TEXT NOT NULL, reader TEXT NOT NULL, acked_id TEXT NOT NULL,
                      start_id INTEGER, skipped INTEGER NOT NULL DEFAULT 0,
                      skipped_to INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (chat, reader))
                      WITHOUT ROWID",
                    "",
                ),
                "the column cursors.acked_id is declared \"TEXT\", which does not hold integers",
            ),
            (
                rebuild(
                    "statuses",
                    "(name TEXT, state TEXT NOT NULL, description TEXT NOT NULL,
                      updated_at INTEGER NOT NULL)",
                    "",
                ),
                "the table statuses has no PRIMARY KEY or UNIQUE constraint on (name)",
            ),
            (
                rebuild(
                    "statuses",
                    "(name TEXT, state TEXT NOT NULL, description TEXT NOT NULL,
                      updated_at INTEGER NOT NULL, PRIMARY KEY (name, state)) WITHOUT ROWID",
                    "",
                ),
                "the table statuses has no PRIMARY KEY or UNIQUE constraint on (name)",
            ),
            (
                rebuild("meta", "(key TEXT, value TEXT NOT NULL)", ""),
                "the table meta has no PRIMARY KEY or UNIQUE constraint on (key)",
            ),
            (
                rebuild(
                    "meta",
                    "(key TEXT NOT NULL, value TEXT NOT NULL, UNIQUE (key) ON CONFLICT REPLACE)",
                    "CREATE UNIQUE INDEX meta_value ON meta (value);",
                ),
                "the table meta has a unique index meta_value besides its key",
            ),
            (
                "DROP INDEX messages_idempotency;
                 CREATE INDEX messages_idempotency ON messages (sender, chat, idempotency_key)
                     WHERE idempotency_key IS NOT NULL;"
                    .into(),
                "the index messages_idempotency is not UNIQUE",
            ),
            (
                "DROP INDEX messages_idempotency;
                 CREATE UNIQUE INDEX messages_idempotency ON messages (chat, sender, idempotency_key)
                     WHERE idempotency_key IS NOT NULL;"
                    .into(),
                "the index messages_idempotency is not on the columns (sender, chat, idempotency_key)",
            ),
            (
                "DROP INDEX messages_idempotency;
                 CREATE UNIQUE INDEX messages_idempotency ON messages (sender, idempotency_key)
                     WHERE idempotency_key IS NOT NULL;"
                    .into(),
                "the index messages_idempotency is not on the columns (sender, chat, idempotency_key)",
            ),
            (
                "DROP INDEX messages_idempotency;
                 CREATE UNIQUE INDEX messages_idempotency ON messages (sender, chat, idempotency_key)
                     WHERE kind = 'request';"
                    .into(),
                "the index messages_idempotency is for other messages",
            ),
            (
                "CREATE UNIQUE INDEX one_per_chat ON messages (chat, body);".into(),
                "the table messages has a unique index one_per_chat",
            ),
            (
                "DROP INDEX messages_chat_id; CREATE INDEX messages_chat_id ON messages (id, chat);"
                    .into(),
                "the index messages_chat_id is not on the columns (chat, id)",
            ),
            (
                messages_with_id("id INT PRIMARY KEY"),
                "the column messages.id is not the INTEGER PRIMARY KEY of the table",
            ),
            (
                messages_with_id("id INTEGER"),
                "the column messages.id is not the INTEGER PRIMARY KEY of the table",
            ),
            (
                format!(
                    "{} ",
                    rebuild(
                        "messages",
                        &format!("(id INTEGER PRIMARY KEY, {MESSAGES_COLUMNS}) WITHOUT ROWID"),
                        MESSAGES_INDEXES,
                    )
                ),
                "the column messages.id is not the INTEGER PRIMARY KEY of the table",
            ),
            (
                messages_with_id("id INTEGER PRIMARY KEY"),
                "the column messages.id is not AUTOINCREMENT",
            ),
            (
                format!("{pre} {}", messages_with_id("id INTEGER PRIMARY KEY")),
                "the column messages.id is not AUTOINCREMENT",
            ),
        ];
        for (change, why) in &cases {
            let mut db = populated();
            rollback_journal(&db);
            refused_unchanged(&mut db, change, &[why, "is not a WireRoost database"]);
        }
    }

    /// The same constraints in another legitimate form are accepted, and the
    /// statements that need them work: a `UNIQUE` constraint for the key of
    /// `chats`, the key of `cursors` in the other order, an idempotency index
    /// that is not partial, a type in lowercase, an extra index that is not
    /// unique.
    #[test]
    fn the_same_keys_in_another_form_are_accepted() {
        let changes = [
            rebuild(
                "chats",
                "(chat TEXT NOT NULL UNIQUE, last_id INTEGER NOT NULL, last_ts TEXT NOT NULL,
                  messages INTEGER NOT NULL)",
                "",
            ),
            rebuild(
                "cursors",
                "(chat TEXT NOT NULL, reader TEXT NOT NULL, acked_id INTEGER NOT NULL,
                  start_id INTEGER, skipped INTEGER NOT NULL DEFAULT 0,
                  skipped_to INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (reader, chat)) WITHOUT ROWID",
                "",
            ),
            "DROP INDEX messages_idempotency;
             CREATE UNIQUE INDEX messages_idempotency ON messages (sender, chat, idempotency_key);"
                .into(),
            "DROP INDEX messages_idempotency;
             CREATE UNIQUE INDEX messages_idempotency ON messages (sender, chat, idempotency_key)
                 WHERE (idempotency_key IS NOT NULL);"
                .into(),
            rebuild(
                "messages",
                &format!("(id integer primary key autoincrement, {MESSAGES_COLUMNS})"),
                MESSAGES_INDEXES,
            ),
            "CREATE INDEX by_sender ON messages (sender);".into(),
        ];
        for change in &changes {
            let mut db = populated();
            let id = assert_stamped(&db.conn);
            db.conn.execute_batch(change).unwrap();
            assert_eq!(classify(&db.conn), Ok(None), "{change}");
            assert_eq!(db.restart(&no_fault), Ok(false), "{change}");
            assert_eq!(assert_stamped(&db.conn), id);
            let mut m = db.message("c", BUILDER, "after the change");
            m.ack = Some(1);
            let next = db.send(m);
            db.send(db.message("c", BUILDER, "and another"));
            ack(&mut db.conn, "c", LAB, next).unwrap();
            ack(&mut db.conn, "c", LAB, next).unwrap();
            let list = all_chats(&mut db.conn);
            assert_eq!(
                list.iter().find(|c| c.chat == "c").unwrap().messages,
                4,
                "{change}"
            );
        }
    }

    /// A database whose last transaction a crash left unfinished, in a
    /// rollback journal: the files as they are at that moment, copied while
    /// the transaction is open (as a power cut leaves them), with the pages
    /// it changed already written to the database file. `before` is run and
    /// committed first; `during` is the transaction that is cut off.
    fn crashed_copy(db: &TestDb, name: &str, before: &str, during: &str) -> PathBuf {
        let source = db.dir.join(format!("{name}-source.db"));
        std::fs::copy(db.path(), &source).unwrap();
        let conn = Connection::open(&source).unwrap();
        conn.execute_batch(&format!("PRAGMA journal_mode = DELETE; {before}"))
            .unwrap();
        let committed = file_sha(&source);
        conn.execute_batch(&format!("PRAGMA cache_size = 1; BEGIN; {during}"))
            .unwrap();
        let copy = db.dir.join(name);
        std::fs::copy(&source, &copy).unwrap();
        let journal = db.dir.join(format!("{name}-journal"));
        std::fs::copy(db.dir.join(format!("{name}-source.db-journal")), &journal).unwrap();
        conn.execute_batch("ROLLBACK").unwrap();
        conn.close().unwrap();
        assert_ne!(
            file_sha(&copy),
            committed,
            "pages of the cut-off transaction are in the file"
        );
        assert!(std::fs::metadata(&journal).unwrap().len() > 0);
        copy
    }

    /// The files whose names start with `name`, with their hashes.
    fn files_of(dir: &Path, name: &str) -> Vec<(String, String)> {
        let mut found: Vec<(String, String)> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|file| file.starts_with(name) && !file.contains("-source"))
            .map(|file| {
                let sha = file_sha(&dir.join(&file));
                (file, sha)
            })
            .collect();
        found.sort();
        found
    }

    const CUT_OFF: &str = "CREATE TABLE IF NOT EXISTS filler (x BLOB);
        WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200)
        INSERT INTO filler SELECT zeroblob(4000) FROM n;";

    /// Review of PR 20: SQLite rolls back a hot journal as soon as a
    /// read-write connection reads the database, which writes to the file
    /// and deletes the journal. A database with one is read where SQLite
    /// may not recover it; when it would have to, the start is refused with
    /// both files as they were, whoever's database it is.
    #[test]
    fn a_database_with_a_hot_rollback_journal_is_refused_and_left_as_it_is() {
        let db = populated();
        db.conn
            .execute_batch("CREATE TABLE filler (x BLOB); PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
        let cases = [
            (
                "foreign.db",
                "DROP TABLE meta; PRAGMA user_version = 0; \
                            PRAGMA application_id = 0; CREATE TABLE users (name TEXT);",
            ),
            ("newer.db", "PRAGMA user_version = 3;"),
            ("ours.db", ""),
        ];
        for (name, before) in cases {
            let copy = crashed_copy(&db, name, before, CUT_OFF);
            let files = files_of(&db.dir, name);
            assert_eq!(files.len(), 2, "{files:?}");
            let failed = open_database(&copy, Synchronous::Normal, &no_fault).expect_err("refused");
            assert!(
                failed.contains(&format!(
                    "has a rollback journal {}-journal with a transaction that a crash left unfinished",
                    copy.display()
                )) && failed.contains("sqlite3 ")
                    && failed.contains("PRAGMA quick_check"),
                "{name}: {failed}"
            );
            assert_eq!(
                files_of(&db.dir, name),
                files,
                "{name}: both files as they were"
            );
        }
        // Done what the message says, a database of this server starts, and
        // the cut-off transaction is gone.
        let ours = db.dir.join("ours.db");
        let committed = {
            let conn = Connection::open(db.dir.join("ours.db-source.db")).unwrap();
            let rows = every_row(&conn);
            conn.close().unwrap();
            rows
        };
        let recover = Connection::open(&ours).unwrap();
        recover
            .query_row("PRAGMA quick_check", [], |_| Ok(()))
            .unwrap();
        recover.close().unwrap();
        assert!(std::fs::metadata(db.dir.join("ours.db-journal")).is_err());
        let (conn, unfinished) = open_database(&ours, Synchronous::Normal, &no_fault).unwrap();
        assert!(!unfinished);
        assert_stamped(&conn);
        assert_eq!(every_row(&conn), committed);
        let filler: i64 = conn
            .query_row("SELECT COUNT(*) FROM filler", [], |r| r.get(0))
            .unwrap();
        assert_eq!(filler, 0);
    }

    /// A rollback journal that is not hot changes nothing: a journal in
    /// `PERSIST` mode keeps its file after every transaction, with a header
    /// of zeros. A database of this server starts; another one is refused
    /// with its reason, both files left as they were.
    #[test]
    fn a_rollback_journal_that_is_not_hot_changes_nothing() {
        let db = populated();
        let id = assert_stamped(&db.conn);
        db.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
        for (name, before, refused) in [
            ("ours.db", "", None),
            (
                "newer.db",
                "PRAGMA user_version = 3;",
                Some("has schema version 3"),
            ),
            (
                "foreign.db",
                "PRAGMA application_id = 7;",
                Some("application_id 0x00000007"),
            ),
        ] {
            let path = db.dir.join(name);
            std::fs::copy(db.path(), &path).unwrap();
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(&format!(
                "PRAGMA journal_mode = PERSIST; {before} CREATE TABLE IF NOT EXISTS t (x);
                 DROP TABLE t;"
            ))
            .unwrap();
            conn.close().unwrap();
            assert!(
                std::fs::metadata(db.dir.join(format!("{name}-journal")))
                    .unwrap()
                    .len()
                    > 0
            );
            let files = files_of(&db.dir, name);
            match refused {
                None => {
                    let (conn, _) = open_database(&path, Synchronous::Normal, &no_fault).unwrap();
                    assert_eq!(assert_stamped(&conn), id);
                }
                Some(why) => {
                    let failed =
                        open_database(&path, Synchronous::Normal, &no_fault).expect_err("refused");
                    assert!(failed.contains(why), "{failed}");
                    assert_eq!(files_of(&db.dir, name), files, "{name}");
                }
            }
        }
    }

    /// Review of PR 20: a write-ahead log without its shared-memory index
    /// (copied without it, say). SQLite has to read the log, and makes the
    /// index to do so; the index holds no data. The database file and the
    /// log stay as they were.
    #[test]
    fn a_write_ahead_log_without_its_index_is_kept_and_the_index_may_be_made() {
        let mut db = populated();
        let closed = std::mem::replace(&mut db.conn, Connection::open_in_memory().unwrap());
        closed.close().unwrap();
        let newer = Connection::open(db.path()).unwrap();
        newer
            .set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .unwrap();
        newer
            .execute_batch("PRAGMA wal_autocheckpoint = 0; PRAGMA user_version = 3;")
            .unwrap();
        newer.close().unwrap();
        let copy = db.dir.join("copied.db");
        std::fs::copy(db.path(), &copy).unwrap();
        std::fs::copy(db.dir.join("test.db-wal"), db.dir.join("copied.db-wal")).unwrap();
        let (main, log) = (file_sha(&copy), file_sha(&db.dir.join("copied.db-wal")));
        let failed = open_database(&copy, Synchronous::Normal, &no_fault).expect_err("refused");
        assert!(failed.contains("has schema version 3"), "{failed}");
        assert_eq!(file_sha(&copy), main, "the file is unchanged");
        assert_eq!(
            file_sha(&db.dir.join("copied.db-wal")),
            log,
            "the log is unchanged"
        );
        // What SQLite may do: make the index. Nothing else is there.
        let names: Vec<String> = files_of(&db.dir, "copied.db")
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert!(
            names == ["copied.db", "copied.db-shm", "copied.db-wal"]
                || names == ["copied.db", "copied.db-wal"],
            "{names:?}"
        );
    }

    // -----------------------------------------------------------------------
    // Backup, database check and chat export (F1)

    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::symlink_metadata(path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    }

    /// The backup directories next to the test database.
    fn backup_dirs(dir: &Path) -> Vec<String> {
        names_in(dir)
            .into_iter()
            .filter(|name| name.starts_with(BACKUP_DIR_PREFIX))
            .collect()
    }

    /// What a copy holds, read without changing it.
    fn read_copy(file: &Path) -> (Connection, Vec<Vec<Vec<rusqlite::types::Value>>>) {
        let conn = Connection::open_with_flags(
            immutable_uri(file),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )
        .unwrap();
        let rows = every_row(&conn);
        (conn, rows)
    }

    fn journal_mode(conn: &Connection) -> String {
        conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap()
    }

    fn integrity(conn: &Connection) -> String {
        conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn backup_is_one_private_file_with_the_same_rows_and_marks() {
        let mut db = populated();
        // A status still in memory goes into the copy.
        db.conn
            .execute(
                "INSERT INTO temp.pending_statuses (name, state, description, updated_at)
                 VALUES (?1, 'idle', 'waiting', 9)",
                [BUILDER],
            )
            .unwrap();
        assert!(db.side_file("-wal").unwrap() > 0, "rows still in the log");
        let id = assert_stamped(&db.conn);
        let path = db.path();
        let copy = backup(&mut db.conn, &path, 0).unwrap();
        let live = every_row(&db.conn);
        assert_eq!(
            rows(&db.conn, "SELECT name FROM statuses ORDER BY name").len(),
            2
        );

        let dir = copy.file.parent().unwrap().to_path_buf();
        assert_eq!(dir.parent().unwrap(), db.dir);
        assert!(
            dir.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(BACKUP_DIR_PREFIX)
        );
        assert_eq!(mode_of(&dir), 0o700);
        assert_eq!(mode_of(&copy.file), 0o600);
        assert_eq!(
            names_in(&dir),
            [BACKUP_FILE, BACKUP_MARKER],
            "the copy alone, no -wal or -shm, and the marker"
        );
        let marker = dir.join(BACKUP_MARKER);
        assert_eq!(mode_of(&marker), 0o600);
        assert_eq!(
            std::fs::read(&marker).unwrap(),
            BACKUP_MARKER_TEXT.as_bytes()
        );
        let other = std::fs::File::open(&marker).unwrap();
        assert!(
            !flock_exclusive(&other, false).unwrap(),
            "locked while in use"
        );
        drop(other);
        let bytes = std::fs::read(&copy.file).unwrap();
        assert_eq!(copy.size, bytes.len() as u64);
        assert!(bytes.starts_with(b"SQLite format 3\0"));
        assert_eq!((bytes[18], bytes[19]), (1, 1), "a rollback-journal file");
        assert_eq!(copy.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(copy.installation_id.as_deref(), Some(id.as_str()));

        let (conn, copied) = read_copy(&copy.file);
        assert_eq!(copied, live);
        assert_eq!(journal_mode(&conn), "delete");
        assert_eq!(integrity(&conn), "ok");
        assert_eq!(assert_stamped(&conn), id);
        drop(conn);
        assert_eq!(
            names_in(&dir),
            [BACKUP_FILE, BACKUP_MARKER],
            "reading the copy left nothing"
        );

        drop(copy);
        assert!(!dir.exists());
        assert_eq!(backup_dirs(&db.dir), Vec::<String>::new());
        assert_eq!(every_row(&db.conn), live, "the live database is unchanged");
        assert_eq!(assert_stamped(&db.conn), id);
    }

    /// Every entry under `dir`, links not followed: the relative path and
    /// what it is (the hash of a file, the target of a link, or a directory).
    fn tree(dir: &Path) -> Vec<(String, String)> {
        fn walk(top: &Path, dir: &Path, found: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(top).unwrap().display().to_string();
                let meta = std::fs::symlink_metadata(&path).unwrap();
                if meta.file_type().is_symlink() {
                    let to = std::fs::read_link(&path).unwrap();
                    found.push((name, format!("link to {}", to.display())));
                } else if meta.is_dir() {
                    found.push((name, format!("dir {:o}", meta.permissions().mode() & 0o777)));
                    walk(top, &path, found);
                } else {
                    found.push((name, file_sha(&path)));
                }
            }
        }
        use std::os::unix::fs::PermissionsExt;
        let mut found = Vec::new();
        walk(dir, dir, &mut found);
        found.sort();
        found
    }

    /// A backup directory as a crash leaves it: mode 0700, the marker with
    /// its text and no lock, a partial copy and its journal.
    fn abandoned(parent: &Path, name: &str) -> PathBuf {
        let dir = parent.join(name);
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        std::fs::write(dir.join(BACKUP_MARKER), BACKUP_MARKER_TEXT).unwrap();
        std::fs::write(dir.join(BACKUP_FILE), vec![7u8; 5000]).unwrap();
        std::fs::write(dir.join("backup.db-journal"), b"journal").unwrap();
        dir
    }

    const HEX16: &str = "0123456789abcdef";

    /// Review of PR 21, P1: start-up removed every directory whose name
    /// began with the prefix, with all it held. Now it removes only a
    /// directory that is provably a backup directory of this program that no
    /// running process uses, and in it only the files a backup makes.
    #[test]
    fn start_up_removes_only_abandoned_backup_directories() {
        let db = TestDb::open(Synchronous::Normal);
        let named = |rest: &str| format!("{BACKUP_DIR_PREFIX}{rest}");
        // A genuine leftover of a crash.
        let leftover = abandoned(&db.dir, &named(HEX16));
        // The marker and the copy, but a name `PrivateDir` never makes. No two names
        // differ only in case: on macOS they would be one directory.
        for rest in [
            "manual",
            "ABCDEF0123456789",
            "0123456789abcde",
            "0123456789abcdef0",
        ] {
            abandoned(&db.dir, &named(rest));
        }
        // The right kind of name, but somebody else's directory.
        let plain = db.dir.join(named("aaaaaaaaaaaaaaaa"));
        std::fs::create_dir(&plain).unwrap();
        std::fs::write(plain.join("notes.txt"), b"precious").unwrap();
        let wrong_text = abandoned(&db.dir, &named("bbbbbbbbbbbbbbbb"));
        std::fs::write(wrong_text.join(BACKUP_MARKER), b"something else\n").unwrap();
        let extra_file = abandoned(&db.dir, &named("cccccccccccccccc"));
        std::fs::write(extra_file.join("notes.txt"), b"precious").unwrap();
        let nested = abandoned(&db.dir, &named("dddddddddddddddd"));
        std::fs::create_dir(nested.join("sub")).unwrap();
        std::fs::write(nested.join("sub").join(BACKUP_FILE), b"precious").unwrap();
        let outside = db.dir.join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("data.db"), b"precious").unwrap();
        let linked_copy = abandoned(&db.dir, &named("eeeeeeeeeeeeeeee"));
        std::fs::remove_file(linked_copy.join(BACKUP_FILE)).unwrap();
        std::os::unix::fs::symlink(outside.join("data.db"), linked_copy.join(BACKUP_FILE)).unwrap();
        let linked_marker = abandoned(&db.dir, &named("ffffffffffffffff"));
        std::fs::write(outside.join("marker"), BACKUP_MARKER_TEXT).unwrap();
        std::fs::remove_file(linked_marker.join(BACKUP_MARKER)).unwrap();
        std::os::unix::fs::symlink(outside.join("marker"), linked_marker.join(BACKUP_MARKER))
            .unwrap();
        let open_mode = abandoned(&db.dir, &named("1111111111111111"));
        std::fs::set_permissions(
            &open_mode,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        // A link with the name of a backup directory, to a directory that
        // looks like an abandoned one, and a file with such a name.
        let target = abandoned(&outside, "looks-abandoned");
        std::os::unix::fs::symlink(&target, db.dir.join(named("2222222222222222"))).unwrap();
        std::fs::write(db.dir.join(named("3333333333333333")), b"precious").unwrap();
        // A backup in progress in another running process.
        let active = PrivateDir::create(&db.dir).unwrap();
        std::fs::write(active.path.join(BACKUP_FILE), b"being written").unwrap();

        let before = tree(&db.dir);
        assert_eq!(remove_backup_leftovers(&db.path()), 1);
        assert!(!leftover.exists());
        let under = |path: &str, dir: &str| path == dir || path.starts_with(&format!("{dir}/"));
        let leftover_name = named(HEX16);
        let kept: Vec<(String, String)> = before
            .into_iter()
            .filter(|(path, _)| !under(path, &leftover_name))
            .collect();
        assert_eq!(tree(&db.dir), kept, "everything else byte for byte");
        assert!(active.path.join(BACKUP_FILE).exists());
        assert_eq!(remove_backup_leftovers(&db.path()), 0);
        // Once the other process is done, its directory goes as usual.
        let active_path = active.path.clone();
        drop(active);
        assert!(!active_path.exists());
        assert_eq!(tree(&db.dir), {
            let mut kept = kept;
            let active_name = active_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            kept.retain(|(path, _)| !under(path, &active_name));
            kept
        });
    }

    #[test]
    fn leftover_checks_name_each_reason() {
        let dir = scratch_dir();
        let named = |rest: &str| dir.join(format!("{BACKUP_DIR_PREFIX}{rest}"));
        assert!(is_backup_dir_name(named(HEX16).file_name().unwrap()));
        for rest in [
            "",
            "manual",
            "0123456789ABCDEF",
            "0123456789abcde",
            "0123456789abcdef0",
            "0123456789abcdeg",
        ] {
            assert!(
                !is_backup_dir_name(named(rest).file_name().unwrap()),
                "{rest}"
            );
        }
        let plain = named("aaaaaaaaaaaaaaaa");
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&plain)
            .unwrap();
        assert_eq!(
            remove_leftover(&plain).unwrap(),
            Leftover::Kept("it has no backup marker")
        );
        let extra = abandoned(&dir, "extra");
        std::fs::write(extra.join("x"), b"x").unwrap();
        assert_eq!(
            remove_leftover(&extra).unwrap(),
            Leftover::Kept("it holds files a backup does not make")
        );
        let held = PrivateDir::create(&dir).unwrap();
        assert_eq!(remove_leftover(&held.path).unwrap(), Leftover::InUse);
        let gone = abandoned(&dir, "gone");
        assert_eq!(remove_leftover(&gone).unwrap(), Leftover::Removed);
        drop(held);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The directory of a backup that ends keeps what a backup does not make.
    #[test]
    fn a_finished_backup_removes_only_its_own_files() {
        let dir = scratch_dir();
        let made = PrivateDir::create(&dir).unwrap();
        let path = made.path.clone();
        std::fs::write(path.join(BACKUP_FILE), b"copy").unwrap();
        std::fs::write(path.join("backup.db-journal"), b"journal").unwrap();
        drop(made);
        assert!(!path.exists());
        let made = PrivateDir::create(&dir).unwrap();
        let path = made.path.clone();
        std::fs::write(path.join(BACKUP_FILE), b"copy").unwrap();
        std::fs::write(path.join("unexpected.txt"), b"precious").unwrap();
        let before = tree(&path);
        drop(made);
        assert_eq!(tree(&path), before, "nothing removed");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn failing(code: i32) -> impl Fn(&Connection, &str) -> rusqlite::Result<()> {
        move |_, target| {
            std::fs::write(target, vec![7u8; 100_000]).unwrap();
            Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(code),
                None,
            ))
        }
    }

    #[test]
    fn failed_backup_leaves_no_directory() {
        let mut db = populated();
        let path = db.path();
        let full = backup_with(&mut db.conn, &path, 0, &failing(rusqlite::ffi::SQLITE_FULL))
            .err()
            .unwrap();
        assert_eq!(full.status, StatusCode::INSUFFICIENT_STORAGE);
        assert!(
            full.message
                .starts_with("not enough free space on the server disk for a backup")
        );
        assert_eq!(backup_dirs(&db.dir), Vec::<String>::new());

        let other = backup_with(
            &mut db.conn,
            &path,
            0,
            &failing(rusqlite::ffi::SQLITE_IOERR),
        )
        .err()
        .unwrap();
        assert_eq!(other.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(backup_dirs(&db.dir), Vec::<String>::new());

        // No room for the copy and the margin: nothing is made at all.
        let made = std::cell::Cell::new(false);
        let no_room = backup_with(&mut db.conn, &path, u64::MAX / 2, &|_, _| {
            made.set(true);
            Ok(())
        })
        .err()
        .unwrap();
        assert_eq!(no_room.status, StatusCode::INSUFFICIENT_STORAGE);
        assert!(!made.get());
        assert_eq!(backup_dirs(&db.dir), Vec::<String>::new());

        // A directory that cannot be written to (as root, a path under a
        // file stands in for it).
        let not_a_dir = db.dir.join("plain-file");
        std::fs::write(&not_a_dir, b"x").unwrap();
        let unwritable = backup(&mut db.conn, &not_a_dir.join("test.db"), 0)
            .err()
            .unwrap();
        assert_eq!(unwritable.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            unwritable.message,
            "temporary storage error, try again later"
        );
        assert_eq!(backup_dirs(&db.dir), Vec::<String>::new());
    }

    #[test]
    fn backup_file_copies_a_database_in_use_with_its_log() {
        let db = populated();
        assert!(
            db.side_file("-wal").unwrap() > 0,
            "committed rows still in the log"
        );
        let live = every_row(&db.conn);
        let id = assert_stamped(&db.conn);
        let output = db.dir.join("copy.db");
        let made = backup_file(&db.path(), &output).unwrap();
        assert_eq!(
            made,
            BackupSummary {
                bytes: std::fs::metadata(&output).unwrap().len(),
                schema_version: CURRENT_SCHEMA_VERSION,
                installation_id: Some(id.clone()),
            }
        );
        assert_eq!(mode_of(&output), 0o600);
        assert_eq!(files_of(&db.dir, "copy.db").len(), 1, "a single file");
        let (conn, copied) = read_copy(&output);
        assert_eq!(copied, live);
        assert_eq!(journal_mode(&conn), "delete");
        assert_eq!(integrity(&conn), "ok");
        drop(conn);
        assert_eq!(every_row(&db.conn), live);

        // Never over anything that is there.
        let sha = file_sha(&output);
        let again = backup_file(&db.path(), &output).unwrap_err();
        assert!(again.contains("already exists"), "{again}");
        assert_eq!(file_sha(&output), sha);
        let failed = backup_file(&db.path(), &db.dir).unwrap_err();
        assert!(failed.contains("already exists"), "{failed}");
        let dangling = db.dir.join("dangling.db");
        std::os::unix::fs::symlink(db.dir.join("nowhere.db"), &dangling).unwrap();
        let failed = backup_file(&db.path(), &dangling).unwrap_err();
        assert!(failed.contains("already exists"), "{failed}");
        assert!(!db.dir.join("nowhere.db").exists());
        let failed = backup_file(&db.path(), &db.path()).unwrap_err();
        assert!(failed.contains("already exists"), "{failed}");
        // A side file that is not there yet.
        let journal = db.dir.join("test.db-journal");
        let failed = backup_file(&db.path(), &journal).unwrap_err();
        assert!(failed.contains("or one of its side files"), "{failed}");
        assert!(!journal.exists());
        let relative = db.dir.join(".").join("test.db-journal");
        assert!(backup_file(&db.path(), &relative).is_err());
        assert!(!journal.exists());
        assert_eq!(every_row(&db.conn), live);
    }

    #[test]
    fn backup_file_refuses_what_the_server_would_not_open() {
        let db = populated();
        let output = db.dir.join("copy.db");
        let missing = db.dir.join("missing.db");
        let failed = backup_file(&missing, &output).unwrap_err();
        assert!(failed.contains("does not exist"), "{failed}");
        assert!(!missing.exists() && !output.exists());
        let empty = db.dir.join("empty.db");
        std::fs::write(&empty, b"").unwrap();
        let failed = backup_file(&empty, &output).unwrap_err();
        assert!(failed.contains("is empty"), "{failed}");
        assert!(!output.exists());

        db.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
        for (name, change, expected) in [
            (
                "newer.db",
                "PRAGMA user_version = 3;",
                "has schema version 3",
            ),
            (
                "foreign.db",
                "PRAGMA application_id = 305419896;",
                "is not a WireRoost database",
            ),
        ] {
            let source = db.dir.join(name);
            std::fs::copy(db.path(), &source).unwrap();
            let conn = Connection::open(&source).unwrap();
            conn.execute_batch(&format!("PRAGMA journal_mode = DELETE; {change}"))
                .unwrap();
            conn.close().unwrap();
            let files = files_of(&db.dir, name);
            assert_eq!(files.len(), 1);
            let failed = backup_file(&source, &output).unwrap_err();
            assert!(failed.contains(expected), "{name}: {failed}");
            assert_eq!(files_of(&db.dir, name), files, "{name}: byte for byte");
            assert!(!output.exists());
        }
    }

    #[test]
    fn backup_file_and_check_db_name_the_lock_of_an_exclusive_server() {
        let db = populated();
        db.conn
            .execute_batch("PRAGMA locking_mode = EXCLUSIVE; INSERT INTO statuses VALUES ('x', 'idle', '', 1);")
            .unwrap();
        let output = db.dir.join("copy.db");
        for failed in [
            backup_file(&db.path(), &output).unwrap_err(),
            check_db(&db.path(), false).unwrap_err(),
        ] {
            assert!(
                failed.contains("is locked: the running server holds it exclusively")
                    && failed.contains("GET /backup"),
                "{failed}"
            );
        }
        assert!(!output.exists());
        assert_eq!(backup_dirs(&db.dir), Vec::<String>::new());
    }

    #[test]
    fn check_db_accepts_a_backup_and_an_older_database() {
        let db = populated();
        let id = assert_stamped(&db.conn);
        let output = db.dir.join("copy.db");
        backup_file(&db.path(), &output).unwrap();
        let sha = file_sha(&output);
        let line = check_db(&output, false).unwrap();
        assert_eq!(
            line,
            format!(
                "OK: {} is a WireRoost database (schema version {CURRENT_SCHEMA_VERSION}, \
                 installation {id}, 3 messages in 2 chats)",
                output.display()
            )
        );
        assert_eq!(
            check_db(&output, true).unwrap(),
            format!(
                "OK: {} is a standalone WireRoost database file (schema version \
                 {CURRENT_SCHEMA_VERSION}, installation {id}, 3 messages in 2 chats)",
                output.display()
            )
        );
        assert_eq!(files_of(&db.dir, "copy.db"), [("copy.db".into(), sha)]);
        // The live database itself, with its log, works too.
        assert!(check_db(&db.path(), false).unwrap().starts_with("OK: "));

        let older = db.dir.join("older.db");
        std::fs::copy(&output, &older).unwrap();
        let conn = Connection::open(&older).unwrap();
        make_pre_d1(&conn);
        conn.close().unwrap();
        let sha = file_sha(&older);
        let line = check_db(&older, false).unwrap();
        assert_eq!(
            check_db(&older, true).unwrap(),
            line.replacen(
                "a WireRoost database",
                "a standalone WireRoost database file",
                1
            )
        );
        assert!(
            line.contains("(schema version 0, installation none, 3 messages in 2 chats)")
                && line.contains(
                    "stamps it with schema version 2 and an installation ID on its first start"
                ),
            "{line}"
        );
        assert_eq!(files_of(&db.dir, "older.db"), [("older.db".into(), sha)]);
    }

    #[test]
    fn check_db_refuses_and_changes_nothing() {
        let db = populated();
        db.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
        let output = db.dir.join("copy.db");
        backup_file(&db.path(), &output).unwrap();
        let variant = |name: &str, change: &str| {
            let path = db.dir.join(name);
            std::fs::copy(&output, &path).unwrap();
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(change).unwrap();
            conn.close().unwrap();
            path
        };
        let newer = variant("newer.db", "PRAGMA user_version = 3;");
        let foreign = variant("foreign.db", "PRAGMA application_id = 305419896;");
        // Bytes changed inside: the pages of a large message.
        let corrupt = variant(
            "corrupt.db",
            "INSERT INTO messages (chat, sender, kind, ts, body, size)
             VALUES ('c', 'x', 'message', '2026-01-01T00:00:00Z', zeroblob(20000), 20000);",
        );
        let mut bytes = std::fs::read(&corrupt).unwrap();
        let page = 4096;
        let end = bytes.len();
        for b in &mut bytes[end - 3 * page..end - 2 * page] {
            *b = 0xa5;
        }
        std::fs::write(&corrupt, &bytes).unwrap();
        let not_sqlite = db.dir.join("text.db");
        std::fs::write(
            &not_sqlite,
            "just some text, long enough to be read as a header ".repeat(4),
        )
        .unwrap();
        let hot = crashed_copy(&db, "hot.db", "", CUT_OFF);
        for (path, expected) in [
            (&newer, "has schema version 3"),
            (&foreign, "is not a WireRoost database"),
            (&corrupt, ""),
            (&not_sqlite, "could not read the database"),
            (&hot, "with a transaction that a crash left unfinished"),
            (&db.dir.join("missing.db"), "does not exist"),
        ] {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let files = files_of(&db.dir, &name);
            let failed = check_db(path, false).unwrap_err();
            assert!(failed.contains(expected), "{name}: {failed}");
            // A hot journal is a side file: the standalone check stops there.
            let expected = if path == &hot {
                "not a standalone backup"
            } else {
                expected
            };
            let failed = check_db(path, true).unwrap_err();
            assert!(failed.contains(expected), "{name} standalone: {failed}");
            assert_eq!(files_of(&db.dir, &name), files, "{name}: unchanged");
        }
    }

    fn export(db: &mut TestDb, chat: &str, format: ExportFormat) -> String {
        export_chat(&mut db.conn, chat, format, "2026-12-21T10:00:00Z").unwrap()
    }

    #[test]
    fn export_has_every_message_whole_and_reads_only() {
        let mut db = TestDb::open(Synchronous::Normal);
        let fenced = "## Not a heading of the export\n```rust\nfn main() {}\n```\nend";
        let large = "x".repeat(70 * 1024);
        let a = db.send(db.message("c", LAB, fenced));
        let b = db.send(to(db.message("c", BUILDER, &large), LAB));
        let c = db.send(db.message("c", LAB, ""));
        db.send(db.message("other", LAB, "elsewhere"));
        ack(&mut db.conn, "c", LAB, a).unwrap();
        let before = every_row(&db.conn);

        let markdown = export(&mut db, "c", ExportFormat::Markdown);
        let ts = |id: i64| -> String {
            db.conn
                .query_row("SELECT ts FROM messages WHERE id = ?1", [id], |r| r.get(0))
                .unwrap()
        };
        let expected = format!(
            "# Chat c\n\nExported: 2026-12-21T10:00:00Z by WireRoost {version}\nMessages: 3\n\
             \n## #{a} from={LAB} type=message ts={ta}\n\n````text\n{fenced}\n````\n\
             \n## #{b} from={BUILDER} to={LAB} type=message ts={tb}\n\n```text\n{large}\n```\n\
             \n## #{c} from={LAB} type=message ts={tc}\n\n```text\n```\n",
            version = env!("CARGO_PKG_VERSION"),
            ta = ts(a),
            tb = ts(b),
            tc = ts(c),
        );
        assert_eq!(markdown, expected);

        let jsonl = export(&mut db, "c", ExportFormat::Jsonl);
        let lines: Vec<serde_json::Value> = jsonl
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(jsonl.ends_with('\n'));
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1]["id"], b);
        assert_eq!(lines[1]["to"], LAB);
        assert_eq!(lines[1]["text"], large.as_str());
        assert_eq!(lines[0]["text"], fenced);
        for line in &lines {
            assert_eq!(line["truncated"], false);
            assert!(
                line.get("size").is_none() && line.get("url").is_none(),
                "{line}"
            );
        }

        let missing = export_chat(&mut db.conn, "nope", ExportFormat::Jsonl, "t")
            .err()
            .unwrap();
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        assert_eq!(missing.message, "chat 'nope' does not exist");
        assert_eq!(
            every_row(&db.conn),
            before,
            "no cursor moved, nothing written"
        );
    }

    /// Review of PR 21, P2: `file:copy.db` and `:memory:` were names that
    /// SQLite read as a URI and as a database in memory, while the file made
    /// with mode 0600 stayed empty, and the command said it had written a
    /// backup. Now every OUTPUT is a plain path: exactly that file is made,
    /// with the copy in it, and nothing under another name.
    #[test]
    fn backup_file_writes_exactly_the_named_file() {
        let db = populated();
        let live = every_row(&db.conn);
        let id = assert_stamped(&db.conn);
        let out = db.dir.join("out");
        std::fs::create_dir(&out).unwrap();
        std::fs::create_dir(out.join("sub")).unwrap();
        let names = [
            "file:copy.db",
            "file::memory:",
            ":memory:",
            "a?mode=ro.db",
            "a#b.db",
            "100%25.db",
            "with space.db",
            "file:with space?x=1#y",
            "sub/nested.db",
            "./dot.db",
        ];
        let mut expected = vec!["sub".to_owned()];
        for name in names {
            let made = backup_file_from(&db.path(), Path::new(name), &out)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let file = out.join(name);
            let meta = std::fs::symlink_metadata(&file).unwrap();
            assert!(meta.is_file() && meta.len() > 0, "{name}");
            assert_eq!(made.bytes, meta.len(), "{name}");
            assert_eq!(made.installation_id.as_deref(), Some(id.as_str()), "{name}");
            assert_eq!(mode_of(&file), 0o600, "{name}");
            let (conn, copied) = read_copy(&file);
            assert_eq!(copied, live, "{name}");
            assert_eq!(integrity(&conn), "ok");
            match name.split_once('/') {
                Some(("sub", rest)) => {
                    assert_eq!(names_in(&out.join("sub")), [rest]);
                }
                Some((".", rest)) => expected.push(rest.to_owned()),
                _ => expected.push(name.to_owned()),
            }
        }
        expected.sort();
        assert_eq!(names_in(&out), expected, "nothing under another name");

        // An absolute path, and one through a linked directory.
        let absolute = out.join("absolute.db");
        backup_file_from(&db.path(), &absolute, Path::new("/nonexistent")).unwrap();
        assert_eq!(read_copy(&absolute).1, live);
        let real = db.dir.join("real-dir");
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, db.dir.join("linked-dir")).unwrap();
        backup_file_from(&db.path(), Path::new("linked-dir/through.db"), &db.dir).unwrap();
        assert_eq!(names_in(&real), ["through.db"]);
        assert_eq!(read_copy(&real.join("through.db")).1, live);
        assert_eq!(backup_dirs(&out), Vec::<String>::new());
        assert_eq!(backup_dirs(&real), Vec::<String>::new());
        assert_eq!(every_row(&db.conn), live);

        // What is not a name of a new file is refused before anything is made.
        let before = tree(&out);
        for name in [
            "",
            ".",
            "..",
            "sub/",
            "new/",
            "sub/.",
            "missing-dir/x.db",
            "/",
        ] {
            let failed = backup_file_from(&db.path(), Path::new(name), &out).unwrap_err();
            assert!(
                failed.contains("is not a file name")
                    || failed.contains("cannot be used")
                    || failed.contains("already exists"),
                "{name:?}: {failed}"
            );
        }
        assert_eq!(tree(&out), before);
    }

    /// Review of PR 21, P2: an OUTPUT-wal or OUTPUT-journal that was there
    /// before was deleted by the backup, and an OUTPUT-shm was left next to
    /// the new copy. Now any of OUTPUT, OUTPUT-wal, OUTPUT-shm or
    /// OUTPUT-journal, in any form, makes the backup stop before it starts.
    #[test]
    fn backup_file_never_touches_what_is_at_the_destination() {
        let db = populated();
        let live = every_row(&db.conn);
        let out = db.dir.join("out");
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join("existing-target"), b"target").unwrap();
        let kinds = ["file", "empty", "dir", "link", "dangling"];
        for suffix in ["", "-wal", "-shm", "-journal"] {
            for kind in kinds {
                let output = out.join(format!("copy-{kind}{}.db", suffix.replace('-', "_")));
                let taken = with_suffix(&output, suffix);
                match kind {
                    "file" => std::fs::write(&taken, format!("precious {suffix}")).unwrap(),
                    "empty" => std::fs::write(&taken, b"").unwrap(),
                    "dir" => std::fs::create_dir(&taken).unwrap(),
                    "link" => {
                        std::os::unix::fs::symlink(out.join("existing-target"), &taken).unwrap()
                    }
                    _ => std::os::unix::fs::symlink(out.join("nowhere"), &taken).unwrap(),
                }
                let before = tree(&out);
                let failed = backup_file_from(&db.path(), &output, &out).unwrap_err();
                assert!(
                    failed.contains("already exists"),
                    "{kind}{suffix}: {failed}"
                );
                if !suffix.is_empty() {
                    assert!(
                        failed.contains(&taken.display().to_string())
                            && failed.contains("choose another name or another directory"),
                        "{failed}"
                    );
                    assert!(
                        std::fs::symlink_metadata(&output).is_err(),
                        "{kind}{suffix}"
                    );
                }
                assert_eq!(tree(&out), before, "{kind}{suffix}: everything as it was");
            }
        }
        assert!(!out.join("nowhere").exists());
        assert_eq!(every_row(&db.conn), live, "the source is unchanged");
    }

    /// Every table of a database, with its definition and its rows.
    fn whole(conn: &Connection) -> Vec<(String, String, Vec<Vec<rusqlite::types::Value>>)> {
        let tables: Vec<(String, String)> = conn
            .prepare("SELECT name, coalesce(sql, '') FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        tables
            .into_iter()
            .map(|(name, sql)| {
                let held = rows(conn, &format!("SELECT * FROM {name} ORDER BY 1, 2"));
                (name, sql, held)
            })
            .collect()
    }

    /// A copy of the closed database `from` with `change` made to it.
    fn changed_copy(from: &Path, to: &Path, change: &str) {
        std::fs::copy(from, to).unwrap();
        let conn = Connection::open(to).unwrap();
        conn.execute_batch(change).unwrap();
        conn.close().unwrap();
    }

    const TO_PRE_D1: &str = "DROP TABLE meta; PRAGMA application_id = 0; PRAGMA user_version = 0;";
    /// What makes a stamped database one of the 0.1.0 prototype.
    const TO_PROTOTYPE: &str = "DROP TABLE meta; DROP TABLE statuses; DROP TABLE chats;
         DROP INDEX messages_requests; DROP INDEX messages_replies;
         ALTER TABLE cursors DROP COLUMN start_id;
         ALTER TABLE cursors DROP COLUMN skipped;
         ALTER TABLE cursors DROP COLUMN skipped_to;
         PRAGMA application_id = 0; PRAGMA user_version = 0;";

    /// Every backup is one that `check-db --standalone` accepts, with the
    /// schema version, the installation ID and the rows of its source: from
    /// the command line and as the server makes it.
    #[test]
    fn every_initialized_database_gives_a_backup_the_standalone_check_accepts() {
        let db = populated();
        let base = db.dir.join("base.db");
        backup_file(&db.path(), &base).unwrap();
        let empty = db.dir.join("no-messages.db");
        let (conn, _) = open_database(&empty, Synchronous::Normal, &no_fault).unwrap();
        conn.close().unwrap();
        let counts = ["0 messages in 0 chats", "3 messages in 2 chats"];
        for (name, from, change, version, has_id, count) in [
            ("no-messages", &empty, "", 2, true, counts[0]),
            ("no-messages-pre-d1", &empty, TO_PRE_D1, 0, false, counts[0]),
            ("populated", &base, "", 2, true, counts[1]),
            ("version-1", &base, TO_V1, 1, true, counts[1]),
            ("pre-d1", &base, TO_PRE_D1, 0, false, counts[1]),
            ("prototype", &base, TO_PROTOTYPE, 0, false, counts[1]),
            // Work a full disk put off: indexes, the statuses table, the ID.
            (
                "deferred",
                &base,
                "DROP TABLE statuses; DROP INDEX messages_requests; DELETE FROM meta;",
                2,
                false,
                counts[1],
            ),
        ] {
            let source = db.dir.join(format!("{name}-in.db"));
            changed_copy(from, &source, change);
            let files = files_of(&db.dir, &format!("{name}-in.db"));
            let mut conn = Connection::open(&source).unwrap();
            let identity = read_identity(&conn).unwrap();
            assert_eq!(
                (identity.schema_version, identity.installation_id.is_some()),
                (version, has_id),
                "{name}"
            );
            let held = whole(&conn);
            let checked = |copy: &Path, made: (i32, Option<String>)| {
                let line = check_db(copy, true).unwrap_or_else(|e| panic!("{name}: {e}"));
                assert!(line.contains(count), "{name}: {line}");
                assert_eq!(
                    made,
                    (version, identity.installation_id.clone()),
                    "{name}: the summary"
                );
                let (copied, _) = Connection::open_with_flags(
                    immutable_uri(copy),
                    OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
                )
                .map(|conn| (whole(&conn), conn))
                .unwrap();
                assert_eq!(copied, held, "{name}: the data");
            };

            let output = db.dir.join(format!("{name}-out.db"));
            let made = backup_file(&source, &output).unwrap_or_else(|e| panic!("{name}: {e}"));
            checked(&output, (made.schema_version, made.installation_id));

            let made = backup(&mut conn, &source, 0).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            checked(
                &made.file,
                (made.schema_version, made.installation_id.clone()),
            );
            drop(made);
            conn.close().unwrap();
            assert_eq!(
                files_of(&db.dir, &format!("{name}-in.db")),
                files,
                "{name}: the source stays as it was"
            );
            assert_eq!(backup_dirs(&db.dir), Vec::<String>::new(), "{name}");
        }
    }

    /// Review of PR 21: an SQLite file without tables passed for a new
    /// database, and its "backup" was one that `check-db` refused.
    #[test]
    fn a_database_that_is_not_initialized_gives_no_backup() {
        let db = populated();
        let base = db.dir.join("base.db");
        backup_file(&db.path(), &base).unwrap();
        let file = |name: &str| db.dir.join(name);
        std::fs::write(file("zero-in.db"), b"").unwrap();
        let conn = Connection::open(file("vacuumed-in.db")).unwrap();
        conn.execute_batch("VACUUM;").unwrap();
        conn.close().unwrap();
        assert_eq!(
            std::fs::metadata(file("vacuumed-in.db")).unwrap().len(),
            4096
        );
        let conn = Connection::open(file("dropped-in.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE t (id INTEGER PRIMARY KEY AUTOINCREMENT, x); INSERT INTO t (x) VALUES (1);
             DROP TABLE t;",
        )
        .unwrap();
        conn.close().unwrap();
        let conn = Connection::open(file("foreign-in.db")).unwrap();
        conn.execute_batch("CREATE TABLE songs (title TEXT); INSERT INTO songs VALUES ('x');")
            .unwrap();
        conn.close().unwrap();
        changed_copy(&base, &file("newer-in.db"), "PRAGMA user_version = 3;");

        let uninitialized = "is an uninitialized SQLite database: it has no tables";
        for (name, expected) in [
            ("missing", "does not exist"),
            ("zero", "is empty"),
            ("vacuumed", uninitialized),
            ("dropped", uninitialized),
            ("foreign", "is not a WireRoost database"),
            ("newer", "has schema version 3"),
        ] {
            let source = file(&format!("{name}-in.db"));
            let before = tree(&db.dir);
            let output = file("out.db");
            for failed in [
                backup_file(&source, &output).unwrap_err(),
                check_db(&source, false).unwrap_err(),
                check_db(&source, true).unwrap_err(),
            ] {
                assert!(failed.contains(expected), "{name}: {failed}");
                assert!(!failed.contains("no such table"), "{name}: {failed}");
            }
            assert_eq!(tree(&db.dir), before, "{name}: nothing made or changed");
        }

        // The server's own copy is held to the same.
        for name in ["vacuumed", "dropped"] {
            let source = file(&format!("{name}-in.db"));
            let mut conn = Connection::open(&source).unwrap();
            let before = tree(&db.dir);
            let failed = backup(&mut conn, &source, 0).err().unwrap();
            assert_eq!(failed.status, StatusCode::SERVICE_UNAVAILABLE, "{name}");
            assert_eq!(tree(&db.dir), before, "{name}: nothing made or changed");
        }

        // `serve` still makes a new database of each empty one.
        for name in ["zero", "vacuumed", "dropped"] {
            let source = file(&format!("{name}-in.db"));
            let (conn, unfinished) =
                open_database(&source, Synchronous::Normal, &no_fault).unwrap();
            assert!(!unfinished, "{name}");
            assert_stamped(&conn);
            conn.close().unwrap();
            assert!(check_db(&source, true).is_ok(), "{name}");
        }
    }

    /// `VACUUM INTO` copies an index as it is: a damaged one gives a copy
    /// that `check-db` refuses, so it is no backup.
    #[test]
    fn a_damaged_index_gives_no_backup() {
        let db = populated();
        let source = db.dir.join("damaged-in.db");
        backup_file(&db.path(), &source).unwrap();
        // An index that lacks a row of its table: hidden while the row goes in.
        let conn = Connection::open(&source).unwrap();
        conn.execute_batch(
            "CREATE TABLE hidden AS SELECT * FROM sqlite_master WHERE name = 'messages_chat_id';
             PRAGMA writable_schema = ON;
             DELETE FROM sqlite_master WHERE name = 'messages_chat_id';",
        )
        .unwrap();
        conn.close().unwrap();
        let conn = Connection::open(&source).unwrap();
        conn.execute_batch(
            "INSERT INTO messages (chat, sender, kind, ts, body, size)
             VALUES ('c', 'x', 'message', '2026-01-01T00:00:00Z', 'late', 4);
             PRAGMA writable_schema = ON;
             INSERT INTO sqlite_master SELECT * FROM hidden;
             PRAGMA writable_schema = OFF;",
        )
        .unwrap();
        conn.close().unwrap();
        let mut conn = Connection::open(&source).unwrap();
        conn.execute_batch("DROP TABLE hidden;").unwrap();
        assert_ne!(integrity(&conn), "ok");
        assert_eq!(classify(&conn), Ok(None));

        let before = tree(&db.dir);
        let failed = backup_file(&source, &db.dir.join("out.db")).unwrap_err();
        assert!(
            failed.contains("failed its check: PRAGMA integrity_check found problems: "),
            "{failed}"
        );
        assert_eq!(tree(&db.dir), before, "nothing made or changed");
        let failed = backup(&mut conn, &source, 0).err().unwrap();
        assert_eq!(failed.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(tree(&db.dir), before, "nothing made or changed");
    }

    /// The copy goes in place by a hard link, which fails when the name was
    /// taken in the meantime; the private directory then goes, and the file
    /// that took the name stays as it is.
    #[test]
    fn publication_never_replaces_a_file() {
        let dir = scratch_dir();
        let made = PrivateDir::create(&dir).unwrap();
        let copy = made.path.join(BACKUP_FILE);
        std::fs::write(&copy, b"the copy").unwrap();
        for (name, prepare) in [("file.db", 0), ("dangling.db", 1)] {
            let target = dir.join(name);
            if prepare == 0 {
                std::fs::write(&target, b"was there first").unwrap();
            } else {
                std::os::unix::fs::symlink(dir.join("nowhere"), &target).unwrap();
            }
            let before = tree(&dir);
            let armed = interrupt::Armed::new(None);
            let failed = publish(&copy, &target, &target, &armed).unwrap_err();
            assert!(failed.contains("already exists"), "{failed}");
            assert_eq!(tree(&dir), before);
        }
        let path = made.path.clone();
        drop(made);
        assert!(!path.exists());
        assert_eq!(names_in(&dir), ["dangling.db", "file.db"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A copy of the database with a write-ahead log that holds one more
    /// committed message, as a backup file opened by mistake in WAL mode and
    /// then cut off leaves it.
    fn with_newer_log(source: &Path, copy: &Path) {
        let work = copy.with_extension("work");
        std::fs::copy(source, &work).unwrap();
        let conn = Connection::open(&work).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
             INSERT INTO messages (chat, sender, kind, ts, body, size)
             VALUES ('c', 'x', 'message', '2026-12-21T00:00:00Z', 'only in the log', 15);",
        )
        .unwrap();
        std::fs::copy(&work, copy).unwrap();
        std::fs::copy(with_suffix(&work, "-wal"), with_suffix(copy, "-wal")).unwrap();
        drop(conn);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(with_suffix(&work, suffix));
        }
    }

    /// Review of PR 21, P2: check-db read a backup together with a `-wal`
    /// next to it, so it reported a state that a restore of the file alone
    /// does not install. `--standalone` reads the file alone or refuses.
    #[test]
    fn standalone_check_reads_the_backup_alone() {
        let db = populated();
        let backups = db.dir.join("backups");
        std::fs::create_dir(&backups).unwrap();
        let backup = backups.join("backup.db");
        backup_file(&db.path(), &backup).unwrap();
        assert!(
            check_db(&backup, true)
                .unwrap()
                .contains("3 messages in 2 chats")
        );

        // A log with one more message: the live check counts it, the
        // standalone check refuses, both leave every file as it was.
        let logged = backups.join("logged.db");
        with_newer_log(&backup, &logged);
        let files = files_of(&backups, "logged.db");
        assert_eq!(files.len(), 2, "{files:?}");
        assert!(
            check_db(&logged, false)
                .unwrap()
                .contains("4 messages in 2 chats")
        );
        // Reading the log may make its index, as it does for a server.
        let _ = std::fs::remove_file(with_suffix(&logged, "-shm"));
        assert_eq!(files_of(&backups, "logged.db"), files);
        let failed = check_db(&logged, true).unwrap_err();
        assert!(
            failed.starts_with(&format!(
                "not a standalone backup: {}-wal exists next to it",
                logged.display()
            )) && failed.contains("not what a restore of this file installs"),
            "{failed}"
        );
        assert_eq!(files_of(&backups, "logged.db"), files);

        // Any side file, empty or a dangling link, and also next to the file
        // a link leads to.
        for (suffix, kind) in [
            ("-shm", "empty"),
            ("-journal", "empty"),
            ("-wal", "dangling"),
            ("-journal", "file"),
        ] {
            let path = backups.join(format!("side{suffix}-{kind}.db"));
            std::fs::copy(&backup, &path).unwrap();
            let side = with_suffix(&path, suffix);
            match kind {
                "empty" => std::fs::write(&side, b"").unwrap(),
                "file" => std::fs::write(&side, b"not a journal").unwrap(),
                _ => std::os::unix::fs::symlink(backups.join("nowhere"), &side).unwrap(),
            }
            let before = tree(&backups);
            let failed = check_db(&path, true).unwrap_err();
            assert!(
                failed.starts_with("not a standalone backup: "),
                "{suffix} {kind}: {failed}"
            );
            assert_eq!(tree(&backups), before);
        }
        let link = db.dir.join("link-to-logged.db");
        std::os::unix::fs::symlink(&logged, &link).unwrap();
        let failed = check_db(&link, true).unwrap_err();
        assert!(
            failed.contains(&format!("{}-wal exists", logged.display())),
            "{failed}"
        );
        let link = db.dir.join("link-to-backup.db");
        std::os::unix::fs::symlink(&backup, &link).unwrap();
        assert!(check_db(&link, true).is_ok());

        // A damaged backup.
        let damaged = backups.join("damaged.db");
        let mut bytes = std::fs::read(&backup).unwrap();
        bytes[100..300].fill(0xa5);
        std::fs::write(&damaged, &bytes).unwrap();
        let sha = file_sha(&damaged);
        assert!(check_db(&damaged, true).is_err());
        assert!(check_db(&damaged, false).is_err());
        assert_eq!(file_sha(&damaged), sha);

        // The live database, with its log, is for the normal check only.
        assert!(check_db(&db.path(), false).is_ok());
        assert!(
            check_db(&db.path(), true)
                .unwrap_err()
                .starts_with("not a standalone backup: ")
        );
    }

    /// What the standalone check reports is what a restore installs: the
    /// file put in place of a database, side files gone, opened by a server.
    #[test]
    fn a_checked_backup_restores_to_the_state_it_was_checked_in() {
        let db = populated();
        let backup = db.dir.join("checked.db");
        backup_file(&db.path(), &backup).unwrap();
        let line = check_db(&backup, true).unwrap();
        let checked = read_copy(&backup).1;
        let restore = db.dir.join("restore");
        std::fs::create_dir(&restore).unwrap();
        let target = restore.join("wireroost.db");
        std::fs::copy(&backup, &target).unwrap();
        let (conn, unfinished) = open_database(&target, Synchronous::Normal, &no_fault).unwrap();
        assert!(!unfinished);
        assert_eq!(every_row(&conn), checked);
        let identity = read_identity(&conn).unwrap();
        assert!(
            line.contains(&format!(
                "installation {}, 3 messages in 2 chats",
                identity.installation_id.unwrap()
            )),
            "{line}"
        );
        // The same file with a stale log of another state is refused before
        // the restore, so that state can never be the one that was checked.
        drop(conn);
        let stale = db.dir.join("stale.db");
        with_newer_log(&backup, &stale);
        assert!(check_db(&stale, true).is_err());
    }

    // -----------------------------------------------------------------------
    // Bounds on what one participant can make the server do

    /// A waiting caller's look goes through the chats that got a message
    /// since its last one, and through no other. Whatever happens in
    /// between, it finds what a look through every chat finds.
    #[test]
    fn a_waiting_inbox_finds_what_a_whole_look_finds() {
        let mut db = TestDb::open(Synchronous::Normal);
        let chats = ["a", "b", "b-two", "c", "hidden", "hidden-two"];
        let scopes = [
            ChatScope::All,
            ChatScope::Only(vec!["a".into(), "b*".into()]),
        ];
        // A fixed sequence of numbers that looks random.
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        for (scope, to_me) in [
            (&scopes[0], false),
            (&scopes[0], true),
            (&scopes[1], false),
            (&scopes[1], true),
        ] {
            let look = |db: &mut TestDb, since: Option<i64>| {
                let q = InboxQuery {
                    scope: scope.clone(),
                    reader: LAB.into(),
                    to_me,
                    since,
                };
                inbox(&mut db.conn, &q).expect("the inbox")
            };
            let mut since = None;
            let (mut waited, mut woken) = (0, 0);
            for _ in 0..400 {
                let waiting = look(&mut db, since);
                let whole = look(&mut db, None);
                assert_eq!(waiting.chats, whole.chats, "{scope:?} {to_me} {since:?}");
                assert_eq!(waiting.seen, whole.seen);
                if waiting.chats.is_empty() {
                    // The caller goes on waiting from here.
                    since = Some(waiting.seen);
                    waited += 1;
                } else {
                    // The caller got its answer, reads some of it and asks anew.
                    for found in &waiting.chats {
                        if next(3) > 0 {
                            ack(&mut db.conn, &found.chat, LAB, found.latest_id)
                                .ok()
                                .unwrap();
                        }
                    }
                    since = None;
                    woken += 1;
                }
                let chat = chats[next(chats.len() as u64) as usize];
                match next(10) {
                    0..=3 => {
                        db.send(db.message(chat, BUILDER, "from another"));
                    }
                    4..=5 => {
                        let mut m = db.message(chat, BUILDER, "to the reader");
                        m.recipient = Some(LAB.into());
                        db.send(m);
                    }
                    6 => {
                        db.send(db.message(chat, LAB, "the reader's own"));
                    }
                    7 => {
                        let _ = delete_chat(&mut db.conn, chat);
                    }
                    8 => {
                        // A first read through `/new` gives the reader a position.
                        db.new_for(chat, LAB, StartAt::Tail);
                    }
                    _ => {}
                }
            }
            assert!(waited > 20 && woken > 20, "{waited} {woken}");
        }
    }

    /// The look of a waiting caller costs what the new messages cost, not
    /// what the chats of the server cost: with nothing new in a chat the
    /// caller may use, no chat is gone through at all.
    #[test]
    fn a_waiting_inbox_passes_over_chats_without_news() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..300 {
            db.send(db.message(&format!("old-{i}"), BUILDER, "read long ago"));
            ack(&mut db.conn, &format!("old-{i}"), LAB, i + 1)
                .ok()
                .unwrap();
        }
        let q = |scope: ChatScope, since| InboxQuery {
            scope,
            reader: LAB.into(),
            to_me: false,
            since,
        };
        let only_old = || ChatScope::Only(vec!["old-*".into()]);
        let first = inbox(&mut db.conn, &q(only_old(), None)).ok().unwrap();
        assert!(first.chats.is_empty());
        // A message elsewhere: the caller's list stays empty, and the look
        // moves on past the message without going through the chats.
        db.send(db.message("elsewhere", BUILDER, "not for this caller"));
        let second = inbox(&mut db.conn, &q(only_old(), Some(first.seen)))
            .ok()
            .unwrap();
        assert!(second.chats.is_empty());
        assert!(second.seen > first.seen);
        // Nothing was counted for the reader on the way: the chats were not
        // gone through. (A look through every chat keeps a count per chat
        // with something unread.)
        assert_eq!(db.count("SELECT COUNT(*) FROM temp.inbox_counts"), 0);
        // One message in one of the caller's chats: that chat is the answer.
        db.send(db.message("old-7", BUILDER, "news"));
        let third = inbox(&mut db.conn, &q(only_old(), Some(second.seen)))
            .ok()
            .unwrap();
        assert_eq!(
            third
                .chats
                .iter()
                .map(|c| c.chat.as_str())
                .collect::<Vec<_>>(),
            ["old-7"]
        );
        assert_eq!(db.count("SELECT COUNT(*) FROM temp.inbox_counts"), 1);
    }

    /// Below the free-space threshold a wait in a chat that has no message
    /// leaves nothing behind, on disk or in memory; a chat with messages and
    /// a server with room keep the position as ever.
    #[test]
    fn a_name_without_messages_gets_no_position_on_a_low_disk() {
        let mut db = TestDb::open(Synchronous::Normal);
        db.send(db.message("real", BUILDER, "one"));
        let roomy = db.storage.clone();
        db.storage = Arc::new(Storage {
            dir: db.dir.clone(),
            min_free: u64::MAX,
        });
        assert!(db.storage.space(&db.conn).unwrap().low);
        let positions = |db: &TestDb, chat: &str| {
            db.count(&format!(
                "SELECT COUNT(*) FROM cursors WHERE chat = '{chat}'"
            )) + db.count(&format!(
                "SELECT COUNT(*) FROM temp.pending_cursors WHERE chat = '{chat}'"
            ))
        };
        for _ in 0..3 {
            assert!(db.new_for("ghost", LAB, StartAt::Tail).is_empty());
        }
        assert_eq!(positions(&db, "ghost"), 0);
        assert_eq!(db.new_for("real", LAB, StartAt::Start).items.len(), 1);
        assert_eq!(positions(&db, "real"), 1);
        // With room again the name gets its position, and a message sent
        // afterwards reaches the one who waited.
        db.storage = roomy;
        assert!(db.new_for("ghost", LAB, StartAt::End).is_empty());
        assert_eq!(positions(&db, "ghost"), 1);
        db.send(db.message("ghost", BUILDER, "the first"));
        assert_eq!(db.new_for("ghost", LAB, StartAt::End).items.len(), 1);
    }

    /// Deleting a name that has positions and no messages removes them;
    /// deleting it again finds nothing.
    #[test]
    fn deleting_a_name_without_messages_removes_its_positions() {
        let mut db = TestDb::open(Synchronous::Normal);
        db.new_for("ghost", LAB, StartAt::Tail);
        db.new_for("ghost", BUILDER, StartAt::Tail);
        assert_eq!(
            db.count("SELECT COUNT(*) FROM cursors WHERE chat = 'ghost'"),
            2
        );
        assert_eq!(delete_chat(&mut db.conn, "ghost").ok(), Some(0));
        assert_eq!(db.count("SELECT COUNT(*) FROM cursors"), 0);
        let again = delete_chat(&mut db.conn, "ghost").err().unwrap();
        assert_eq!(again.status, StatusCode::NOT_FOUND);
        assert_eq!(
            delete_chat(&mut db.conn, "never").err().unwrap().message,
            "chat 'never' does not exist"
        );
    }

    /// Deleting a chat does not wait for another program that reads the
    /// database: the log is shortened by a later checkpoint.
    #[test]
    fn deleting_a_chat_does_not_wait_for_a_reader() {
        let mut db = TestDb::open(Synchronous::Normal);
        for _ in 0..20 {
            db.send(db.message("going", BUILDER, &"z".repeat(50_000)));
        }
        let reader =
            Connection::open_with_flags(db.path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let seen: i64 = reader
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(seen, 20);
        let started = std::time::Instant::now();
        assert_eq!(delete_chat(&mut db.conn, "going").ok(), Some(20));
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        // The next statement waits for a lock as long as before.
        let timeout: i64 = db
            .conn
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap();
        assert_eq!(timeout, BUSY_TIMEOUT.as_millis() as i64);
        // The reader still has the chat it began to read.
        let still: i64 = reader
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(still, 20);
    }

    /// One call looks at so many requests and no more; the next call goes
    /// on below them, and the calls together find what one call without the
    /// bound finds.
    #[test]
    fn requests_stop_at_their_budget() {
        let mut db = TestDb::open(Synchronous::Normal);
        let mut open = Vec::new();
        for i in 0..40 {
            let id = db.send(request_to(&db, "a", LAB, None, "a question"));
            // The newest 25 are answered, and every third of the older ones.
            if i >= 15 || i % 3 == 0 {
                db.send(reply(&db, "a", BUILDER, Some(id)));
            } else {
                open.push(id);
            }
        }
        open.reverse();
        let (whole, more) = requests(&mut db.conn, &all_requests()).unwrap();
        assert_eq!(whole.iter().map(|r| r.id).collect::<Vec<_>>(), open);
        assert!(!more);
        for budget in [1, 4, 7, 39, 40, 41, REQUESTS_BUDGET] {
            for limit in [1, 3, MAX_REQUESTS] {
                let (mut before, mut found, mut calls) = (None, Vec::new(), 0);
                loop {
                    let q = RequestsQuery {
                        before,
                        limit,
                        ..all_requests()
                    };
                    let page = requests_within(&mut db.conn, &q, budget).unwrap();
                    assert!(page.requests.len() <= limit);
                    assert_eq!(page.has_more, page.next_before.is_some());
                    found.extend(page.requests.iter().map(|r| r.id));
                    calls += 1;
                    if !page.has_more {
                        break;
                    }
                    assert!(page.next_before < before.or(Some(i64::MAX)), "moves on");
                    before = page.next_before;
                }
                assert_eq!(found, open, "budget {budget}, limit {limit}");
                if budget == 4 && limit == MAX_REQUESTS {
                    // 40 requests, 4 a call: the answered ones cost calls too.
                    assert!(calls >= 10, "{calls}");
                }
            }
        }
        // A call that looked at all it may and found nothing still says where to go on.
        let page = requests_within(&mut db.conn, &all_requests(), 5).unwrap();
        assert!(page.requests.is_empty() && page.has_more);
        assert!(page.next_before.is_some());
    }

    /// Counting the requests of some chats goes through the requests, newest
    /// first, and not through every message of those chats.
    #[test]
    fn requests_of_a_scope_are_counted_through_their_index() {
        let mut db = TestDb::open(Synchronous::Normal);
        for _ in 0..200 {
            db.send(db.message("mine", LAB, "not a request"));
        }
        db.send(request_to(&db, "mine", LAB, None, "a question"));
        for analyzed in [false, true] {
            if analyzed {
                db.conn.execute_batch("ANALYZE").unwrap();
            }
            let plan: Vec<String> = db
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {REQUESTS_IN_CHATS_SQL}"))
                .unwrap()
                .query_map(params![i64::MAX, 5, r#"["mine"]"#], |r| r.get(3))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            let plan = plan.join("\n");
            assert!(
                plan.contains("messages USING") && plan.contains("INDEX messages_requests"),
                "{plan}"
            );
            assert!(
                !plan.contains("messages_chat_id") && !plan.contains("TEMP B-TREE"),
                "{plan}"
            );
        }
    }

    /// The bound says nothing about chats the caller may not use: requests
    /// there neither count nor show in `has_more` and `next_before`.
    #[test]
    fn the_budget_of_requests_counts_only_the_scope() {
        let mut db = TestDb::open(Synchronous::Normal);
        let mine: Vec<i64> = (0..3)
            .map(|_| db.send(request_to(&db, "mine", LAB, None, "a question")))
            .collect();
        for _ in 0..20 {
            db.send(request_to(&db, "hidden", LAB, None, "not for this caller"));
        }
        for chat in [None, Some("mine".to_owned())] {
            let q = RequestsQuery {
                chat,
                scope: ChatScope::Only(vec!["mine".into()]),
                ..all_requests()
            };
            // Exactly as if there were no other chat.
            let page = requests_within(&mut db.conn, &q, 5).unwrap();
            assert_eq!(
                page.requests.iter().map(|r| r.id).collect::<Vec<_>>(),
                [mine[2], mine[1], mine[0]]
            );
            assert_eq!((page.has_more, page.next_before), (false, None));
            let page = requests_within(&mut db.conn, &q, 2).unwrap();
            assert_eq!(page.requests.len(), 2);
            assert_eq!(page.next_before, Some(mine[1]));
        }
    }

    /// The copy for `GET /backup` is made through a connection of its own;
    /// a database that the server holds exclusively cannot be read that
    /// way, which is said at once, and the database thread makes the copy.
    #[test]
    fn a_backup_is_made_aside_unless_the_database_is_held_exclusively() {
        let mut db = populated();
        let copy = backup_aside(&db.path(), 0).ok().expect("a copy");
        let (_, copied) = read_copy(&copy.file);
        assert_eq!(copied, every_row(&db.conn));
        assert_eq!(copy.schema_version, CURRENT_SCHEMA_VERSION);
        drop(copy);
        assert_eq!(backup_dirs(&db.dir), Vec::<String>::new());
        // A write of the server while a copy is read does not wait for it.
        db.conn
            .execute_batch(
                "PRAGMA locking_mode = EXCLUSIVE; INSERT INTO statuses VALUES ('x', 'idle', '', 1);",
            )
            .unwrap();
        let started = std::time::Instant::now();
        assert!(matches!(
            backup_aside(&db.path(), 0),
            Err(Aside::NoConnection)
        ));
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(backup_dirs(&db.dir), Vec::<String>::new());
        let path = db.path();
        let copy = backup(&mut db.conn, &path, 0).expect("a copy");
        let (_, copied) = read_copy(&copy.file);
        assert_eq!(copied, every_row(&db.conn));
    }

    /// The parts of an export are the document: each ends with a whole
    /// message and is about `EXPORT_PART` long, and a chat deleted on the
    /// way is an error, not a short document.
    #[test]
    fn an_export_comes_in_parts_of_whole_messages() {
        let mut db = TestDb::open(Synchronous::Normal);
        for i in 0..30 {
            db.send(db.message("long", BUILDER, &format!("{i} {}", "q".repeat(40_000))));
        }
        db.send(db.message("other", BUILDER, "not in the export"));
        for format in [ExportFormat::Jsonl, ExportFormat::Markdown] {
            let (first, mut export) =
                export_begin(&mut db.conn, "long", format, "2026-12-24T00:00:00Z")
                    .ok()
                    .unwrap();
            let mut parts = vec![first];
            // A message that comes after the export began is not in it.
            db.send(db.message("long", BUILDER, "too late"));
            while !export.is_done() {
                parts.push(export_next(&mut db.conn, &mut export).ok().unwrap());
            }
            assert!(parts.len() >= 4, "{}", parts.len());
            for part in &parts {
                assert!(part.ends_with('\n'));
                assert!(
                    !part.is_empty() && part.len() < EXPORT_PART + 45_000,
                    "{}",
                    part.len()
                );
            }
            let document = parts.concat();
            assert!(!document.contains("too late") && !document.contains("not in the export"));
            assert_eq!(document.matches(&"q".repeat(40_000)).count(), 30);
            assert_eq!(delete_chat(&mut db.conn, "long").ok(), Some(31));
            for i in 0..30 {
                db.send(db.message("long", BUILDER, &format!("{i} {}", "q".repeat(40_000))));
            }
        }
        // Deleted on the way.
        let (_, mut export) = export_begin(
            &mut db.conn,
            "long",
            ExportFormat::Jsonl,
            "2026-12-24T00:00:00Z",
        )
        .ok()
        .unwrap();
        assert!(!export.is_done());
        delete_chat(&mut db.conn, "long").ok().unwrap();
        db.send(db.message("long", BUILDER, "a chat of the same name, made again"));
        let failed = export_next(&mut db.conn, &mut export).err().unwrap();
        assert_eq!(failed.status, StatusCode::CONFLICT);
        assert_eq!(failed.message, "chat 'long' was deleted during the export");
    }

    /// The database thread that dies takes the server with it (see `serve`):
    /// `stopped` is how the server learns of it.
    #[tokio::test]
    async fn stopped_tells_that_the_database_thread_died() {
        let dir = scratch_dir();
        let (db, thread) = Db::open(&dir.join("test.db"), Synchronous::Normal).unwrap();
        let short = std::time::Duration::from_millis(50);
        // Not while the thread works.
        let alive = db.call(|conn| Ok(conn.query_row("SELECT 7", [], |r| r.get::<_, i64>(0))?));
        assert_eq!(alive.await.unwrap(), 7);
        assert!(tokio::time::timeout(short, db.stopped()).await.is_err());
        // A job that panics ends the thread.
        let answer = db
            .call(|_| -> Result<(), ApiError> { panic!("the database thread dies in this test") })
            .await;
        assert_eq!(answer.unwrap_err().status, StatusCode::SERVICE_UNAVAILABLE);
        tokio::time::timeout(std::time::Duration::from_secs(10), db.stopped())
            .await
            .expect("the end of the thread is seen");
        assert!(thread.join().is_err(), "the thread panicked");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn new_database_is_private_and_an_existing_file_keeps_its_mode() {
        let dir = scratch_dir();
        // Made by the server: readable by its owner only, with its side
        // files, under the usual umask as well.
        let new = dir.join("new.db");
        let (conn, _) = open_database(&new, Synchronous::Normal, &no_fault).unwrap();
        conn.execute("CREATE TABLE IF NOT EXISTS probe (x)", [])
            .ok();
        for suffix in ["", "-wal", "-shm"] {
            let file = with_suffix(&new, suffix);
            assert_eq!(mode_of(&file), 0o600, "{}", file.display());
        }
        drop(conn);
        // An empty file that was there is the operator's: its mode stays.
        // So does the mode of a database from before.
        use std::os::unix::fs::PermissionsExt;
        let empty = dir.join("empty.db");
        std::fs::write(&empty, b"").unwrap();
        std::fs::set_permissions(&empty, std::fs::Permissions::from_mode(0o640)).unwrap();
        drop(open_database(&empty, Synchronous::Normal, &no_fault).unwrap());
        assert_eq!(mode_of(&empty), 0o640);
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o644)).unwrap();
        drop(open_database(&new, Synchronous::Normal, &no_fault).unwrap());
        assert_eq!(mode_of(&new), 0o644);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn signal_that_stops_a_backup_removes_the_unfinished_copy() {
        let out = scratch_dir();
        std::fs::write(out.join("other.txt"), b"not of the backup").unwrap();
        let target = out.join("copy.db");
        // The copy with its side files, as in the middle of `VACUUM INTO`.
        let dir = PrivateDir::create(&out).unwrap();
        std::fs::write(dir.path.join(BACKUP_FILE), vec![7u8; 5000]).unwrap();
        std::fs::write(dir.path.join("backup.db-journal"), b"journal").unwrap();
        let leftovers = interrupt::Leftovers::of(&dir.path, &target).unwrap();
        // What the handler does when the signal comes.
        leftovers.remove();
        assert_eq!(names_in(&out), ["other.txt"]);
        // A file at OUTPUT is removed only while it is this command's own
        // and not yet whole: a finished backup stays, and so does a file
        // that was there before.
        std::fs::write(&target, b"whole").unwrap();
        leftovers.remove();
        assert_eq!(names_in(&out), ["copy.db", "other.txt"]);
        leftovers.output_unfinished(true);
        leftovers.remove();
        assert_eq!(names_in(&out), ["other.txt"]);
        std::fs::write(&target, b"whole").unwrap();
        leftovers.output_unfinished(false);
        leftovers.remove();
        assert_eq!(names_in(&out), ["copy.db", "other.txt"]);
        // The directory is gone already when its owner lets go of it.
        drop(dir);
        assert_eq!(names_in(&out), ["copy.db", "other.txt"]);
        let _ = std::fs::remove_dir_all(out);
    }

    /// The fallback of `publish` for a file system without hard links, as
    /// far as a signal is concerned: the file at OUTPUT is the command's
    /// own only from its creation to its last byte.
    #[test]
    fn armed_backup_notes_an_unfinished_output_for_the_handler() {
        let out = scratch_dir();
        let target = out.join("copy.db");
        let dir = PrivateDir::create(&out).unwrap();
        let armed = interrupt::Armed::new(interrupt::Leftovers::of(&dir.path, &target));
        std::fs::write(&target, b"half").unwrap();
        armed.output_unfinished(true);
        armed.removed_as_by_a_signal();
        assert_eq!(names_in(&out), Vec::<String>::new());
        drop(armed);
        drop(dir);
        let _ = std::fs::remove_dir_all(out);
    }

    #[test]
    fn next_backup_removes_what_a_killed_one_left_next_to_the_output() {
        let db = populated();
        let live = every_row(&db.conn);
        let out = db.dir.join("out");
        std::fs::create_dir(&out).unwrap();
        let killed = abandoned(&out, &format!("{BACKUP_DIR_PREFIX}{HEX16}"));
        // One that is still being made by a running backup stays.
        let running = PrivateDir::create(&out).unwrap();
        std::fs::write(running.path.join(BACKUP_FILE), b"being written").unwrap();
        // And so does what only has the name.
        let other = out.join(format!("{BACKUP_DIR_PREFIX}notes"));
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("notes.txt"), b"precious").unwrap();

        backup_file_from(&db.path(), Path::new("copy.db"), &out).unwrap();
        assert!(!killed.exists());
        assert!(running.path.join(BACKUP_FILE).exists());
        assert_eq!(std::fs::read(other.join("notes.txt")).unwrap(), b"precious");
        assert_eq!(read_copy(&out.join("copy.db")).1, live);
        let running_name = running
            .path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut expected = vec![
            format!("{BACKUP_DIR_PREFIX}notes"),
            running_name,
            "copy.db".to_owned(),
        ];
        expected.sort();
        assert_eq!(names_in(&out), expected);
    }
}
