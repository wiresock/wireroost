//! Picking up participant changes while the server runs.
//!
//! One thread looks at the configuration file every few seconds and reads it
//! again when the file changed, or at once when the process gets SIGHUP. The
//! participants are applied, and so is `public_url`, the address `/help`
//! shows. Everything else in the file is read at startup; when such a setting
//! changed, the log says that a restart is needed.
//! A file that cannot be read or is not a valid configuration changes nothing:
//! the server goes on with the participants and the `public_url` it has. A
//! file that is wrong is read again when it changes. A file that could not be
//! read for a reason that passes (the server is out of descriptors, the disk
//! gave an error) is read again at every look until that works: the change in
//! it may be the removal of a participant.
//!
//! A file that was replaced as a whole (`wireroost add`, `mv`) is read at the
//! next look. A file that is being written in place is left alone until it
//! has stopped changing: read in the middle of the edit, it could be a valid
//! configuration with half of the participants, and the other half would be
//! turned away with 401 until the edit is finished.

use crate::api::{AppState, RosterChange};
use crate::config::{Config, could_not_read};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, SystemTime};

/// How often the configuration file is looked at. One `stat` call: cheap
/// enough for a Raspberry Pi and soon enough for an operator who just ran
/// `wireroost add`.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// What tells one version of the file from another without reading it. An
/// atomic replacement (`wireroost add`, most editors) changes the inode, an
/// edit in place changes the times and usually the size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    dev: u64,
    ino: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
    /// When the file was made, where the system and the file system tell it.
    born: Option<SystemTime>,
}

impl Stamp {
    /// `None` when the file is not there or cannot be looked at.
    pub fn of(path: &Path) -> Option<Stamp> {
        let m = std::fs::metadata(path).ok()?;
        Some(Stamp {
            dev: m.dev(),
            ino: m.ino(),
            size: m.size(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
            born: m.created().ok(),
        })
    }

    /// True when `self` and `earlier` are two different files: the one at the
    /// path was replaced as a whole, not written into.
    ///
    /// The inode number alone does not tell: a file system gives the number
    /// of a deleted file to the next new one, so after two replacements in a
    /// row (`wireroost remove` and then `add`, which renews a token) the file
    /// at the path often has the number of the one read before. Its time of
    /// birth differs then, and writing into a file never changes that. Where
    /// the time of birth is not known, such a file is taken for one written
    /// in place and is read one look later.
    fn replaced(&self, earlier: &Stamp) -> bool {
        (self.dev, self.ino) != (earlier.dev, earlier.ino)
            || matches!((self.born, earlier.born), (Some(now), Some(then)) if now != then)
    }
}

/// The log line about a `public_url` that is not an address. The server goes
/// on without the value: `/help` takes the address from the next source, and
/// only `wireroost add` cannot do without it.
pub const PUBLIC_URL_UNUSABLE: &str = concat!(
    "public_url in the configuration is not an address the setup commands can use. \
     The server goes on without it: /help shows the address each request came to, \
     and `",
    command_name!(),
    " add` needs --url until the line is fixed or removed"
);

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The file is the one already seen.
    Unchanged,
    /// The file changed, but not by being replaced as a whole, so it may be
    /// in the middle of an edit. It is read once it stays the same from one
    /// look to the next.
    Settling,
    /// The file was read; its participants and its `public_url` are now the
    /// server's.
    Applied {
        change: RosterChange,
        /// Settings that differ from the ones the server started with.
        restart_only: Vec<&'static str>,
    },
    /// The file could not be used; nothing changed. The text is for the log.
    Rejected(String),
    /// The file could not be read, for a reason that may pass; nothing
    /// changed, and the next look reads it again. The text is for the log.
    Unreadable(String),
}

pub struct Reloader {
    path: PathBuf,
    /// The configuration the server started with: the settings that need a
    /// restart are compared with it.
    started_with: Config,
    stamp: Option<Stamp>,
    /// What the file looked like at the last look, while it is `Settling`.
    settling: Option<Option<Stamp>>,
    /// The settings already reported as waiting for a restart, so that every
    /// later reload does not repeat the warning.
    reported: Vec<&'static str>,
    /// What is wrong with `public_url` in the file as last read, if anything.
    /// The server can do without the setting, so this never stops a reload:
    /// `/help` goes on to its next source for the address, and the problem is
    /// said in the log, once for each different problem.
    public_url_problem: Option<String>,
    public_url_reported: Option<String>,
    /// Why the file could not be read at the last look, as it was said in the
    /// log: every look tries again, and the log says it once.
    unreadable_reported: Option<String>,
    /// Reads the file. Tests put a failure here.
    read: fn(&Path) -> std::io::Result<String>,
    app: Arc<AppState>,
}

impl Reloader {
    /// `stamp` must be taken before `started_with` was read: then a change made
    /// in between is noticed on the first check instead of being lost.
    pub fn new(
        path: PathBuf,
        started_with: Config,
        stamp: Option<Stamp>,
        app: Arc<AppState>,
    ) -> Reloader {
        // `serve` has already said at startup what is wrong with the value
        // the server started with.
        let public_url_problem = started_with.checked_public_url().err();
        Reloader {
            path,
            started_with,
            stamp,
            settling: None,
            reported: Vec::new(),
            public_url_reported: public_url_problem.clone(),
            public_url_problem,
            unreadable_reported: None,
            read: |path| std::fs::read_to_string(path),
            app,
        }
    }

    /// Reads the file again if it changed since it was last read and is not
    /// in the middle of an edit, or in any case when `forced`: SIGHUP is the
    /// operator saying that the file is ready.
    pub fn check(&mut self, forced: bool) -> Outcome {
        let stamp = Stamp::of(&self.path);
        if !forced {
            if stamp == self.stamp {
                self.settling = None;
                return Outcome::Unchanged;
            }
            let replaced = match (&stamp, &self.stamp) {
                (Some(now), Some(read)) => now.replaced(read),
                // The file appeared or went away: an editor may be in the
                // middle of saving it.
                _ => false,
            };
            if !replaced && self.settling.as_ref() != Some(&stamp) {
                self.settling = Some(stamp);
                return Outcome::Settling;
            }
        }
        self.settling = None;
        let text = match (self.read)(&self.path) {
            Ok(text) => text,
            Err(e) => {
                let error = could_not_read(&self.path, &e);
                // The file is not there, or is not text: that is the file as
                // it is now, and it is handled like any other broken one.
                if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::InvalidData) {
                    self.stamp = stamp;
                    return Outcome::Rejected(error);
                }
                // Anything else can pass while the file stays the same (no
                // free descriptor, an I/O error). The stamp is not kept, so
                // the next look sees a changed file again; and it has been
                // seen now, so that look need not wait for it to settle.
                self.settling = Some(stamp);
                return Outcome::Unreadable(error);
            }
        };
        // Remembered even when the file turns out to be unusable: a broken file
        // is reported once, not on every check, and is read again when it changes.
        self.stamp = stamp;
        match Config::parse_for_log(&text, &self.path) {
            Ok(cfg) => {
                self.public_url_problem = cfg.checked_public_url().err();
                self.app.set_public_url(&cfg);
                Outcome::Applied {
                    restart_only: self.started_with.restart_only_changes(&cfg),
                    change: self.app.set_participants(&cfg.participants),
                }
            }
            Err(e) => Outcome::Rejected(e),
        }
    }

    /// Runs until the sending side of `wakeups` is dropped. A message on the
    /// channel is a request to reload right now (SIGHUP).
    pub fn run(mut self, wakeups: Receiver<()>) {
        loop {
            let forced = match wakeups.recv_timeout(CHECK_INTERVAL) {
                Ok(()) => true,
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let outcome = self.check(forced);
            self.report(forced, outcome);
        }
    }

    fn report(&mut self, forced: bool, outcome: Outcome) {
        let why = if forced { "SIGHUP" } else { "the file changed" };
        match outcome {
            Outcome::Unchanged | Outcome::Settling => {}
            Outcome::Rejected(error) => {
                self.unreadable_reported = None;
                tracing::warn!(
                    why,
                    error,
                    "could not reload the configuration: the server keeps the participants it has"
                );
            }
            Outcome::Unreadable(error) => {
                if forced || self.unreadable_reported.as_ref() != Some(&error) {
                    tracing::warn!(
                        why,
                        error,
                        "could not read the configuration: the server keeps the participants it \
                         has and reads the file again every {} seconds until that works",
                        CHECK_INTERVAL.as_secs()
                    );
                }
                self.unreadable_reported = Some(error);
            }
            Outcome::Applied {
                change,
                restart_only,
            } => {
                self.unreadable_reported = None;
                if !change.is_empty() {
                    tracing::info!(
                        why,
                        added = change.added.join(", "),
                        removed = change.removed.join(", "),
                        updated = change.updated.join(", "),
                        "participants reloaded from the configuration"
                    );
                } else if forced {
                    tracing::info!(
                        why,
                        "configuration read again: the participants are the same"
                    );
                }
                if !restart_only.is_empty() && (forced || restart_only != self.reported) {
                    tracing::warn!(
                        settings = restart_only.join(", "),
                        "these settings changed in the configuration file, but they are read \
                         only at startup: restart the server to apply them"
                    );
                }
                self.reported = restart_only;
                if let Some(problem) = &self.public_url_problem
                    && (forced || self.public_url_reported.as_ref() != Some(problem))
                {
                    tracing::warn!(error = problem, "{PUBLIC_URL_UNUSABLE}");
                }
                self.public_url_reported = self.public_url_problem.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::names::{COMMAND, DEFAULT_CONFIG};
    use crate::util::sha256_hex;

    struct Setup {
        dir: PathBuf,
        path: PathBuf,
        app: Arc<AppState>,
        reloader: Reloader,
    }

    fn config_text(extra: &str, names: &[(&str, bool)]) -> String {
        let mut text = format!("db_path = \"test.db\"\n{extra}\n");
        for (name, owner) in names {
            text.push_str(&format!(
                "[[participants]]\nname = \"{name}\"\ntoken_sha256 = \"{}\"\nowner = {owner}\n\n",
                sha256_hex(format!("token-of-{name}").as_bytes())
            ));
        }
        text
    }

    fn setup(test: &str) -> Setup {
        let dir =
            std::env::temp_dir().join(format!("{COMMAND}-reload-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(DEFAULT_CONFIG);
        std::fs::write(
            &path,
            config_text("", &[("alice", true), ("lab/tester", false)]),
        )
        .unwrap();
        let stamp = Stamp::of(&path);
        let cfg = Config::load(&path).unwrap();
        let (db, _) = Db::open(&cfg.db_path, cfg.synchronous).unwrap();
        let app = AppState::new(&cfg, db);
        let reloader = Reloader::new(path.clone(), cfg, stamp, app.clone());
        Setup {
            dir,
            path,
            app,
            reloader,
        }
    }

    impl Setup {
        /// Replaces the file the way `wireroost add` does: a new inode.
        fn write(&self, text: &str) {
            let temp = self.dir.join("next.toml");
            std::fs::write(&temp, text).unwrap();
            std::fs::rename(&temp, &self.path).unwrap();
        }

        fn names(&self) -> Vec<String> {
            self.app.participant_names()
        }
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn applied(outcome: Outcome) -> (RosterChange, Vec<&'static str>) {
        match outcome {
            Outcome::Applied {
                change,
                restart_only,
            } => (change, restart_only),
            other => panic!("expected a reload, got {other:?}"),
        }
    }

    #[test]
    fn untouched_file_is_not_read_again_unless_forced() {
        let mut s = setup("untouched");
        assert_eq!(s.reloader.check(false), Outcome::Unchanged);
        let (change, restart_only) = applied(s.reloader.check(true));
        assert!(change.is_empty() && restart_only.is_empty());
        assert_eq!(s.names(), ["alice", "lab/tester"]);
    }

    #[test]
    fn changed_file_replaces_the_participants() {
        let mut s = setup("changed");
        s.write(&config_text(
            "",
            &[("alice", true), ("win/builder", false), ("mac/new", true)],
        ));
        let (change, restart_only) = applied(s.reloader.check(false));
        assert_eq!(change.added, ["win/builder", "mac/new"]);
        assert_eq!(change.removed, ["lab/tester"]);
        assert!(change.updated.is_empty() && restart_only.is_empty());
        assert_eq!(s.names(), ["alice", "win/builder", "mac/new"]);
        assert_eq!(s.reloader.check(false), Outcome::Unchanged);
    }

    #[test]
    fn public_url_that_is_not_an_address_does_not_stop_a_reload() {
        let mut s = setup("public-url");
        assert_eq!(s.reloader.public_url_problem, None);
        for bad in ["roost.local:8080", "https://pi.example.org/wireroost/", ""] {
            s.write(&config_text(
                &format!("public_url = \"{bad}\""),
                &[("alice", true), ("lab/tester", false), ("mac/new", false)],
            ));
            let (change, restart_only) = applied(s.reloader.check(false));
            assert_eq!(change.added, ["mac/new"], "{bad}");
            assert!(restart_only.is_empty(), "{bad}");
            assert_eq!(s.names(), ["alice", "lab/tester", "mac/new"]);
            // What is wrong is kept for the log, with the setting named.
            let problem = s.reloader.public_url_problem.clone().expect(bad);
            assert!(problem.starts_with("public_url: "), "{bad}: {problem}");
            s.write(&config_text("", &[("alice", true), ("lab/tester", false)]));
            let (change, _) = applied(s.reloader.check(false));
            assert_eq!(change.removed, ["mac/new"], "{bad}");
            assert_eq!(s.reloader.public_url_problem, None);
        }
    }

    #[test]
    fn public_url_is_applied_on_a_reload_without_a_restart() {
        let mut s = setup("public-url-applied");
        let names = [("alice", true), ("lab/tester", false)];
        assert_eq!(s.app.public_url(), None);
        // Set, with a slash at the end: applied as `/help` shows it, and not
        // a setting that waits for a restart.
        s.write(&config_text(
            "public_url = \"http://roost.local:8080/\"",
            &names,
        ));
        let (change, restart_only) = applied(s.reloader.check(false));
        assert!(change.is_empty() && restart_only.is_empty());
        assert_eq!(
            s.app.public_url().as_deref(),
            Some("http://roost.local:8080")
        );
        // Changed.
        s.write(&config_text(
            "public_url = \"https://pi.example.org\"",
            &names,
        ));
        let (_, restart_only) = applied(s.reloader.check(false));
        assert!(restart_only.is_empty());
        assert_eq!(
            s.app.public_url().as_deref(),
            Some("https://pi.example.org")
        );
        // A file that cannot be used changes nothing, the address included.
        s.write("this is not = = toml");
        assert!(matches!(s.reloader.check(false), Outcome::Rejected(_)));
        assert_eq!(
            s.app.public_url().as_deref(),
            Some("https://pi.example.org")
        );
        // Not an address: the reload goes through, `/help` is left without
        // the value, and the problem is kept for the log.
        for bad in ["roost.local:8080", "https://pi.example.org/wireroost/", ""] {
            s.write(&config_text(
                "public_url = \"https://pi.example.org\"",
                &names,
            ));
            applied(s.reloader.check(false));
            assert!(s.app.public_url().is_some());
            s.write(&config_text(&format!("public_url = \"{bad}\""), &names));
            let (change, restart_only) = applied(s.reloader.check(false));
            assert!(change.is_empty() && restart_only.is_empty(), "{bad}");
            assert_eq!(s.app.public_url(), None, "{bad}");
            assert!(s.reloader.public_url_problem.is_some(), "{bad}");
        }
        // Fixed, then removed from the file.
        s.write(&config_text("public_url = \"http://win-box:9000\"", &names));
        applied(s.reloader.check(false));
        assert_eq!(s.app.public_url().as_deref(), Some("http://win-box:9000"));
        assert_eq!(s.reloader.public_url_problem, None);
        s.write(&config_text("", &names));
        applied(s.reloader.check(false));
        assert_eq!(s.app.public_url(), None);
        // SIGHUP reads the file again and applies it the same way.
        std::fs::write(
            &s.path,
            config_text("public_url = \"http://roost.local:8080\"", &names),
        )
        .unwrap();
        applied(s.reloader.check(true));
        assert_eq!(
            s.app.public_url().as_deref(),
            Some("http://roost.local:8080")
        );
    }

    #[test]
    fn unusable_file_keeps_the_participants_and_is_reported_once() {
        let mut s = setup("unusable");
        let broken = [
            "this is not = = toml".to_owned(),
            // Valid TOML, not a valid configuration: nobody is the owner.
            config_text("", &[("alice", false), ("lab/tester", false)]),
            config_text("", &[]),
            config_text("no_such_setting = 1", &[("alice", true)]),
        ];
        for text in &broken {
            s.write(text);
            assert!(
                matches!(s.reloader.check(false), Outcome::Rejected(_)),
                "{text}"
            );
            assert_eq!(s.names(), ["alice", "lab/tester"], "{text}");
            assert_eq!(s.reloader.check(false), Outcome::Unchanged, "{text}");
            // SIGHUP reads it again and reports it again.
            assert!(
                matches!(s.reloader.check(true), Outcome::Rejected(_)),
                "{text}"
            );
        }
        // A file that went away may be an editor in the middle of saving: it
        // is reported when it is still missing at the next look.
        std::fs::remove_file(&s.path).unwrap();
        assert_eq!(s.reloader.check(false), Outcome::Settling);
        let Outcome::Rejected(error) = s.reloader.check(false) else {
            panic!("a missing file must be rejected");
        };
        assert!(error.contains("could not read"), "{error}");
        assert_eq!(s.reloader.check(false), Outcome::Unchanged);
        assert_eq!(s.names(), ["alice", "lab/tester"]);
        // The file is back and valid: the server follows it again.
        s.write(&config_text("", &[("alice", true)]));
        assert_eq!(s.reloader.check(false), Outcome::Settling);
        let (change, _) = applied(s.reloader.check(false));
        assert_eq!(change.removed, ["lab/tester"]);
        assert_eq!(s.names(), ["alice"]);
    }

    /// What a read gives while the server is out of descriptors.
    fn out_of_descriptors(_: &Path) -> std::io::Result<String> {
        Err(std::io::Error::from_raw_os_error(libc::EMFILE))
    }

    fn reads(path: &Path) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }

    #[test]
    fn file_that_could_not_be_read_is_read_again_at_every_look() {
        let mut s = setup("retried");
        // A participant is removed while the server cannot open a file.
        s.reloader.read = out_of_descriptors;
        s.write(&config_text("", &[("alice", true)]));
        for _ in 0..3 {
            let Outcome::Unreadable(error) = s.reloader.check(false) else {
                panic!("a read that failed must be tried again");
            };
            assert!(error.contains("could not read"), "{error}");
            assert_eq!(s.names(), ["alice", "lab/tester"]);
        }
        // The descriptors are back, the file is the same: the next look reads it.
        s.reloader.read = reads;
        let (change, _) = applied(s.reloader.check(false));
        assert_eq!(change.removed, ["lab/tester"]);
        assert_eq!(s.names(), ["alice"]);
        assert_eq!(s.reloader.check(false), Outcome::Unchanged);
    }

    #[test]
    fn file_written_in_place_that_could_not_be_read_is_read_again_too() {
        let mut s = setup("retried-in-place");
        s.reloader.read = out_of_descriptors;
        std::fs::write(&s.path, config_text("", &[("alice", true)])).unwrap();
        assert_eq!(s.reloader.check(false), Outcome::Settling);
        for _ in 0..3 {
            assert!(matches!(s.reloader.check(false), Outcome::Unreadable(_)));
        }
        // It was quiet all along: no more waiting for it to settle.
        s.reloader.read = reads;
        let (change, _) = applied(s.reloader.check(false));
        assert_eq!(change.removed, ["lab/tester"]);
        // The same after SIGHUP.
        s.reloader.read = out_of_descriptors;
        std::fs::write(
            &s.path,
            config_text("", &[("alice", true), ("mac/new", false)]),
        )
        .unwrap();
        assert!(matches!(s.reloader.check(true), Outcome::Unreadable(_)));
        s.reloader.read = reads;
        let (change, _) = applied(s.reloader.check(false));
        assert_eq!(change.added, ["mac/new"]);
        // A forced read of the file the server already has, failed: there
        // is nothing new in it to read later.
        s.reloader.read = out_of_descriptors;
        assert!(matches!(s.reloader.check(true), Outcome::Unreadable(_)));
        assert_eq!(s.reloader.check(false), Outcome::Unchanged);
    }

    #[test]
    fn file_that_is_not_text_is_a_broken_file_and_not_read_at_every_look() {
        let mut s = setup("not-text");
        let temp = s.dir.join("next.toml");
        std::fs::write(&temp, b"listen = \"\xff\xfe\"\n").unwrap();
        std::fs::rename(&temp, &s.path).unwrap();
        let Outcome::Rejected(error) = s.reloader.check(false) else {
            panic!("a file that is not UTF-8 must be rejected");
        };
        assert!(error.contains("could not read"), "{error}");
        assert_eq!(s.reloader.check(false), Outcome::Unchanged);
        assert_eq!(s.names(), ["alice", "lab/tester"]);
    }

    #[test]
    fn file_with_the_inode_of_the_one_read_before_is_told_by_its_birth() {
        let stamp = |ino, born: Option<u64>| Stamp {
            dev: 1,
            ino,
            size: 100,
            modified: (10, 0),
            changed: (10, 0),
            born: born.map(|secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs)),
        };
        let read = stamp(7, Some(5));
        assert!(stamp(8, Some(5)).replaced(&read));
        // The number of the file read before, on a file made later.
        assert!(stamp(7, Some(9)).replaced(&read));
        // Written in place: the same file, whatever else changed.
        let mut written = stamp(7, Some(5));
        written.size = 200;
        written.modified = (11, 0);
        written.changed = (11, 0);
        assert!(!written.replaced(&read));
        // No time of birth on either side: only the number tells.
        assert!(!stamp(7, None).replaced(&read));
        assert!(!stamp(7, Some(9)).replaced(&stamp(7, None)));
        assert!(stamp(8, None).replaced(&stamp(7, None)));
    }

    #[test]
    fn two_replacements_in_a_row_are_read_at_the_next_look() {
        let mut s = setup("twice");
        // The clock that stamps new files moves in steps of some milliseconds.
        std::thread::sleep(Duration::from_millis(30));
        // `remove` and then `add`: the second new file often gets the inode
        // number the first replacement set free, the one the server read.
        s.write(&config_text("", &[("alice", true)]));
        s.write(&config_text("", &[("alice", true), ("mac/new", false)]));
        let now = Stamp::of(&s.path).unwrap();
        let read = s.reloader.stamp.clone().unwrap();
        if now.born.is_none() && now.ino == read.ino {
            // This file system reuses the number and does not tell the time
            // of birth: the file is read one look later, as one written in place.
            assert_eq!(s.reloader.check(false), Outcome::Settling);
        }
        let (change, _) = applied(s.reloader.check(false));
        assert_eq!(change.added, ["mac/new"]);
        assert_eq!(change.removed, ["lab/tester"]);
        assert_eq!(s.reloader.check(false), Outcome::Unchanged);
    }

    #[test]
    fn restart_only_settings_are_named_and_participants_still_apply() {
        let mut s = setup("restart-only");
        s.write(&config_text(
            "listen = \"127.0.0.1:1\"\nmin_free_mb = 1",
            &[("alice", true), ("lab/tester", false), ("mac/new", false)],
        ));
        let (change, restart_only) = applied(s.reloader.check(false));
        assert_eq!(change.added, ["mac/new"]);
        assert_eq!(restart_only, ["listen", "min_free_mb"]);
        assert_eq!(s.names(), ["alice", "lab/tester", "mac/new"]);
        // The comparison is with the settings the server runs with, so the
        // difference is still there on the next reload.
        let (_, restart_only) = applied(s.reloader.check(true));
        assert_eq!(restart_only, ["listen", "min_free_mb"]);
    }

    #[test]
    fn edit_in_place_is_applied_once_the_file_is_quiet() {
        let mut s = setup("in-place");
        let text = config_text("", &[("alice", true), ("lab/tester", false)]);
        // Same inode, another size: what an editor without atomic save does.
        std::fs::write(&s.path, format!("{text}# a note\n")).unwrap();
        assert_eq!(s.reloader.check(false), Outcome::Settling);
        let (change, _) = applied(s.reloader.check(false));
        assert!(change.is_empty());
        assert_eq!(s.reloader.check(false), Outcome::Unchanged);
    }

    #[test]
    fn half_written_edit_in_place_is_not_applied() {
        use std::io::Write;
        let mut s = setup("half-written");
        // The writer truncates the file and has written only the first
        // participant so far: a valid configuration without `lab/tester`.
        let mut file = std::fs::File::create(&s.path).unwrap();
        file.write_all(config_text("", &[("alice", true)]).as_bytes())
            .unwrap();
        file.sync_all().unwrap();
        assert_eq!(s.reloader.check(false), Outcome::Settling);
        assert_eq!(s.names(), ["alice", "lab/tester"]);
        // The rest arrives: the file changed again, so it is still not read.
        let rest = config_text("", &[("lab/tester", false), ("mac/new", false)]);
        let rest = rest.strip_prefix("db_path = \"test.db\"\n\n").unwrap();
        file.write_all(rest.as_bytes()).unwrap();
        file.sync_all().unwrap();
        assert_eq!(s.reloader.check(false), Outcome::Settling);
        assert_eq!(s.names(), ["alice", "lab/tester"]);
        // Quiet from one look to the next: now it is the operator's file.
        let (change, _) = applied(s.reloader.check(false));
        assert_eq!(change.added, ["mac/new"]);
        assert!(change.removed.is_empty());
        // SIGHUP does not wait for the file to settle.
        std::fs::write(&s.path, config_text("", &[("alice", true)])).unwrap();
        let (change, _) = applied(s.reloader.check(true));
        assert_eq!(change.removed, ["lab/tester", "mac/new"]);
        assert_eq!(s.reloader.check(false), Outcome::Unchanged);
    }

    #[test]
    fn rejected_file_is_reported_without_its_lines() {
        let mut s = setup("no-lines-in-log");
        let hash = sha256_hex(b"token-of-alice");
        let text = config_text("", &[("alice", true), ("lab/tester", false)]);
        // Each breaks the line that holds the hash in its own way.
        let broken = [
            text.replacen(&format!("\"{hash}\""), &format!("\"{hash}"), 1),
            text.replacen(&format!("\"{hash}\""), &hash, 1),
            text.replacen(&format!("\"{hash}\""), &format!("\"{hash}\" x"), 1),
            text.replacen("owner = true", &format!("owner = \"{hash}\""), 1),
        ];
        for text in &broken {
            assert_ne!(
                text,
                &config_text("", &[("alice", true), ("lab/tester", false)])
            );
            s.write(text);
            let Outcome::Rejected(error) = s.reloader.check(false) else {
                panic!("must be rejected: {text}");
            };
            assert!(!error.contains(&hash[..8]), "{error}");
            assert!(
                error.contains("line ") && error.contains(&format!("{COMMAND} check")),
                "{error}"
            );
        }
    }
}
