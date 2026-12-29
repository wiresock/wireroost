//! Participants an owner manages while the server runs, over the web page or
//! `/participants`.
//!
//! They live in a file of their own next to the database: the server may
//! write there, and it neither can nor should write its own configuration.
//! The configuration stays what the operator edits; its participants are only
//! read here. The server's participants are the ones of both files together,
//! and where they disagree the configuration wins (see `merge`).
//!
//! The file belongs to one database, as its name says (see `path_for`), so
//! servers with databases in one directory do not share it. One server at a
//! time writes it: the one that holds the lock (see `Store`).
//!
//! The file is written whole and atomically (a temporary file in the same
//! directory, `fsync`, `rename`), readable by its owner only, and holds only
//! the SHA-256 of a token, never the token.

use crate::config::{Config, Participant, check_participants, error_place};
use crate::db::{database_file, flock_exclusive};
use crate::manage::{directory_of, remove_leftovers, temp_path};
use crate::names::DEFAULT_DB;
use serde::Deserialize;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The file next to a database with the default name; for a database with
/// another name, what follows that name and a dot.
pub const FILE_NAME: &str = "participants.toml";

/// What the name of the lock file adds to a dot and the name of the file.
const LOCK_SUFFIX: &str = ".lock";

const HEADER: &str = concat!(
    "# Managed by ",
    product_name!(),
    " web UI / API. Do not edit while the server is running.\n"
);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Contents {
    #[serde(default)]
    participants: Vec<Participant>,
}

/// The file of the managed participants of a server with this database, in
/// the directory of the database: `participants.toml` for `wireroost.db`, and
/// for any other database its whole file name with `.participants.toml` added,
/// `project-a.db.participants.toml`. Two databases never get one file. A
/// `db_path` that is a symbolic link stands for the database it leads to.
pub fn path_for(db_path: &Path) -> PathBuf {
    let db = database_file(db_path);
    let mut name = OsString::new();
    match db.file_name() {
        Some(db_name) if db_name != DEFAULT_DB => {
            name.push(db_name);
            name.push(".");
        }
        _ => {}
    }
    name.push(FILE_NAME);
    directory_of(&db).join(name)
}

/// The same, checked for a server that is going to write the file: its name
/// must not be taken by the configuration at `config` or by the database.
pub fn checked_path(config: &Path, cfg: &Config) -> Result<PathBuf, String> {
    let path = path_for(&cfg.db_path);
    let same = |other: &Path| {
        path == other
            || matches!((fs::canonicalize(&path), fs::canonicalize(other)), (Ok(a), Ok(b)) if a == b)
    };
    for (what, other) in [("configuration", config), ("database", &cfg.db_path)] {
        if same(other) {
            return Err(format!(
                "{} is the {what} of this server, but the server keeps the participants added on \
                 the web page in a file of that name next to the database: give the {what} \
                 another name",
                path.display()
            ));
        }
    }
    Ok(path)
}

#[derive(Debug)]
pub enum LoadError {
    /// The file cannot be read, maybe only by this user.
    Unreadable(String),
    /// The file was read and is not a list of participants.
    Invalid(String),
}

impl LoadError {
    pub fn message(&self) -> &str {
        match self {
            LoadError::Unreadable(why) | LoadError::Invalid(why) => why,
        }
    }
}

/// The participants of the file; none when there is no file. The text of an
/// error may go to a log: it never quotes the file, which holds token hashes.
pub fn load(path: &Path) -> Result<Vec<Participant>, LoadError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Err(LoadError::Invalid(format!(
                "error in {}: the file is not text in UTF-8",
                path.display()
            )));
        }
        Err(e) => {
            return Err(LoadError::Unreadable(format!(
                "could not read {}: {e}",
                path.display()
            )));
        }
    };
    let mut participants = toml::from_str::<Contents>(&text)
        .map_err(|e| {
            LoadError::Invalid(format!(
                "error in {}: the file does not parse{}",
                path.display(),
                error_place(&e, &text)
            ))
        })?
        .participants;
    check_participants(&mut participants)
        .map_err(|why| LoadError::Invalid(format!("error in {}: {why}", path.display())))?;
    Ok(participants)
}

/// `["a", "b-*"]`: a list of checked patterns as TOML. They have only
/// `[a-z0-9-*]`, so nothing needs escaping.
pub fn toml_list(patterns: &[String]) -> String {
    let items: Vec<String> = patterns.iter().map(|p| format!("\"{p}\"")).collect();
    format!("[{}]", items.join(", "))
}

fn to_text(participants: &[Participant]) -> String {
    let mut out = HEADER.to_owned();
    for p in participants {
        out.push_str(&format!(
            "\n[[participants]]\nname = \"{}\"\ntoken_sha256 = \"{}\"\nowner = {}\nchats = {}\n",
            p.name,
            p.token_sha256,
            p.owner,
            toml_list(&p.chats)
        ));
    }
    out
}

/// The file of a running server and the right to write it.
///
/// The right is an exclusive `flock` on a lock file next to it,
/// `.NAME.lock`, which the server holds until it exits; the system releases
/// it also when the server is killed. The file itself cannot be locked, since
/// every change replaces it. The lock file is empty and is never removed:
/// between the removal and the next lock two servers could have one each.
pub struct Store {
    path: PathBuf,
    lock: Option<File>,
}

#[derive(Debug)]
pub enum LockError {
    /// Another server has the file, or changed it since this one read it.
    InUse(String),
    /// The lock file cannot be made or locked, for example on a full disk.
    Unavailable(std::io::Error),
}

impl From<LockError> for std::io::Error {
    fn from(e: LockError) -> std::io::Error {
        match e {
            LockError::InUse(why) => std::io::Error::other(why),
            LockError::Unavailable(e) => e,
        }
    }
}

impl Store {
    /// The store of the file `path`, locked if its lock file is there
    /// already; an error when another server holds it. Writes nothing: a
    /// server calls this before it knows whether the database is one it may
    /// touch, and `lock` once it does.
    pub fn open(path: PathBuf) -> Result<Store, String> {
        let mut store = Store { path, lock: None };
        // Whatever else is wrong with the lock file, `lock` meets it again.
        if let Ok(file) = store.lock_file(false) {
            match flock_exclusive(&file, false) {
                Ok(true) => store.lock = Some(file),
                Ok(false) => return Err(store.in_use()),
                Err(_) => {}
            }
        }
        Ok(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock_path(&self) -> PathBuf {
        let mut name = OsString::from(".");
        name.push(self.path.file_name().unwrap_or_default());
        name.push(LOCK_SUFFIX);
        self.path.with_file_name(name)
    }

    fn lock_file(&self, create: bool) -> std::io::Result<File> {
        let path = self.lock_path();
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(create).mode(0o600);
        // A lock file that is there can be locked without writing to it, as
        // on a file system that is read-only by now.
        options
            .open(&path)
            .or_else(|e| File::open(&path).map_err(|_| e))
    }

    fn in_use(&self) -> String {
        format!(
            "another running server keeps its participants in {}: two servers cannot use one \
             database. Stop the other one, or give this one a db_path of its own",
            self.path.display()
        )
    }

    /// Takes the lock if this server has not got it. `loaded` is what the
    /// server read from the file, maybe before it had the lock: when the file
    /// says something else by now, another server wrote it, and this one must
    /// not write over that.
    pub fn lock(&mut self, loaded: &[Participant]) -> Result<(), LockError> {
        let is_the_file = |file: &File| {
            let on_disk = fs::metadata(self.lock_path()).map(|m| (m.dev(), m.ino()));
            matches!((file.metadata(), on_disk), (Ok(m), Ok(d)) if (m.dev(), m.ino()) == d)
        };
        // Not so when somebody removed the lock file.
        if self.lock.as_ref().is_some_and(is_the_file) {
            return Ok(());
        }
        self.lock = None;
        let file = self.lock_file(true).map_err(LockError::Unavailable)?;
        if !flock_exclusive(&file, false).map_err(LockError::Unavailable)? {
            return Err(LockError::InUse(self.in_use()));
        }
        match load(&self.path) {
            Ok(now) if now == loaded => {}
            Ok(_) => {
                return Err(LockError::InUse(format!(
                    "{} was changed by another program after this server read it: start this \
                     server again",
                    self.path.display()
                )));
            }
            Err(e) => {
                return Err(LockError::Unavailable(std::io::Error::other(
                    e.message().to_owned(),
                )));
            }
        }
        self.lock = Some(file);
        Ok(())
    }

    /// Replaces the file, which holds `loaded`, with `participants`. On an
    /// error it is what it was before.
    pub fn save(
        &mut self,
        loaded: &[Participant],
        participants: &[Participant],
    ) -> std::io::Result<()> {
        self.lock(loaded)?;
        save(&self.path, participants)
    }
}

/// Replaces the file. On an error it is what it was before. The caller has
/// the lock (see `Store`): the leftovers removed here, temporary files of
/// this file alone, are then of a server that is gone.
fn save(path: &Path, participants: &[Participant]) -> std::io::Result<()> {
    remove_leftovers(path);
    let temp = temp_path(path);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let written = file
        .write_all(to_text(participants).as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temp, path));
    if let Err(e) = written {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    // The change is made either way; without this a power loss could undo it.
    if let Err(e) = File::open(directory_of(path)).and_then(|dir| dir.sync_all()) {
        tracing::warn!(error = %e, "could not sync the directory of {} to disk", path.display());
    }
    Ok(())
}

/// What an operator is told about a managed participant that `merge` left out.
pub fn conflict(name: &str) -> String {
    format!(
        "participant '{name}', managed on the web page, is not used: the configuration has a participant \
         with the same name or the same token, and the configuration wins"
    )
}

/// A participant of the server and whether it is a managed one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub participant: Participant,
    pub managed: bool,
}

/// The participants of the configuration, then the managed ones. A managed
/// participant with the name or the token of one before it is left out; the
/// second list has the names of those.
pub fn merge(config: &[Participant], managed: &[Participant]) -> (Vec<Entry>, Vec<String>) {
    let mut conflicts = Vec::new();
    let mut entries: Vec<Entry> = config
        .iter()
        .map(|p| Entry {
            participant: p.clone(),
            managed: false,
        })
        .collect();
    for p in managed {
        let taken = config
            .iter()
            .any(|c| c.name == p.name || c.token_sha256 == p.token_sha256);
        if taken {
            conflicts.push(p.name.clone());
        } else {
            entries.push(Entry {
                participant: p.clone(),
                managed: true,
            });
        }
    }
    (entries, conflicts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::COMMAND;
    use crate::util::sha256_hex;
    use std::os::unix::fs::PermissionsExt;

    fn dir(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("{COMMAND}-managed-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // `path_for` gives real paths, and on macOS the temporary directory is behind a link.
        dir.canonicalize().unwrap()
    }

    fn person(name: &str, token: &str, chats: &[&str]) -> Participant {
        Participant {
            name: name.into(),
            token_sha256: sha256_hex(token.as_bytes()),
            owner: false,
            chats: chats.iter().map(|c| c.to_string()).collect(),
        }
    }

    #[test]
    fn what_is_saved_is_loaded_and_private() {
        let dir = dir("round-trip");
        let path = path_for(&dir.join(DEFAULT_DB));
        assert_eq!(path, dir.join("participants.toml"));
        assert!(load(&path).unwrap().is_empty(), "no file: nobody");
        // Left by a server that was killed in the middle of a write.
        let leftover = dir.join(".participants.toml.12345.tmp");
        fs::write(&leftover, "x").unwrap();
        let mut list = vec![
            person("lab/boringtun-one", "t1", &["boringtun", "boringtun-*"]),
            person("second", "t2", &["*"]),
        ];
        list[1].owner = true;
        save(&path, &list).unwrap();
        assert_eq!(load(&path).unwrap(), list);
        assert!(!leftover.exists());
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        save(&path, &[]).unwrap();
        assert!(load(&path).unwrap().is_empty());
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["participants.toml"], "no temporary file is left");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn every_database_has_a_file_of_its_own() {
        use std::os::unix::ffi::OsStrExt;
        let dir = dir("names");
        for (db, name) in [
            (DEFAULT_DB, "participants.toml"),
            ("project-a.db", "project-a.db.participants.toml"),
            ("project-a", "project-a.participants.toml"),
            ("project-a.sqlite", "project-a.sqlite.participants.toml"),
            (".db", ".db.participants.toml"),
        ] {
            assert_eq!(path_for(&dir.join(db)), dir.join(name), "{db}");
            fs::write(dir.join(db), "").unwrap();
            assert_eq!(path_for(&dir.join(db)), dir.join(name), "{db} is there");
        }
        // A relative path, from the working directory of the tests to `dir`: as
        // it is while there is no database, and the real place once there is.
        let up = std::env::current_dir().unwrap().components().count() - 1;
        let relative = Path::new(&"../".repeat(up)).join(dir.strip_prefix("/").unwrap());
        assert!(relative.is_relative());
        let (db, name) = ("relative.db", "relative.db.participants.toml");
        assert_eq!(path_for(&relative.join(db)), relative.join(name));
        fs::write(dir.join(db), "").unwrap();
        assert_eq!(path_for(&relative.join(db)), dir.join(name));
        // A name alone is in the working directory. This one is too long to be
        // there, whatever else is.
        let long = format!("{}.db", "x".repeat(300));
        assert_eq!(
            path_for(Path::new(&long)),
            Path::new(".").join(format!("{long}.participants.toml"))
        );
        // Names that are not UTF-8 stay apart, and so do their temporary files.
        let [a, b] = [&b"\xfe.db"[..], b"\xff.db"]
            .map(|n| path_for(&dir.join(std::ffi::OsStr::from_bytes(n))));
        assert_ne!(a, b);
        assert_ne!(temp_path(&a), temp_path(&b));
        // A link stands for the database it leads to, whether that is there or not.
        fs::create_dir(dir.join("disk")).unwrap();
        std::os::unix::fs::symlink("disk/real.db", dir.join("link.db")).unwrap();
        let file = dir.join("disk/real.db.participants.toml");
        assert_eq!(path_for(&dir.join("link.db")), file);
        fs::write(dir.join("disk/real.db"), "").unwrap();
        assert_eq!(path_for(&dir.join("link.db")), file);
        // So does the directory.
        std::os::unix::fs::symlink("disk", dir.join("mount")).unwrap();
        assert_eq!(path_for(&dir.join("mount/real.db")), file);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn one_server_at_a_time_has_the_file() {
        let dir = dir("lock");
        let path = path_for(&dir.join("a.db"));
        let lock = dir.join(".a.db.participants.toml.lock");
        let (one, two) = ([person("one", "t1", &["*"])], [person("two", "t2", &["x"])]);
        let in_use = |r: Result<(), LockError>| match r {
            Err(LockError::InUse(why)) => why,
            other => panic!("{other:?}"),
        };

        // The first start makes no file before `lock`.
        let mut first = Store::open(path.clone()).unwrap();
        let mut late = Store::open(path.clone()).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        first.lock(&[]).unwrap();
        assert_eq!(
            fs::metadata(&lock).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(in_use(late.lock(&[])).contains("another running server"));
        assert!(Store::open(path.clone()).is_err());
        first.save(&[], &one).unwrap();

        // The other one changes nothing, not even a temporary file.
        let temp = dir.join(".a.db.participants.toml.12345.tmp");
        fs::write(&temp, "being written").unwrap();
        assert!(late.save(&[], &two).is_err());
        assert!(temp.exists());
        assert_eq!(load(&path).unwrap(), one);
        // A server with another database is not concerned, nor are its files.
        let mut other = Store::open(path_for(&dir.join("b.db"))).unwrap();
        other.save(&[], &two).unwrap();
        assert!(temp.exists());

        // Gone, the first one leaves the lock file and no lock. Whoever read
        // the list before it was changed must not write it now.
        drop(first);
        assert!(in_use(late.lock(&[])).contains("start this server again"));
        assert!(late.save(&[], &two).is_err());
        assert_eq!(load(&path).unwrap(), one);
        let mut next = Store::open(path.clone()).unwrap();
        assert!(Store::open(path.clone()).is_err(), "locked by opening it");
        next.lock(&one).unwrap();
        next.save(&one, &two).unwrap();
        assert!(!temp.exists());

        // Without the lock file somebody else can lock another one.
        fs::remove_file(&lock).unwrap();
        let mut thief = Store::open(path.clone()).unwrap();
        thief.save(&two, &one).unwrap();
        assert!(next.save(&two, &[]).is_err());
        assert_eq!(load(&path).unwrap(), one);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_lock_that_cannot_be_made_is_tried_again() {
        let dir = dir("no-lock");
        let path = path_for(&dir.join("a.db"));
        // As on a disk where no file can be made; root ignores permissions.
        let away = dir.join("away");
        std::os::unix::fs::symlink(away.join("lock"), dir.join(".a.db.participants.toml.lock"))
            .unwrap();
        let mut store = Store::open(path.clone()).unwrap();
        assert!(matches!(store.lock(&[]), Err(LockError::Unavailable(_))));
        let list = [person("one", "t1", &["*"])];
        assert!(store.save(&[], &list).is_err());
        assert!(!path.exists());
        fs::create_dir(&away).unwrap();
        store.save(&[], &list).unwrap();
        assert_eq!(load(&path).unwrap(), list);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_save_leaves_the_file() {
        let dir = dir("failed");
        let path = dir.join(FILE_NAME);
        // A directory in the place of the file: the rename fails.
        fs::create_dir(&path).unwrap();
        fs::write(path.join("inside"), "x").unwrap();
        assert!(save(&path, &[person("a", "t", &["*"])]).is_err());
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            1,
            "the temporary file is removed"
        );
        assert!(matches!(load(&path), Err(LoadError::Unreadable(_))));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_broken_file_is_an_error_without_its_text() {
        let dir = dir("broken");
        let path = dir.join(FILE_NAME);
        let hash = sha256_hex(b"secret");
        let block = |more: &str| {
            format!("[[participants]]\nname = \"a\"\ntoken_sha256 = \"{hash}\"\n{more}\n")
        };
        for (text, why) in [
            (block("what = 1"), "does not parse at line 4"),
            (format!("token_sha256 = {hash}"), "does not parse at line 1"),
            (block("chats = []"), "chats must list at least one pattern"),
            (block("") + &block(""), "listed twice"),
            ("listen = \"x\"".into(), "does not parse"),
        ] {
            fs::write(&path, text).unwrap();
            let Err(LoadError::Invalid(e)) = load(&path) else {
                panic!("{why}");
            };
            assert!(e.contains(why) && e.contains(FILE_NAME), "{e}");
            assert!(!e.contains(&hash), "{e}");
        }
        fs::write(&path, b"\xff\xfe").unwrap();
        assert!(matches!(load(&path), Err(LoadError::Invalid(_))));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_configuration_wins_over_a_managed_namesake() {
        let config = [person("alice", "t0", &["*"]), person("a", "t1", &["*"])];
        let managed = [
            person("a", "t2", &["x"]),
            person("b", "t1", &["x"]),
            person("c", "t3", &["x"]),
        ];
        let (entries, conflicts) = merge(&config, &managed);
        let names: Vec<_> = entries
            .iter()
            .map(|e| (e.participant.name.as_str(), e.managed))
            .collect();
        assert_eq!(names, [("alice", false), ("a", false), ("c", true)]);
        assert_eq!(entries[1].participant, config[1]);
        assert_eq!(conflicts, ["a", "b"]);
    }

    #[test]
    fn the_file_does_not_take_the_place_of_another() {
        let dir = dir("same-file");
        let with_db = |db: &str| {
            let text = format!(
                "db_path = \"{db}\"\n[[participants]]\nname = \"v\"\ntoken_sha256 = \"{}\"\nowner = true\n",
                sha256_hex(b"t")
            );
            Config::parse(&text, &dir.join("any.toml")).unwrap()
        };
        let cfg = with_db(DEFAULT_DB);
        assert_eq!(
            checked_path(&dir.join("server.toml"), &cfg).unwrap(),
            dir.join(FILE_NAME)
        );
        let e = checked_path(&dir.join(FILE_NAME), &cfg).unwrap_err();
        assert!(e.contains("is the configuration of this server"), "{e}");
        let other = with_db("project-a.db");
        assert!(checked_path(&dir.join(FILE_NAME), &other).is_ok());
        let e = checked_path(&dir.join("project-a.db.participants.toml"), &other).unwrap_err();
        assert!(e.contains("is the configuration of this server"), "{e}");
        // The database under the name of the file.
        fs::write(dir.join(FILE_NAME), "").unwrap();
        std::os::unix::fs::symlink(FILE_NAME, dir.join("linked.db")).unwrap();
        assert_eq!(
            checked_path(&dir.join("server.toml"), &with_db("linked.db")).unwrap(),
            dir.join("participants.toml.participants.toml")
        );
        let _ = fs::remove_dir_all(dir);
    }
}
