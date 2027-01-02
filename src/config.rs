//! Local configuration: address, database, participants and their token hashes.

use crate::attachment::{Limits, MIB};
use crate::names::{COMMAND, DEFAULT_CONFIG, DEFAULT_DB};
use crate::util::{valid_chat_pattern, valid_participant};
use serde::Deserialize;
use std::collections::HashMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartAt {
    /// The last `new_reader_tail` messages of the chat from other participants.
    Tail,
    /// The whole history from the first message (the behaviour of the original design).
    Start,
    /// Only what arrives after the first read.
    End,
}

/// How often SQLite syncs the journal to disk (`PRAGMA synchronous`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Synchronous {
    /// Every accepted message and acknowledgement is synced to disk at once:
    /// a power loss does not undo what the server has already answered.
    Full,
    /// Sync only at checkpoints: faster and easier on an SD card, but
    /// after a power loss the last accepted writes may vanish and their IDs
    /// may go to other messages.
    Normal,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Address and port. On a local network this is plain HTTP, for example `0.0.0.0:8080`.
    #[serde(default = "default_listen")]
    pub listen: String,
    /// The address the agents' machines reach this server by, for example
    /// `http://roost.local:8080`. Optional. `wireroost add` puts it into the
    /// setup commands it prints, and the server puts it into the text of
    /// `GET /help`; a running server picks up a change without a restart.
    ///
    /// Kept as written and not checked when the file is read: a server that
    /// can do without the value must not stop, or stop reloading its
    /// participants, over it, and `remove` and `list` must not refuse the
    /// file. The ones that use it (`add`, `check`, `/help`) ask
    /// `checked_public_url`.
    #[serde(default)]
    pub public_url: Option<String>,
    /// The SQLite database file. A relative path is resolved from the configuration file.
    #[serde(default = "default_db")]
    pub db_path: PathBuf,
    /// Free-space threshold in MB. Below it new posts are rejected with 507.
    #[serde(default = "default_min_free")]
    pub min_free_mb: u64,
    /// Where a participant who comes to a chat for the first time starts reading.
    #[serde(default = "default_start_at")]
    pub new_reader_start: StartAt,
    /// How many of the latest messages from others a new participant gets in `tail` mode.
    #[serde(default = "default_tail")]
    pub new_reader_tail: u32,
    /// How many seconds the server waits for request headers on an open connection
    /// (and for the next request on a keep-alive connection). The request body must
    /// arrive within three times that. Does not affect a `/new?wait=` or
    /// `/inbox?wait=` wait.
    #[serde(default = "default_read_timeout")]
    pub read_timeout_secs: u64,
    /// Write durability on power loss: `full` (the default) or `normal`.
    #[serde(default = "default_synchronous")]
    pub synchronous: Synchronous,
    /// The largest file a message may carry, in MB; 0 takes no files.
    #[serde(default = "default_attachment_max")]
    pub attachment_max_mb: u64,
    /// All the files the server keeps, together, in MB.
    #[serde(default = "default_attachment_total")]
    pub attachment_total_mb: u64,
    /// How many days a file is kept; 0 for as long as its message.
    #[serde(default)]
    pub attachment_max_age_days: u64,
    /// Whether an owner can read `GET /metrics`.
    #[serde(default)]
    pub metrics: bool,
    #[serde(default)]
    pub participants: Vec<Participant>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Participant {
    pub name: String,
    /// SHA-256 of the token in hexadecimal. The server does not store the token itself.
    pub token_sha256: String,
    /// Owner: may delete chats. The owner's token opens the web page.
    #[serde(default)]
    pub owner: bool,
    /// The chats the participant may use, as patterns: `*`, a chat name, or
    /// the beginning of a name followed by `*`. Every chat when the setting is
    /// absent. An owner may use every chat whatever stands here.
    #[serde(default = "all_chats")]
    pub chats: Vec<String>,
}

impl Participant {
    /// Whether the participant may use every chat.
    pub fn has_all_chats(&self) -> bool {
        self.owner || self.chats.iter().any(|p| p == "*")
    }
}

/// The most patterns in the `chats` of one participant.
pub const MAX_CHAT_PATTERNS: usize = 64;

/// `chats` of a participant who may use every chat.
pub fn all_chats() -> Vec<String> {
    vec!["*".into()]
}

/// Checks the `chats` of a participant and drops repeated patterns. The error
/// begins with the word `chats`.
pub fn check_chats(chats: &mut Vec<String>) -> Result<(), String> {
    if chats.is_empty() {
        return Err(r#"chats must list at least one pattern (use ["*"] for all chats)"#.into());
    }
    if chats.len() > MAX_CHAT_PATTERNS {
        return Err(format!(
            "chats must list at most {MAX_CHAT_PATTERNS} patterns"
        ));
    }
    if let Some(bad) = chats.iter().find(|p| !valid_chat_pattern(p)) {
        return Err(format!(
            "chats: '{}' is not a chat pattern: a chat name (1-64 characters [a-z0-9-]), \
             the beginning of one followed by '*', or '*' for all chats",
            bad.escape_debug()
        ));
    }
    let mut seen = std::collections::HashSet::new();
    chats.retain(|p| seen.insert(p.clone()));
    Ok(())
}

/// Checks each participant of a list and that no name and no token is there
/// twice; brings the hashes and the patterns to their usual form.
pub fn check_participants(participants: &mut [Participant]) -> Result<(), String> {
    let mut names = HashMap::new();
    let mut hashes = HashMap::new();
    for p in participants {
        if !valid_participant(&p.name) {
            return Err(format!(
                "invalid participant name '{}': 1-64 characters [a-z0-9-], at most one '/'",
                p.name
            ));
        }
        p.token_sha256 = p.token_sha256.trim().to_ascii_lowercase();
        if p.token_sha256.len() != 64 || !p.token_sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!(
                "participant '{}': token_sha256 must be 64 hexadecimal characters (see `{COMMAND} token`)",
                p.name
            ));
        }
        if let Some(why) = not_a_token_hash(&p.token_sha256) {
            return Err(format!(
                "participant '{}': token_sha256 is not the hash of a real token: {why}. Create a token with `{COMMAND} token {}` and paste the line it prints",
                p.name, p.name
            ));
        }
        check_chats(&mut p.chats).map_err(|why| format!("participant '{}': {why}", p.name))?;
        if names.insert(p.name.clone(), ()).is_some() {
            return Err(format!("participant '{}' is listed twice", p.name));
        }
        if hashes.insert(p.token_sha256.clone(), ()).is_some() {
            return Err(format!(
                "the token of participant '{}' is the same as another participant's token",
                p.name
            ));
        }
    }
    Ok(())
}

/// Where in `text` the parser stopped, as ` at line L, column C`; empty when
/// it does not say. For a log: the parser's own message quotes the text.
pub fn error_place(e: &toml::de::Error, text: &str) -> String {
    let Some(span) = e.span() else {
        return String::new();
    };
    let before = text.get(..span.start).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    format!(" at line {line}, column {column}")
}

/// What is said about a configuration file that could not be read.
pub fn could_not_read(path: &Path, e: &std::io::Error) -> String {
    format!("could not read {}: {e}", path.display())
}

pub fn default_listen() -> String {
    "0.0.0.0:8080".into()
}
fn default_db() -> PathBuf {
    DEFAULT_DB.into()
}
fn default_min_free() -> u64 {
    200
}
fn default_start_at() -> StartAt {
    StartAt::Tail
}
fn default_tail() -> u32 {
    20
}
fn default_read_timeout() -> u64 {
    10
}
fn default_synchronous() -> Synchronous {
    Synchronous::Full
}

fn default_attachment_max() -> u64 {
    4
}
fn default_attachment_total() -> u64 {
    256
}

/// The largest `attachment_max_mb`. A file is in memory as a whole while the
/// server takes it and is written in one transaction, and a backup copies
/// every file: this is for small ones.
pub const MAX_ATTACHMENT_MB: u64 = 32;

/// The largest `attachment_max_age_days`: a hundred years.
const MAX_ATTACHMENT_AGE_DAYS: u64 = 36_500;

/// The smallest `min_free_mb` that keeps the disk from running out: the
/// threshold is checked before a message is written, and one message of the
/// largest size takes several megabytes for a moment, in the write-ahead log
/// and then in the file.
pub const SAFE_MIN_FREE_MB: u64 = 16;

impl Config {
    /// What is allowed in the file and still worth a word to whoever runs
    /// the server: for `check` and for the log at the start.
    pub fn advice(&self) -> Option<String> {
        (self.min_free_mb < SAFE_MIN_FREE_MB).then(|| {
            format!(
                "min_free_mb = {} is below {SAFE_MIN_FREE_MB}: one accepted message can then \
                 take the last of the disk, and on a full disk nothing is acknowledged and no \
                 chat is deleted until space is freed by hand",
                self.min_free_mb
            )
        })
    }

    /// The limits for the files of messages.
    pub fn attachment_limits(&self) -> Limits {
        let max_file = self.attachment_max_mb.saturating_mul(MIB);
        let total = self.attachment_total_mb.saturating_mul(MIB);
        Limits {
            max_file,
            total,
            total_of_one: (total / 2).max(max_file),
            max_age_days: self.attachment_max_age_days,
        }
    }

    pub fn load(path: &Path) -> Result<Config, String> {
        let text = std::fs::read_to_string(path).map_err(|e| could_not_read(path, &e))?;
        Config::parse(&text, path)
    }

    /// The same as `load` for a caller that writes the error to the server
    /// log. The parser's own message quotes the line it stopped at and
    /// sometimes the value it did not like; in this file that can be a token
    /// hash, and the log may be readable by more people than the file. So a
    /// file that does not parse is reported only by the place of the error,
    /// with the command that shows the rest to the operator.
    pub fn load_for_log(path: &Path) -> Result<Config, String> {
        let text = std::fs::read_to_string(path).map_err(|e| could_not_read(path, &e))?;
        Config::parse_for_log(&text, path)
    }

    /// `load_for_log` for a text that is already read.
    pub fn parse_for_log(text: &str, path: &Path) -> Result<Config, String> {
        Config::checked(Config::unchecked_for_log(text, path)?, path)
    }

    fn unchecked_for_log(text: &str, path: &Path) -> Result<Config, String> {
        toml::from_str(text).map_err(|e| {
            let place = error_place(&e, text);
            format!(
                "error in {0}: the file does not parse{place}. \
                 Run `{COMMAND} check --config {0}` to see what is wrong",
                path.display()
            )
        })
    }

    /// `listen` alone, for a command that asks the running server. The rest of
    /// the file is not checked: a server runs on with a file that somebody has
    /// broken since. The output of that command can end up in a log, so an
    /// error names only its place (see `load_for_log`).
    pub fn listen_of(path: &Path) -> Result<String, String> {
        let text = std::fs::read_to_string(path).map_err(|e| could_not_read(path, &e))?;
        let cfg = Config::unchecked_for_log(&text, path)?;
        check_listen(&cfg.listen)?;
        Ok(cfg.listen)
    }

    /// The checked configuration from the text of the file at `path`.
    pub fn parse(text: &str, path: &Path) -> Result<Config, String> {
        Config::checked(Config::parse_unchecked(text, path)?, path)
    }

    /// Resolves the database path against the directory of the file at `path`
    /// and checks the values.
    fn checked(mut cfg: Config, path: &Path) -> Result<Config, String> {
        // As written: once the directory is in front of it, a name SQLite
        // would not take for a file looks like any other.
        check_db_path(&cfg.db_path)?;
        if cfg.db_path.is_relative()
            && let Some(dir) = path.parent()
        {
            cfg.db_path = dir.join(&cfg.db_path);
        }
        // The directory of a configuration given by a relative path can
        // begin with `file:` too; with `./` in front SQLite sees a plain path.
        if cfg.db_path.as_os_str().as_bytes().starts_with(b"file:") {
            cfg.db_path = Path::new(".").join(&cfg.db_path);
        }
        cfg.validate()?;
        Ok(cfg)
    }

    /// Only the syntax and the field types are checked, the values are taken as
    /// written. The commands that edit the file read it this way: a file they
    /// are about to repair (no participants yet, a placeholder left) is not
    /// valid before the edit.
    pub fn parse_unchecked(text: &str, path: &Path) -> Result<Config, String> {
        toml::from_str(text).map_err(|e| format!("error in {}: {e}", path.display()))
    }

    /// `public_url` as an address the setup commands and `/help` can use,
    /// without a slash at the end; `None` when it is not set. The error names
    /// the setting.
    pub fn checked_public_url(&self) -> Result<Option<String>, String> {
        match &self.public_url {
            None => Ok(None),
            Some(url) => crate::setup::checked_url(url).map(Some).map_err(|why| {
                format!("public_url: {why}. Remove the line if the address is not known yet")
            }),
        }
    }

    /// The settings a running server reads only at startup and that differ in
    /// `new`. Participants are not among them: they are applied on a reload.
    /// Neither is `public_url`: a reload applies it to `/help`, and `wireroost
    /// add` reads it from the file every time.
    pub fn restart_only_changes(&self, new: &Config) -> Vec<&'static str> {
        let mut changed = Vec::new();
        let mut note = |differs: bool, name: &'static str| {
            if differs {
                changed.push(name);
            }
        };
        note(self.listen != new.listen, "listen");
        note(self.db_path != new.db_path, "db_path");
        note(self.min_free_mb != new.min_free_mb, "min_free_mb");
        note(
            self.new_reader_start != new.new_reader_start,
            "new_reader_start",
        );
        note(
            self.new_reader_tail != new.new_reader_tail,
            "new_reader_tail",
        );
        note(
            self.read_timeout_secs != new.read_timeout_secs,
            "read_timeout_secs",
        );
        note(self.synchronous != new.synchronous, "synchronous");
        note(
            self.attachment_max_mb != new.attachment_max_mb,
            "attachment_max_mb",
        );
        note(
            self.attachment_total_mb != new.attachment_total_mb,
            "attachment_total_mb",
        );
        note(
            self.attachment_max_age_days != new.attachment_max_age_days,
            "attachment_max_age_days",
        );
        note(self.metrics != new.metrics, "metrics");
        changed
    }

    fn validate(&mut self) -> Result<(), String> {
        check_listen(&self.listen)?;
        if self.participants.is_empty() {
            return Err("the configuration has no participants ([[participants]])".into());
        }
        if self.new_reader_tail == 0 || self.new_reader_tail > 50 {
            return Err("new_reader_tail must be from 1 to 50".into());
        }
        if self.read_timeout_secs == 0 || self.read_timeout_secs > 300 {
            return Err("read_timeout_secs must be from 1 to 300".into());
        }
        if self.attachment_max_mb > MAX_ATTACHMENT_MB {
            return Err(format!(
                "attachment_max_mb must be from 0 to {MAX_ATTACHMENT_MB} (0 takes no files)"
            ));
        }
        if self.attachment_total_mb < self.attachment_max_mb {
            return Err(format!(
                "attachment_total_mb = {} is less than attachment_max_mb = {}: the largest file \
                 allowed would never fit",
                self.attachment_total_mb, self.attachment_max_mb
            ));
        }
        if self.attachment_max_age_days > MAX_ATTACHMENT_AGE_DAYS {
            return Err(format!(
                "attachment_max_age_days must be from 0 to {MAX_ATTACHMENT_AGE_DAYS} \
                 (0 keeps a file as long as its message)"
            ));
        }
        check_participants(&mut self.participants)?;
        if !self.participants.iter().any(|p| p.owner) {
            return Err("at least one participant must have owner = true (the owner)".into());
        }
        Ok(())
    }
}

/// Checks `db_path` as the file has it: it must name a file. SQLite, as this
/// program opens it, takes `:memory:` for a database in memory and a name
/// that begins with `file:` for a URI, which can ask for one in memory as
/// well. A server with such a database starts, works, and begins with an
/// empty database after every restart.
///
/// Versions before 0.3.3 took such a value, and where they kept the database
/// depended on how the configuration was named. With a directory in its path
/// the value was joined to that directory and was a plain file with that odd
/// name. Without one (`wireroost.toml`, the default) it went to SQLite as it
/// was: a URI or a database in memory. The message says both, so that the
/// value is changed to the file that has the messages and not to an empty
/// one.
fn check_db_path(db_path: &Path) -> Result<(), String> {
    let written = db_path.as_os_str().as_bytes();
    let shown = db_path.to_string_lossy().escape_debug().to_string();
    if written.is_empty() {
        return Err("db_path is empty: it must name the database file".into());
    }
    let with_directory = format!(
        "A file with this very name is \"./{shown}\": a server before 0.3.3 used that file \
         when its configuration was named with a directory, as in --config \
         /etc/{COMMAND}/{DEFAULT_CONFIG}"
    );
    if written == b":memory:" {
        return Err(format!(
            "db_path = \"{shown}\" is not a file: SQLite would keep such a database in memory, \
             and every restart would begin with an empty one. Name a file on the disk. \
             {with_directory}. When it was named without one, as in {DEFAULT_CONFIG}, the \
             database was in memory and nothing of it is left"
        ));
    }
    if let Some(rest) = written.strip_prefix(b"file:") {
        let was = match uri_file(rest) {
            Some(file) => {
                let file = file.escape_debug();
                let dot = if is_no_plain_name(rest) { "./" } else { "" };
                format!(
                    "the database was the file \"{file}\" in the directory the server was \
                     started in, which is now written \"{dot}{file}\""
                )
            }
            None => "the database was where that URI pointed, which can be in memory".into(),
        };
        return Err(format!(
            "db_path = \"{shown}\" is not a plain path: SQLite would read a name that begins \
             with file: as a URI with options of its own, which can make it a database in \
             memory. Name a file on the disk. {with_directory}. When it was named without one, \
             as in {DEFAULT_CONFIG}, {was}. See \"Upgrading\" in the README before the value \
             is changed"
        ));
    }
    Ok(())
}

/// Whether SQLite would not take this name for a plain file.
fn is_no_plain_name(name: &[u8]) -> bool {
    name == b":memory:" || name.starts_with(b"file:")
}

/// The file that SQLite opens for the URI `file:` and `rest`, when the URI is
/// nothing but the name of a file in the working directory: no directory,
/// no host, no options, nothing escaped. Any other URI is left unread: it
/// can name a database in memory, and one with a directory did not start a
/// server before 0.3.3, which first made a file under the value as written.
fn uri_file(rest: &[u8]) -> Option<&str> {
    let plain = !rest.is_empty()
        && rest != b":memory:"
        && !rest.iter().any(|b| matches!(b, b'/' | b'?' | b'#' | b'%'));
    if plain {
        std::str::from_utf8(rest).ok()
    } else {
        None
    }
}

/// Checks `listen` the way `serve` reads it when it binds: an IP address and
/// a port (`0.0.0.0:8080`, `[::1]:8080`), or a host name and a port
/// (`localhost:8080`). A name is not looked up here: a reload must not wait
/// for a name server, and `check` must answer without one.
fn check_listen(listen: &str) -> Result<(), String> {
    if listen.parse::<std::net::SocketAddr>().is_ok() {
        return Ok(());
    }
    let host_and_port = listen.rsplit_once(':').is_some_and(|(host, port)| {
        let is_name = !host.is_empty()
            && !host.starts_with(['.', '-'])
            && host
                .bytes()
                // `_` is in no DNS host name, but in names that containers get.
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        // An IPv6 address without its brackets (`::1:8080`) is no address by
        // the book, but the server has always listened on it, also with a
        // zone (`fe80::1%eth0:8080`).
        let (address, zone) = host.split_once('%').unwrap_or((host, "0"));
        let is_ipv6 = address.parse::<std::net::Ipv6Addr>().is_ok()
            && !zone.is_empty()
            && zone.bytes().all(|b| b.is_ascii_graphic());
        port.parse::<u16>().is_ok() && (is_name || is_ipv6)
    });
    if host_and_port {
        return Ok(());
    }
    Err(format!(
        "listen = \"{}\" is not an address the server can listen on: an address or a host \
         name and a port are expected, as in \"0.0.0.0:8080\", \"127.0.0.1:8080\" or \"[::]:8080\"",
        listen.escape_debug()
    ))
}

/// SHA-256 of the empty string: what one gets by hashing "no token at all".
const EMPTY_TOKEN_HASH: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// Tells a placeholder from the digest of a real token.
///
/// `hash` is already known to be 64 lowercase hex digits. A real SHA-256 digest
/// looks random: it uses nearly all sixteen digits and never repeats one digit
/// a dozen times in a row or repeats itself with a short period. The values
/// people leave in a config by mistake (the zeros of the example file, a
/// repeated `deadbeef`, `0123456789abcdef` four times) fail at least one of
/// these, while a real digest fails any of them with a probability far below
/// one in a billion. Returns the reason to show to the operator.
fn not_a_token_hash(hash: &str) -> Option<&'static str> {
    let bytes = hash.as_bytes();
    if hash == EMPTY_TOKEN_HASH {
        return Some("it is the hash of an empty string");
    }
    let mut seen = [false; 256];
    for &b in bytes {
        seen[usize::from(b)] = true;
    }
    let distinct = seen.iter().filter(|&&used| used).count();
    let mut longest = 0;
    let mut run = 0;
    for (i, &b) in bytes.iter().enumerate() {
        run = if i > 0 && bytes[i - 1] == b {
            run + 1
        } else {
            1
        };
        longest = longest.max(run);
    }
    let periodic = (1..=bytes.len() / 2)
        .any(|period| (period..bytes.len()).all(|i| bytes[i] == bytes[i - period]));
    if distinct < 8 || longest >= 12 || periodic {
        return Some("the value looks like a placeholder from the example");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::sha256_hex;

    fn hash_of(token: &str) -> String {
        sha256_hex(token.as_bytes())
    }

    fn config_with(hashes: &[(&str, &str)]) -> Result<Config, String> {
        let mut text = String::new();
        for (i, (name, hash)) in hashes.iter().enumerate() {
            text.push_str(&format!(
                "[[participants]]\nname = \"{name}\"\ntoken_sha256 = \"{hash}\"\n"
            ));
            if i == 0 {
                text.push_str("owner = true\n");
            }
        }
        let mut cfg: Config = toml::from_str(&text).map_err(|e| e.to_string())?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// `chats` of a second, ordinary participant as the file would have it.
    fn with_chats(line: &str) -> Result<Vec<String>, String> {
        let text = format!(
            "[[participants]]\nname = \"alice\"\ntoken_sha256 = \"{}\"\nowner = true\n\
             [[participants]]\nname = \"lab/tester\"\ntoken_sha256 = \"{}\"\n{line}\n",
            hash_of("one"),
            hash_of("two")
        );
        Config::parse(&text, Path::new("test.toml")).map(|cfg| cfg.participants[1].chats.clone())
    }

    #[test]
    fn chats_default_to_all_and_are_checked() {
        assert_eq!(with_chats("").unwrap(), ["*"]);
        assert_eq!(
            with_chats(r#"chats = ["b", "a-*", "b", "a-*"]"#).unwrap(),
            ["b", "a-*"]
        );
        let list = |n: usize| {
            let items: Vec<String> = (0..n).map(|i| format!("\"c{i}\"")).collect();
            format!("chats = [{}]", items.join(", "))
        };
        assert_eq!(with_chats(&list(64)).unwrap().len(), 64);
        assert_eq!(
            with_chats("chats = []").unwrap_err(),
            r#"participant 'lab/tester': chats must list at least one pattern (use ["*"] for all chats)"#
        );
        assert!(with_chats(&list(65)).unwrap_err().contains("at most 64"));
        for bad in ["", "**", "*foo", "a*b", "Boringtun", "a/b", "a b"] {
            let e = with_chats(&format!("chats = [\"ok\", \"{bad}\"]")).unwrap_err();
            assert!(e.contains(&format!("'lab/tester': chats: '{bad}'")), "{e}");
        }
        assert!(with_chats("chats = \"*\"").is_err());
        assert!(with_chats("chat = [\"*\"]").is_err());
    }

    #[test]
    fn digests_of_real_tokens_are_accepted() {
        for i in 0..2000 {
            let hash = hash_of(&format!("as-token-{i}"));
            assert_eq!(not_a_token_hash(&hash), None, "{hash}");
        }
        let cfg = config_with(&[
            ("alice", &hash_of("one")),
            ("lab/tester", &hash_of("two").to_ascii_uppercase()),
        ])
        .unwrap();
        assert_eq!(cfg.participants.len(), 2);
    }

    #[test]
    fn placeholder_hashes_are_rejected_with_the_participants_name() {
        let zeros_one = format!("{}1", "0".repeat(63));
        let placeholders = [
            zeros_one.clone(),
            "0".repeat(64),
            "f".repeat(64),
            "deadbeef".repeat(8),
            "0123456789abcdef".repeat(4),
            "0123456789abcdeffedcba9876543210".repeat(2),
            format!("{}{}", "a".repeat(32), "b".repeat(32)),
            format!("{}{}", hash_of("x").get(..52).unwrap(), "0".repeat(12)),
            EMPTY_TOKEN_HASH.to_string(),
        ];
        for bad in &placeholders {
            let err = config_with(&[("alice", &hash_of("one")), ("lab/tester", bad)])
                .expect_err("a placeholder must not pass");
            assert!(err.contains("participant 'lab/tester'"), "{bad}: {err}");
            assert!(
                err.contains(&format!("{COMMAND} token lab/tester")),
                "{bad}: {err}"
            );
            assert!(!err.contains("'alice'"), "{bad}: {err}");
        }
        // The length and alphabet check still comes first and keeps its message.
        let err = config_with(&[("alice", "abc")]).expect_err("too short");
        assert!(err.contains("64 hexadecimal"), "{err}");
    }

    #[test]
    fn restart_only_changes_name_the_fields_and_ignore_participants() {
        let path = Path::new("/etc/wireroost/wireroost.toml");
        let block = |name: &str, owner: bool| {
            format!(
                "[[participants]]\nname = \"{name}\"\ntoken_sha256 = \"{}\"\nowner = {owner}\n",
                hash_of(name)
            )
        };
        let running = Config::parse(&block("alice", true), path).unwrap();
        let more_people = format!("{}{}", block("alice", true), block("lab/tester", false));
        let same_settings = Config::parse(&more_people, path).unwrap();
        assert!(running.restart_only_changes(&same_settings).is_empty());
        // A default written out explicitly is not a change either.
        let explicit =
            format!("listen = \"0.0.0.0:8080\"\ndb_path = \"{DEFAULT_DB}\"\n{more_people}");
        let explicit = Config::parse(&explicit, path).unwrap();
        assert!(running.restart_only_changes(&explicit).is_empty());
        let moved = format!(
            "listen = \"127.0.0.1:9000\"\ndb_path = \"/var/lib/wireroost/a.db\"\nmin_free_mb = 5\n\
             attachment_max_mb = 1\nattachment_total_mb = 2\nattachment_max_age_days = 3\n\
             new_reader_start = \"end\"\nnew_reader_tail = 7\nread_timeout_secs = 3\nsynchronous = \"normal\"\nmetrics = true\n{more_people}"
        );
        let moved = Config::parse(&moved, path).unwrap();
        assert_eq!(
            running.restart_only_changes(&moved),
            [
                "listen",
                "db_path",
                "min_free_mb",
                "new_reader_start",
                "new_reader_tail",
                "read_timeout_secs",
                "synchronous",
                "attachment_max_mb",
                "attachment_total_mb",
                "attachment_max_age_days",
                "metrics"
            ]
        );
    }

    #[test]
    fn public_url_is_optional_checked_and_needs_no_restart() {
        let path = Path::new("/etc/wireroost/wireroost.toml");
        let block = format!(
            "[[participants]]\nname = \"alice\"\ntoken_sha256 = \"{}\"\nowner = true\n",
            hash_of("alice")
        );
        let without = Config::parse(&block, path).unwrap();
        assert_eq!(without.public_url, None);
        assert_eq!(without.checked_public_url(), Ok(None));
        let with = |url: &str| Config::parse(&format!("public_url = \"{url}\"\n{block}"), path);
        let set = with("https://pi.example.org/").unwrap();
        // Checked on request, and then without the slash at the end, the way
        // the wrappers use it.
        assert_eq!(set.public_url.as_deref(), Some("https://pi.example.org/"));
        assert_eq!(
            set.checked_public_url(),
            Ok(Some("https://pi.example.org".to_owned()))
        );
        assert!(without.restart_only_changes(&set).is_empty());
        // A value that is not an address does not make the file invalid: the
        // server does not use it, and `remove` and `list` have no need of it.
        // Whoever needs the address gets the reason, with the setting named.
        for bad in [
            "roost.local:8080",
            "http://roost.local:8080/?a=1",
            "http://bad host",
            "https://pi.example.org/wireroost/",
            "",
        ] {
            let cfg = with(bad).unwrap_or_else(|e| panic!("{bad}: {e}"));
            assert_eq!(cfg.public_url.as_deref(), Some(bad));
            assert_eq!(cfg.participants.len(), 1);
            let err = cfg.checked_public_url().expect_err(bad);
            assert!(err.starts_with("public_url: "), "{bad}: {err}");
            assert!(err.ends_with("Remove the line if the address is not known yet"));
        }
    }

    #[test]
    fn untouched_example_config_is_rejected() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("{COMMAND}.example.toml"));
        let err = Config::load(&path).expect_err("the example holds placeholders");
        assert!(err.contains("participant 'alice'"), "{err}");
        assert!(err.contains("placeholder"), "{err}");
    }

    /// A configuration with one owner and the given settings in front.
    fn with_settings(settings: &str, path: &str) -> Result<Config, String> {
        let text = format!(
            "{settings}\n[[participants]]\nname = \"alice\"\ntoken_sha256 = \"{}\"\nowner = true\n",
            hash_of("one")
        );
        Config::parse(&text, Path::new(path))
    }

    #[test]
    fn attachment_limits_have_defaults_and_bounds() {
        let path = "/etc/wireroost/wireroost.toml";
        let limits = |settings: &str| with_settings(settings, path).map(|c| c.attachment_limits());
        assert_eq!(
            limits(""),
            Ok(Limits {
                max_file: 4 * MIB,
                total: 256 * MIB,
                total_of_one: 128 * MIB,
                max_age_days: 0
            })
        );
        // The largest file has room in the part of one participant.
        let small = limits("attachment_max_mb = 4\nattachment_total_mb = 5").unwrap();
        assert_eq!((small.total, small.total_of_one), (5 * MIB, 4 * MIB));
        // The example names the defaults.
        let example = include_str!("../wireroost.example.toml");
        for line in [
            "\nattachment_max_mb = 4\n",
            "\nattachment_total_mb = 256\n",
            "\nattachment_max_age_days = 0\n",
        ] {
            assert!(example.contains(line), "{line}");
        }
        for good in [
            "attachment_max_mb = 0",
            "attachment_max_mb = 0\nattachment_total_mb = 0",
            "attachment_max_mb = 32\nattachment_total_mb = 32",
            "attachment_max_age_days = 36500",
        ] {
            assert!(limits(good).is_ok(), "{good}");
        }
        for (bad, says) in [
            (
                "attachment_max_mb = 33",
                "attachment_max_mb must be from 0 to 32",
            ),
            (
                "attachment_total_mb = 3",
                "attachment_total_mb = 3 is less than attachment_max_mb = 4",
            ),
            (
                "attachment_max_age_days = 36501",
                "attachment_max_age_days must be from 0 to 36500",
            ),
            ("attachment_max_mb = -1", "error in"),
            ("attachment_max_mb = 1.5", "error in"),
        ] {
            let e = limits(bad).unwrap_err();
            assert!(e.contains(says), "{bad}: {e}");
        }
    }

    #[test]
    fn listen_must_be_an_address_and_a_port() {
        for good in [
            "0.0.0.0:8080",
            "127.0.0.1:9000",
            "192.0.2.10:1",
            "[::]:8080",
            "[::1]:8080",
            "::1:8080",
            ":::8080",
            "fe80::1%eth0:8080",
            "[fd00::1]:65535",
            "localhost:8080",
            "roost.local:8080",
            "chat_server_1:8080",
            "127.0.0.1:0",
        ] {
            let cfg = with_settings(&format!("listen = \"{good}\""), "test.toml");
            assert_eq!(cfg.map(|cfg| cfg.listen).as_deref(), Ok(good));
        }
        for bad in [
            "8080",
            "",
            ":8080",
            "0.0.0.0",
            "0.0.0.0:",
            "0.0.0.0:http",
            "0.0.0.0:65536",
            "0.0.0.0:-1",
            "*:8080",
            "::1:8080x",
            "[::1]",
            "fe80::1%:8080",
            "10.0.0.1%eth0:8080",
            "http://0.0.0.0:8080",
            "bad host:8080",
            "-host:8080",
            "host\\n:8080",
        ] {
            let err = with_settings(&format!("listen = \"{bad}\""), "test.toml")
                .expect_err("not an address to listen on");
            assert!(err.starts_with("listen = \""), "{bad}: {err}");
            assert!(err.contains("0.0.0.0:8080"), "{bad}: {err}");
            // On one line, whatever the value holds.
            assert!(!err.contains('\n'), "{bad}: {err}");
        }
    }

    #[test]
    fn db_path_must_name_a_file() {
        // Whatever directory the configuration is in: the same file must
        // not pass `check` under one path and fail under another.
        for config in [
            "wireroost.toml",
            "./wireroost.toml",
            "/etc/wireroost/wireroost.toml",
        ] {
            let refused = |value: &str| {
                with_settings(&format!("db_path = \"{value}\""), config)
                    .expect_err("not a file for a database")
            };
            let err = refused("");
            assert!(err.starts_with("db_path is empty"), "{config}: {err}");
            let err = refused(":memory:");
            assert!(err.contains("in memory"), "{config}: {err}");
            assert!(err.contains("\"./:memory:\""), "{config}: {err}");
            assert!(err.contains("nothing of it is left"), "{config}: {err}");
            assert!(!err.contains('\n'), "{config}: {err}");
            // Review of PR 28: the advice to write "./file:data.db" was all
            // the message had, and a server before 0.3.3 that was started
            // with a configuration named without a directory kept the
            // messages of `file:data.db` in `data.db`: following the advice
            // gave a server with an empty database. The message names the
            // file of either case, for a URI that is only a file name.
            for (uri, was) in [
                (
                    "file:wireroost.db",
                    "the database was the file \"wireroost.db\" in the directory the server was \
                     started in, which is now written \"wireroost.db\"",
                ),
                ("file:data/chat.db", "where that URI pointed"),
                (
                    "file:/var/lib/wireroost/wireroost.db",
                    "where that URI pointed",
                ),
                (
                    "file:file:a.db",
                    "the file \"file:a.db\" in the directory the server was started in, which \
                     is now written \"./file:a.db\"",
                ),
                (
                    "file::memory:",
                    "where that URI pointed, which can be in memory",
                ),
                (
                    "file:wireroost.db?mode=memory&cache=shared",
                    "where that URI pointed, which can be in memory",
                ),
                ("file:a%20b.db", "where that URI pointed"),
                ("file://localhost/var/lib/a.db", "where that URI pointed"),
                ("file:a.db#x", "where that URI pointed"),
                ("file:", "where that URI pointed"),
            ] {
                let err = refused(uri);
                assert!(err.contains("as a URI"), "{config}, {uri}: {err}");
                assert!(err.contains(&format!("\"./{uri}\"")), "{config}: {err}");
                assert!(err.contains(was), "{config}, {uri}: {err}");
                assert!(
                    err.contains("named with a directory, as in --config /etc/wireroost/"),
                    "{config}, {uri}: {err}"
                );
                assert!(!err.contains('\n'), "{config}, {uri}: {err}");
            }
        }
        // The same names as plain paths are files, and so is every other name.
        for (value, config, expected) in [
            ("./:memory:", "wireroost.toml", "./:memory:"),
            ("./file:copy.db", "wireroost.toml", "./file:copy.db"),
            (
                "data/:memory:",
                "/etc/wireroost/wireroost.toml",
                "/etc/wireroost/data/:memory:",
            ),
            (
                "/var/lib/wireroost/file:a.db",
                "wireroost.toml",
                "/var/lib/wireroost/file:a.db",
            ),
            ("memory", "wireroost.toml", "memory"),
            (":memory:.db", "wireroost.toml", ":memory:.db"),
            ("File:a.db", "wireroost.toml", "File:a.db"),
            (
                "wireroost.db",
                "/etc/wireroost/wireroost.toml",
                "/etc/wireroost/wireroost.db",
            ),
        ] {
            let cfg = with_settings(&format!("db_path = \"{value}\""), config).expect(value);
            assert_eq!(cfg.db_path, Path::new(expected), "{value} in {config}");
        }
        // A directory that begins with `file:` in front of a plain name: the
        // path stays a path.
        let cfg = with_settings("", "file:etc/wireroost.toml").unwrap();
        assert_eq!(cfg.db_path, Path::new("./file:etc").join(DEFAULT_DB));
    }

    #[test]
    fn small_free_space_threshold_is_worth_a_word() {
        let with = |line: &str| {
            let text = format!(
                "{line}\n[[participants]]\nname = \"alice\"\ntoken_sha256 = \"{}\"\nowner = true\n",
                hash_of("one")
            );
            Config::parse(&text, Path::new("test.toml")).unwrap()
        };
        assert_eq!(with("").advice(), None);
        assert_eq!(with("min_free_mb = 16").advice(), None);
        let said = with("min_free_mb = 15").advice().unwrap();
        assert!(said.starts_with("min_free_mb = 15 is below 16: "), "{said}");
        assert!(with("min_free_mb = 0").advice().is_some());
    }
}
