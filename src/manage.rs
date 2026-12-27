//! Participants from the command line: `add`, `remove` and `list`.
//!
//! `add` and `remove` edit the text of the configuration file instead of
//! writing the parsed configuration back, so the operator's comments, key order
//! and formatting stay as they are. Every edit is checked before it is
//! written: the new text is parsed again and must describe exactly the old
//! configuration plus or minus the one participant. A file laid out in a way
//! the editor does not understand is refused and left untouched.
//!
//! The file is replaced atomically (a temporary file in the same directory,
//! `fsync`, `rename`), so a crash or a full disk leaves either the old file or
//! the new one, never a part of it. A running server sees the change the same
//! way and reloads the participants by itself (see `reload.rs`).
//!
//! The token of a new participant exists only on the screen of whoever ran
//! `add`. So `add` shows it before it is done: when the token cannot be
//! shown (the output is closed or goes to a full disk), the file is put back
//! and the participant is not added.

use crate::config::{Config, Participant, all_chats, check_chats};
use crate::managed::{self, Entry, toml_list};
use crate::names::COMMAND;
use crate::util;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const NAME_RULE: &str = "1-64 characters [a-z0-9-], at most one '/'";

/// Adds a participant with a fresh token. The file gets only its SHA-256.
/// `chats` are the patterns of the chats it may use; the file gets them unless
/// they are the default, every chat.
///
/// `accept` sees the configuration as the edit would leave it, before the
/// file is touched, and may refuse it: then nothing is changed.
///
/// `show` is given the token once the file is written and must hand it to
/// the operator. If it fails, nobody has the token: the file is put back as
/// it was and the command fails, instead of leaving a participant that
/// nobody can connect as. Along with the token `show` gets the configuration
/// that was just written, for what it tells the operator about the server
/// (its address for the setup commands).
///
/// Returns warnings: things the operator should know about that did not stop
/// the command.
pub fn add(
    path: &Path,
    name: &str,
    owner: bool,
    mut chats: Vec<String>,
    accept: impl Fn(&Config) -> Result<(), String>,
    show: impl FnOnce(&str, &Config) -> std::io::Result<()>,
) -> Result<Vec<String>, String> {
    if !util::valid_participant(name) {
        return Err(format!("invalid name '{name}': {NAME_RULE}"));
    }
    check_chats(&mut chats)?;
    let token = util::random_token().map_err(|e| format!("could not get random bytes: {e}"))?;
    let new = Participant {
        name: name.to_owned(),
        token_sha256: util::sha256_hex(token.as_bytes()),
        owner,
        chats,
    };
    // The configuration as the edit leaves it, read from the same text that
    // goes into the file.
    let written = std::cell::Cell::new(None);
    let edit = |text: &str| {
        let new_text = add_to_text(text, path, &new)?;
        let cfg = Config::parse(&new_text, path)?;
        accept(&cfg)?;
        written.set(Some(cfg));
        Ok(new_text)
    };
    let confirm = || match written.take() {
        Some(cfg) => show(&token, &cfg),
        // Not reachable: `confirm` runs only after `edit` succeeded.
        None => Err(std::io::Error::other("the new configuration was not read")),
    };
    match update(path, edit, confirm) {
        Ok(warnings) => Ok(warnings),
        Err(failure) => Err(unconfirmed(name, path, failure)),
    }
}

/// What `add` says when it did not add `name`.
fn unconfirmed(name: &str, path: &Path, failure: Failure) -> String {
    match failure {
        Failure::Refused(why) => why,
        Failure::Unconfirmed {
            why,
            put_back: Ok(lost),
        } if lost.is_empty() => format!(
            "could not print the token of '{name}': {why}. '{name}' was not added: {} was put back as it was",
            path.display()
        ),
        // The text is the old one again. What else the file had and has not
        // now (its owner, most often) is said, not passed over.
        Failure::Unconfirmed {
            why,
            put_back: Ok(lost),
        } => format!(
            "could not print the token of '{name}': {why}. '{name}' was not added: {} has its old \
             text again, but not all else it had: {}",
            path.display(),
            lost.join("; ")
        ),
        Failure::Unconfirmed {
            why,
            put_back: Err(e),
        } => format!(
            "could not print the token of '{name}': {why}. {} could not be put back either ({e}): \
             '{name}' is in it with a token nobody has seen. Run `{COMMAND} remove {name}` and add it again",
            path.display()
        ),
    }
}

/// Removes a participant. Messages they sent stay in the database: the
/// configuration is the only thing this command touches.
pub fn remove(path: &Path, name: &str) -> Result<Vec<String>, String> {
    match update(path, |text| remove_from_text(text, path, name), || Ok(())) {
        Ok(warnings) => Ok(warnings),
        Err(Failure::Refused(why)) => Err(why),
        // Not reachable: nothing has to be confirmed after a removal.
        Err(Failure::Unconfirmed { why, .. }) => Err(why.to_string()),
    }
}

/// The participants of a server with this configuration: the ones of the
/// file, in its order, then the ones its owners manage on the web page. The
/// second list has the names of managed participants that are left out because
/// the configuration has their name or token.
///
/// The error is about the file of the managed participants.
pub fn everyone(cfg: &Config) -> Result<(Vec<Entry>, Vec<String>), managed::LoadError> {
    let managed = managed::load(&managed::path_for(&cfg.db_path))?;
    Ok(managed::merge(&cfg.participants, &managed))
}

/// What a line about a participant ends with: the chats of one who may not
/// use every chat, and a mark of a managed one. Empty for all the others.
pub fn remarks(entry: &Entry) -> String {
    let mut out = String::new();
    if !entry.participant.has_all_chats() {
        out.push_str(&format!("  chats: {}", entry.participant.chats.join(", ")));
    }
    if entry.managed {
        out.push_str("  (managed)");
    }
    out
}

/// The `list` output: one participant per line under a header, names padded
/// to one width, the roles too where something follows them.
pub fn format_list(participants: &[Entry]) -> String {
    let width = participants
        .iter()
        .map(|e| e.participant.name.len())
        .chain(["NAME".len()])
        .max()
        .unwrap_or(0);
    let mut out = format!("{:<width$}  ROLE\n", "NAME");
    for e in participants {
        let p = &e.participant;
        let role = if p.owner { "owner" } else { "participant" };
        let line = format!("{:<width$}  {role:<11}{}", p.name, remarks(e));
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------------------
// Editing the text

fn layout_error(path: &Path) -> String {
    format!(
        "cannot edit {} automatically: its participants are not written as plain \
         [[participants]] blocks. The file was left as it is; edit it by hand",
        path.display()
    )
}

/// The new text must parse to exactly `expected`, and `expected` must be a
/// configuration the server accepts.
fn verified(
    new_text: String,
    expected: &Config,
    path: &Path,
    action: &str,
) -> Result<String, String> {
    match Config::parse_unchecked(&new_text, path) {
        Ok(parsed) if parsed == *expected => {}
        _ => return Err(layout_error(path)),
    }
    Config::parse(&new_text, path)
        .map_err(|e| format!("cannot {action}: the configuration would not be valid: {e}"))?;
    Ok(new_text)
}

fn add_to_text(text: &str, path: &Path, new: &Participant) -> Result<String, String> {
    let name = new.name.as_str();
    let old = Config::parse_unchecked(text, path)?;
    if old.participants.iter().any(|p| p.name == name) {
        return Err(format!(
            "participant '{name}' is already in {}: remove it first to give it a new token",
            path.display()
        ));
    }
    if old.participants.is_empty() && !new.owner {
        return Err(format!(
            "{} has no participants yet, and the first one must be the owner: \
             run `{COMMAND} add {name} --owner`",
            path.display()
        ));
    }
    let mut expected = old;
    expected.participants.push(new.clone());
    let new_text = append_block(text, new);
    verified(new_text, &expected, path, &format!("add '{name}'"))
}

/// The text with one more `[[participants]]` block at the end, in the file's
/// own line endings and separated from what was there by one empty line.
fn append_block(text: &str, new: &Participant) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::with_capacity(text.len() + 160);
    out.push_str(text);
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push_str(eol);
        }
        let body = out.strip_suffix('\n').unwrap_or(&out);
        let last_line = body.rsplit('\n').next().unwrap_or("");
        let last_line_is_blank = last_line.trim().is_empty();
        if !last_line_is_blank {
            out.push_str(eol);
        }
    }
    // A valid name has only [a-z0-9-/], the hash is hexadecimal and a pattern
    // has only [a-z0-9-*]: none needs escaping inside a TOML string.
    out.push_str(&format!(
        "[[participants]]{eol}name = \"{}\"{eol}token_sha256 = \"{}\"{eol}",
        new.name, new.token_sha256
    ));
    if new.owner {
        out.push_str(&format!("owner = true{eol}"));
    }
    if new.chats != all_chats() {
        out.push_str(&format!("chats = {}{eol}", toml_list(&new.chats)));
    }
    out
}

fn remove_from_text(text: &str, path: &Path, name: &str) -> Result<String, String> {
    let old = Config::parse_unchecked(text, path)?;
    let Some(index) = old.participants.iter().position(|p| p.name == name) else {
        return Err(format!("participant '{name}' is not in {}", path.display()));
    };
    if old.participants.len() == 1 {
        return Err(format!(
            "cannot remove '{name}': it is the only participant, and the configuration needs at least one"
        ));
    }
    let other_owner = old
        .participants
        .iter()
        .enumerate()
        .any(|(i, p)| i != index && p.owner);
    if old.participants[index].owner && !other_owner {
        return Err(format!(
            "cannot remove '{name}': it is the only owner. Add another owner first \
             (`{COMMAND} add NAME --owner`)"
        ));
    }
    let mut expected = old;
    expected.participants.remove(index);
    let new_text = cut_block(text, index).ok_or_else(|| layout_error(path))?;
    verified(new_text, &expected, path, &format!("remove '{name}'"))
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

/// A line that opens a table: `[name]` or `[[name]]`.
fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

/// `[[participants]]`, with any spacing, quoting of the name or a comment after it.
fn is_participants_header(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix("[[") else {
        return false;
    };
    let Some((key, _)) = rest.split_once("]]") else {
        return false;
    };
    let key = key.trim();
    let key = key
        .strip_prefix('"')
        .and_then(|k| k.strip_suffix('"'))
        .or_else(|| key.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')))
        .unwrap_or(key);
    key == "participants"
}

/// The text without the `index`-th `[[participants]]` table: its header line
/// and everything up to its last key. Comments and empty lines around the
/// table are the operator's and stay, except that the gap the table leaves
/// does not turn into two empty lines in a row or an empty line at the end.
///
/// This works on lines and knows nothing about multi-line values; the caller
/// parses the result and refuses it if it is not what was intended.
fn cut_block(text: &str, index: usize) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let header = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| is_participants_header(l))
        .map(|(i, _)| i)
        .nth(index)?;
    let next_header = lines
        .iter()
        .enumerate()
        .skip(header + 1)
        .find(|(_, l)| is_header(l))
        .map_or(lines.len(), |(i, _)| i);
    let last = (header + 1..next_header)
        .rev()
        .find(|&i| !is_blank(lines[i]) && !is_comment(lines[i]))
        .unwrap_or(header);
    let (mut from, mut to) = (header, last + 1);
    let blank_before = from > 0 && is_blank(lines[from - 1]);
    let blank_after = to < lines.len() && is_blank(lines[to]);
    if blank_after && (blank_before || from == 0) {
        to += 1;
    } else if to == lines.len() && blank_before {
        from -= 1;
    }
    Some(lines[..from].iter().chain(&lines[to..]).copied().collect())
}

// ---------------------------------------------------------------------------
// Replacing the file

/// Why `update` did not leave the edited file in place.
enum Failure {
    /// Nothing was written. The text says why.
    Refused(String),
    /// The file was written, but `confirm` failed, so the old text was
    /// written back. `put_back` says whether that worked, and if it did,
    /// what of the old file besides its text could not be restored.
    Unconfirmed {
        why: std::io::Error,
        put_back: std::io::Result<Vec<String>>,
    },
}

/// Reads the file under a lock, applies `edit` and replaces the file with the
/// result. Then `confirm` runs, still under the lock; if it fails, the old
/// text is written back. Returns warnings about things that could not be kept.
fn update(
    path: &Path,
    edit: impl FnOnce(&str) -> Result<String, String>,
    confirm: impl FnOnce() -> std::io::Result<()>,
) -> Result<Vec<String>, Failure> {
    let unreadable = |e| Failure::Refused(format!("could not read {}: {e}", path.display()));
    // A link is followed, so the file it points to is replaced, not the link.
    let target = fs::canonicalize(path).map_err(unreadable)?;
    // The file as it is before the edit. It stays open, so its mode, its
    // owner and its attributes can be read from it after it lost its name.
    let original = lock(&target, path).map_err(Failure::Refused)?;
    remove_leftovers(&target);
    let text = fs::read_to_string(&target).map_err(unreadable)?;
    let new_text = edit(&text).map_err(Failure::Refused)?;
    let (_new_lock, warnings) = replace(&target, &new_text, &original).map_err(|e| {
        Failure::Refused(format!(
            "could not write {}: {e}. The file was left as it was",
            path.display()
        ))
    })?;
    match confirm() {
        Ok(()) => Ok(warnings),
        // Put back like the original, not like the file the edit wrote: that
        // one may already have another owner.
        Err(why) => Err(Failure::Unconfirmed {
            why,
            put_back: replace(&target, &text, &original).map(|(_, lost)| lost),
        }),
    }
}

/// An exclusive lock for the time of one edit, so that two commands run at
/// once do not lose each other's change.
///
/// The lock is on the configuration file itself. The edit replaces the file,
/// so whoever waited for the lock may hold a file that is no longer the one at
/// this path: then the lock is taken again on the new one. The lock goes away
/// with the returned handle. An editor or a hand-made copy does not take part
/// in this: the lock orders only `wireroost add` and `wireroost remove`.
fn lock(target: &Path, shown: &Path) -> Result<File, String> {
    let failed = |e: std::io::Error| format!("could not lock {}: {e}", shown.display());
    for _ in 0..100 {
        let file = File::open(target).map_err(failed)?;
        file.lock().map_err(failed)?;
        let held = file.metadata().map_err(failed)?;
        let current = fs::metadata(target).map_err(failed)?;
        if (held.dev(), held.ino()) == (current.dev(), current.ino()) {
            return Ok(file);
        }
    }
    Err(format!(
        "could not lock {}: the file keeps being replaced",
        shown.display()
    ))
}

/// The temporary file of this process: `.NAME.PID.tmp` next to `target`.
pub fn temp_path(target: &Path) -> PathBuf {
    let mut name = temp_prefix(target);
    name.push(format!("{}{TEMP_SUFFIX}", std::process::id()));
    target.with_file_name(name)
}

const TEMP_SUFFIX: &str = ".tmp";

fn temp_prefix(target: &Path) -> OsString {
    let mut prefix = OsString::from(".");
    prefix.push(target.file_name().unwrap_or_default());
    prefix.push(".");
    prefix
}

/// Removes the temporary files that earlier commands left next to `target`
/// when they were killed in the middle of a write. Such a file holds token
/// hashes and would otherwise lie there forever.
///
/// Must be called with the lock held: then no other command is writing, and
/// every file named like a temporary file of this configuration is a
/// leftover. Only that exact pattern (`.NAME.DIGITS.tmp`) is touched. A file
/// that cannot be removed is left: it is in nobody's way.
pub fn remove_leftovers(target: &Path) {
    let prefix = temp_prefix(target);
    let Ok(entries) = fs::read_dir(directory_of(target)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        // As bytes: the name of a file need not be UTF-8.
        let pid = name
            .as_bytes()
            .strip_prefix(prefix.as_bytes())
            .and_then(|n| n.strip_suffix(TEMP_SUFFIX.as_bytes()));
        let is_leftover = pid.is_some_and(|p| !p.is_empty() && p.iter().all(u8::is_ascii_digit))
            && entry.file_type().is_ok_and(|t| t.is_file());
        if is_leftover {
            let _ = fs::remove_file(entry.path());
        }
    }
}

pub fn directory_of(target: &Path) -> &Path {
    match target.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    }
}

/// Writes `text` to a temporary file next to `target` and renames it over
/// `target`. The new file gets the mode of `like`, an open file, and, where
/// the system allows it, its owner, its group and its extended attributes
/// (see `keep_attributes`); what could not be kept is a warning. On any
/// failure before the rename the temporary file is removed and `target` is
/// untouched.
///
/// The new file is locked before it gets its name and is returned still
/// locked: until the caller drops it, another command that opens the
/// configuration waits, just as it waited on the old file.
fn replace(target: &Path, text: &str, like: &File) -> std::io::Result<(File, Vec<String>)> {
    let old = like.metadata()?;
    let temp = temp_path(target);
    // A leftover with this very name can only be from a dead process with the
    // same ID: nobody else is writing it, the lock is ours.
    let _ = fs::remove_file(&temp);
    // Mode 600 until the real mode is set: the hashes are never readable by
    // more users than the file they came from.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let written = (|| {
        file.lock()?;
        file.write_all(text.as_bytes())?;
        let mut warnings = keep_owner(&file, &old)?;
        // Before the mode: an access list brings permission bits of its own,
        // and the mode of the old file is the one that has to stand.
        warnings.extend(keep_attributes(&file, like));
        file.set_permissions(fs::Permissions::from_mode(old.mode() & 0o7777))?;
        file.sync_all()?;
        fs::rename(&temp, target)?;
        Ok(warnings)
    })();
    let mut warnings: Vec<String> = match written {
        Ok(w) => w,
        Err(e) => {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
    };
    // The rename is in the directory; without this a power loss could bring
    // the old file back. The edit itself is already done either way.
    if let Err(e) = File::open(directory_of(target)).and_then(|dir| dir.sync_all()) {
        warnings.push(format!(
            "the change is written, but the directory could not be synced to disk: {e}"
        ));
    }
    Ok((file, warnings))
}

/// Gives the new file the owner and group of the old one. An unprivileged
/// user cannot give a file away, so a failure here is a warning, not an error.
fn keep_owner(file: &File, old: &fs::Metadata) -> std::io::Result<Vec<String>> {
    let new = file.metadata()?;
    if (new.uid(), new.gid()) == (old.uid(), old.gid()) {
        return Ok(Vec::new());
    }
    if std::os::unix::fs::fchown(file, Some(old.uid()), Some(old.gid())).is_ok() {
        return Ok(Vec::new());
    }
    // Keeping at least the group keeps a file that the server reads through
    // its group (the layout of deploy/wireroost.service) readable.
    let _ = std::os::unix::fs::fchown(file, None, Some(old.gid()));
    let now = file.metadata()?;
    Ok(vec![format!(
        "could not keep the owner of the file (it was uid {} gid {}, now it is uid {} gid {}): \
         check that the server can still read it",
        old.uid(),
        old.gid(),
        now.uid(),
        now.gid()
    )])
}

/// Gives the new file the extended attributes of the old one. A POSIX access
/// list (ACL) is kept in one: without it, a server that reads the file
/// through the list would lose the file with the first `add`. A label or a
/// note that someone put on the file is kept the same way.
///
/// An attribute the new file already has with the same value, such as a
/// label the system gives every new file, is left alone. An attribute that
/// could not be read or set is a warning that names it, not an error: the
/// edit is right without it, and the operator can set it again.
///
/// Only on Linux. Other systems have other calls for this, and there
/// nothing is carried over.
fn keep_attributes(file: &File, old: &File) -> Vec<String> {
    let names = match xattr::names(old) {
        Ok(names) => names,
        Err(e) => {
            return vec![format!(
                "could not read the extended attributes of the file ({e}): if it had any, an \
                 access list (ACL) included, they are lost; check that the server can still read it"
            )];
        }
    };
    let mut lost = Vec::new();
    let mut why = None;
    for name in names {
        let kept = xattr::get(old, &name).and_then(|value| {
            if xattr::get(file, &name).is_ok_and(|there| there == value) {
                return Ok(());
            }
            xattr::set(file, &name, &value)
        });
        if let Err(e) = kept {
            lost.push(name.to_string_lossy().into_owned());
            why.get_or_insert(e);
        }
    }
    match why {
        None => Vec::new(),
        Some(e) => vec![format!(
            "could not keep these extended attributes of the file: {} ({e}). If one of them is \
             an access list (ACL), check that the server can still read the file",
            lost.join(", ")
        )],
    }
}

/// The extended attributes of an open file, through the calls of Linux.
#[cfg(target_os = "linux")]
mod xattr {
    use std::ffi::{CStr, CString};
    use std::fs::File;
    use std::io::{Error, Result};
    use std::os::fd::AsRawFd;

    /// What a call returns that fills a buffer and tells the size: asked
    /// first without a buffer for the size, then with one of that size, and
    /// again if the value grew in between.
    fn filled(call: impl Fn(*mut libc::c_void, usize) -> isize) -> Result<Vec<u8>> {
        loop {
            let size = call(std::ptr::null_mut(), 0);
            if size < 0 {
                return Err(Error::last_os_error());
            }
            let mut buffer = vec![0u8; size as usize];
            if buffer.is_empty() {
                return Ok(buffer);
            }
            let got = call(buffer.as_mut_ptr().cast(), buffer.len());
            if got >= 0 {
                buffer.truncate(got as usize);
                return Ok(buffer);
            }
            let e = Error::last_os_error();
            if e.raw_os_error() != Some(libc::ERANGE) {
                return Err(e);
            }
        }
    }

    /// The names of the attributes of `file`. None on a file system that
    /// has no extended attributes.
    pub fn names(file: &File) -> Result<Vec<CString>> {
        let fd = file.as_raw_fd();
        // SAFETY: `fd` is open for as long as `file` lives, and the buffer is
        // either null with size 0 or `size` writable bytes.
        let list = filled(|buffer, size| unsafe { libc::flistxattr(fd, buffer.cast(), size) });
        let list = match list {
            Ok(list) => list,
            Err(e) if e.raw_os_error() == Some(libc::ENOTSUP) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        // The names stand one after another, each ended by a zero byte.
        Ok(list
            .split(|b| *b == 0)
            .filter(|name| !name.is_empty())
            .filter_map(|name| CString::new(name).ok())
            .collect())
    }

    pub fn get(file: &File, name: &CStr) -> Result<Vec<u8>> {
        let fd = file.as_raw_fd();
        // SAFETY: as in `names`; `name` ends with a zero byte.
        filled(|buffer, size| unsafe { libc::fgetxattr(fd, name.as_ptr(), buffer, size) })
    }

    pub fn set(file: &File, name: &CStr, value: &[u8]) -> Result<()> {
        // SAFETY: `name` ends with a zero byte, and `value` is readable for
        // its length.
        let set = unsafe {
            libc::fsetxattr(
                file.as_raw_fd(),
                name.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
            )
        };
        if set == 0 {
            Ok(())
        } else {
            Err(Error::last_os_error())
        }
    }
}

/// Not Linux: no attribute is listed, so none is read or set.
#[cfg(not(target_os = "linux"))]
mod xattr {
    use std::ffi::{CStr, CString};
    use std::fs::File;
    use std::io::{Error, ErrorKind, Result};

    pub fn names(_: &File) -> Result<Vec<CString>> {
        Ok(Vec::new())
    }

    pub fn get(_: &File, _: &CStr) -> Result<Vec<u8>> {
        Err(Error::from(ErrorKind::Unsupported))
    }

    pub fn set(_: &File, _: &CStr, _: &[u8]) -> Result<()> {
        Err(Error::from(ErrorKind::Unsupported))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::DEFAULT_CONFIG;
    use crate::util::sha256_hex;

    const PATH: &str = "/etc/wireroost/wireroost.toml";

    fn hash(name: &str) -> String {
        sha256_hex(format!("token-of-{name}").as_bytes())
    }

    fn add_text(text: &str, name: &str, owner: bool) -> Result<String, String> {
        let new = Participant {
            name: name.into(),
            token_sha256: hash(name),
            owner,
            chats: all_chats(),
        };
        add_to_text(text, Path::new(PATH), &new)
    }

    fn remove_text(text: &str, name: &str) -> Result<String, String> {
        remove_from_text(text, Path::new(PATH), name)
    }

    fn names(text: &str) -> Vec<String> {
        let cfg = Config::parse(text, Path::new(PATH)).expect("a valid configuration");
        cfg.participants.into_iter().map(|p| p.name).collect()
    }

    /// A file the way an operator keeps it: settings, comments, uneven spacing.
    fn commented() -> String {
        format!(
            "# WireRoost on the Pi in the hall\n\
             listen = \"0.0.0.0:8080\"   # plain HTTP, local network only\n\
             min_free_mb = 200\n\
             \n\
             # The owner\n\
             [[participants]]\n\
             name = \"alice\"\n\
             token_sha256 = \"{}\"\n\
             owner = true\n\
             \n\
             # Agents on WIN-BOX\n\
             [[participants]]\n\
             name    = \"win/builder\"  # the driver build\n\
             # rotated in December\n\
             token_sha256 = \"{}\"\n\
             \n\
             [[ participants ]] # the lab\n\
             token_sha256 = \"{}\"\n\
             name = 'lab/tester'\n\
             # the end\n",
            hash("alice"),
            hash("win/builder"),
            hash("lab/tester"),
        )
    }

    #[test]
    fn add_appends_a_block_and_keeps_every_byte_before_it() {
        let old = commented();
        let new = add_text(&old, "mac/new", false).unwrap();
        let block = format!(
            "\n[[participants]]\nname = \"mac/new\"\ntoken_sha256 = \"{}\"\n",
            hash("mac/new")
        );
        assert_eq!(new, format!("{old}{block}"));
        assert_eq!(
            names(&new),
            ["alice", "win/builder", "lab/tester", "mac/new"]
        );

        let with_owner = add_text(&new, "mika", true).unwrap();
        assert!(with_owner.ends_with(&format!(
            "\n\n[[participants]]\nname = \"mika\"\ntoken_sha256 = \"{}\"\nowner = true\n",
            hash("mika")
        )));
        let cfg = Config::parse(&with_owner, Path::new(PATH)).unwrap();
        assert!(cfg.participants.last().is_some_and(|p| p.owner));
    }

    #[test]
    fn add_copes_with_the_end_of_the_file() {
        let owner = format!(
            "[[participants]]\nname = \"alice\"\ntoken_sha256 = \"{}\"\nowner = true",
            hash("alice")
        );
        let block = format!(
            "[[participants]]\nname = \"mac/new\"\ntoken_sha256 = \"{}\"\n",
            hash("mac/new")
        );
        // No newline at the end, one, an empty line already there, spaces on it.
        for (tail, joint) in [("", "\n\n"), ("\n", "\n"), ("\n\n", ""), ("\n  \n", "")] {
            let old = format!("{owner}{tail}");
            let new = add_text(&old, "mac/new", false).unwrap();
            assert_eq!(new, format!("{old}{joint}{block}"), "{tail:?}");
        }
        // Windows line endings stay Windows line endings.
        let old = format!("{}\r\n", owner.replace('\n', "\r\n"));
        let new = add_text(&old, "mac/new", false).unwrap();
        assert_eq!(new, format!("{old}\r\n{}", block.replace('\n', "\r\n")));
        assert_eq!(names(&new), ["alice", "mac/new"]);
    }

    #[test]
    fn first_participant_must_be_the_owner() {
        for empty in ["", "\n", "listen = \"127.0.0.1:8080\"\n", "# nothing yet"] {
            let err = add_text(empty, "lab/tester", false).expect_err(empty);
            assert!(err.contains("add lab/tester --owner"), "{err}");
            let new = add_text(empty, "alice", true).unwrap();
            assert!(new.starts_with(empty), "{empty:?}");
            assert_eq!(names(&new), ["alice"]);
        }
        let only_owner = add_text("", "alice", true).unwrap();
        assert!(only_owner.starts_with("[[participants]]\n"), "{only_owner}");
    }

    #[test]
    fn add_rejects_a_duplicate_and_a_file_that_would_stay_invalid() {
        let old = commented();
        for taken in ["alice", "win/builder", "lab/tester"] {
            let err = add_text(&old, taken, false).expect_err(taken);
            assert!(err.contains(&format!("'{taken}' is already in")), "{err}");
        }
        // A placeholder left from the example: adding somebody else does not make
        // the file valid, and the message names the participant to fix.
        let placeholder = old.replace(&hash("lab/tester"), &"0".repeat(64));
        let err = add_text(&placeholder, "mac/new", false).expect_err("placeholder");
        assert!(err.contains("cannot add 'mac/new'"), "{err}");
        assert!(err.contains("participant 'lab/tester'"), "{err}");
        let err = add_text("listen = [", "alice", true).expect_err("not TOML");
        assert!(err.starts_with(&format!("error in {PATH}")), "{err}");
        let err = add_text("no_such_setting = 1\n", "alice", true).expect_err("unknown key");
        assert!(err.contains("no_such_setting"), "{err}");
    }

    #[test]
    fn remove_cuts_the_table_and_leaves_the_comments_around_it() {
        let old = commented();

        let new = remove_text(&old, "win/builder").unwrap();
        assert_eq!(names(&new), ["alice", "lab/tester"]);
        let cut = format!(
            "[[participants]]\n\
             name    = \"win/builder\"  # the driver build\n\
             # rotated in December\n\
             token_sha256 = \"{}\"\n\
             \n",
            hash("win/builder")
        );
        assert_eq!(new, old.replace(&cut, "\n"));
        // The comment above the table was not part of it: it stays, as a line of its own.
        assert!(new.contains("# Agents on WIN-BOX\n\n[[ participants ]] # the lab\n"));

        let new = remove_text(&old, "lab/tester").unwrap();
        assert_eq!(names(&new), ["alice", "win/builder"]);
        assert!(
            new.ends_with(&format!(
                "token_sha256 = \"{}\"\n\n# the end\n",
                hash("win/builder")
            )),
            "{new}"
        );
        assert!(!new.contains("the lab"));

        // The only owner goes only after another owner is there.
        let two_owners = add_text(&old, "mika", true).unwrap();
        let new = remove_text(&two_owners, "alice").unwrap();
        assert_eq!(names(&new), ["win/builder", "lab/tester", "mika"]);
        assert!(new.contains("min_free_mb = 200\n\n# The owner\n\n# Agents on WIN-BOX\n"));
        assert!(
            new.starts_with(
                "# WireRoost on the Pi in the hall\nlisten = \"0.0.0.0:8080\"   # plain"
            )
        );
    }

    #[test]
    fn remove_leaves_no_empty_line_at_the_end() {
        let old = add_text(&add_text("", "alice", true).unwrap(), "mac/new", false).unwrap();
        let new = remove_text(&old, "mac/new").unwrap();
        assert_eq!(new, add_text("", "alice", true).unwrap());
        // Adding and removing in any order gives the file back byte for byte.
        let base = commented();
        let grown = add_text(&add_text(&base, "a", false).unwrap(), "b", false).unwrap();
        let shrunk = remove_text(&remove_text(&grown, "a").unwrap(), "b").unwrap();
        assert_eq!(shrunk, base);
    }

    #[test]
    fn remove_refuses_what_would_break_the_configuration() {
        let old = commented();
        let err = remove_text(&old, "nobody").expect_err("unknown");
        assert_eq!(err, format!("participant 'nobody' is not in {PATH}"));
        let err = remove_text(&old, "alice").expect_err("the only owner");
        assert!(err.contains("it is the only owner"), "{err}");
        let single = add_text("", "alice", true).unwrap();
        let err = remove_text(&single, "alice").expect_err("the only participant");
        assert!(err.contains("it is the only participant"), "{err}");
        // A name is matched exactly, not as a prefix or by case.
        for near in ["win-box", "win/builde", "ALICE", "lab/tester "] {
            assert!(remove_text(&old, near).is_err(), "{near}");
        }
    }

    #[test]
    fn layouts_the_editor_does_not_understand_are_refused() {
        let inline = format!(
            "participants = [\n  {{ name = \"alice\", token_sha256 = \"{}\", owner = true }},\n  \
             {{ name = \"lab/tester\", token_sha256 = \"{}\" }},\n]\n",
            hash("alice"),
            hash("lab/tester")
        );
        assert_eq!(names(&inline), ["alice", "lab/tester"]);
        for err in [
            add_text(&inline, "mac/new", false).expect_err("add to an inline array"),
            remove_text(&inline, "lab/tester").expect_err("remove from an inline array"),
        ] {
            assert!(err.contains("cannot edit"), "{err}");
            assert!(err.contains("left as it is"), "{err}");
        }
        // A multi-line string with a line that looks like a table header: the
        // line editor would cut in the wrong place, the check catches it.
        let tricky = format!(
            "[[participants]]\nname = \"alice\"\ntoken_sha256 = \"{}\"\nowner = true\n\n\
             [[participants]]\nname = \"\"\"\\\n[[participants]]\nlab/tester\"\"\"\ntoken_sha256 = \"{}\"\n\n\
             [[participants]]\nname = \"mac/new\"\ntoken_sha256 = \"{}\"\n",
            hash("alice"),
            hash("lab/tester"),
            hash("mac/new")
        );
        if let Ok(cfg) = Config::parse_unchecked(&tricky, Path::new(PATH)) {
            assert_eq!(cfg.participants.len(), 3);
            for name in ["mac/new", "alice"] {
                match remove_text(&tricky, name) {
                    Ok(new) => {
                        let left = Config::parse_unchecked(&new, Path::new(PATH)).unwrap();
                        assert_eq!(left.participants.len(), 2, "{name}");
                        assert!(left.participants.iter().all(|p| p.name != name));
                    }
                    Err(e) => assert!(e.contains("cannot"), "{e}"),
                }
            }
        }
    }

    #[test]
    fn chats_are_written_only_when_they_restrict() {
        let dir = scratch("chats");
        let path = dir.join(DEFAULT_CONFIG);
        fs::write(&path, commented()).unwrap();
        let with = |name: &str, chats: &[&str]| {
            let chats = chats.iter().map(|c| c.to_string()).collect();
            super::add(&path, name, false, chats, |_| Ok(()), |_, _| Ok(()))
        };
        with("mac/some", &["driver", "driver-*", "driver"]).unwrap();
        with("mac/all", &["*"]).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("chats = ").count(), 1, "{text}");
        assert!(
            text.contains("\nchats = [\"driver\", \"driver-*\"]\n"),
            "{text}"
        );
        assert!(with("mac/none", &[]).unwrap_err().contains("at least one"));
        assert!(with("mac/bad", &["a*b"]).unwrap_err().contains("'a*b'"));
        // One more, managed on the web page, and one the configuration overrides.
        let cfg = Config::load(&path).unwrap();
        let mut managed = cfg.participants[..1].to_vec();
        managed.push(Participant {
            name: "web/one".into(),
            token_sha256: hash("web/one"),
            owner: false,
            chats: vec!["alpha".into()],
        });
        managed::Store::open(managed::path_for(&cfg.db_path))
            .and_then(|mut store| store.save(&[], &managed).map_err(|e| e.to_string()))
            .unwrap();
        let (all, conflicts) = everyone(&cfg).unwrap();
        assert_eq!(conflicts, [cfg.participants[0].name.clone()]);
        let list = format_list(&all);
        for line in [
            "alice        owner\n",
            "mac/some     participant  chats: driver, driver-*\n",
            "mac/all      participant\n",
            "web/one      participant  chats: alpha  (managed)\n",
        ] {
            assert!(list.contains(line), "{list}");
        }
        // Removing the participant takes its chats with it.
        remove(&path, "mac/some").unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("chats"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn list_is_aligned_and_marks_the_owner() {
        let cfg = Config::parse(&commented(), Path::new(PATH)).unwrap();
        assert_eq!(
            format_list(&managed::merge(&cfg.participants, &[]).0),
            "NAME         ROLE\n\
             alice        owner\n\
             win/builder  participant\n\
             lab/tester   participant\n"
        );
        assert_eq!(
            format_list(&managed::merge(&cfg.participants[..1], &[]).0),
            "NAME   ROLE\nalice  owner\n"
        );
    }

    // -----------------------------------------------------------------------
    // The file itself

    fn scratch(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("{COMMAND}-manage-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct Added {
        token: String,
        warnings: Vec<String>,
    }

    /// `add` whose token always reaches the operator.
    fn add(path: &Path, name: &str, owner: bool) -> Result<Added, String> {
        let mut token = String::new();
        let warnings = super::add(
            path,
            name,
            owner,
            all_chats(),
            |_| Ok(()),
            |shown, _| {
                token = shown.to_owned();
                Ok(())
            },
        )?;
        Ok(Added { token, warnings })
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn file_is_replaced_whole_and_keeps_its_mode() {
        let dir = scratch("mode");
        let path = dir.join(DEFAULT_CONFIG);
        fs::write(&path, commented()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let before = fs::metadata(&path).unwrap();

        let added = add(&path, "mac/new", false).unwrap();
        assert!(added.warnings.is_empty(), "{:?}", added.warnings);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(&commented()));
        assert!(text.contains(&sha256_hex(added.token.as_bytes())));
        assert!(
            !text.contains(&added.token),
            "the token itself is never written"
        );
        assert_eq!(added.token.len(), 64);
        let after = fs::metadata(&path).unwrap();
        assert_eq!(after.mode() & 0o7777, 0o640);
        assert_eq!((after.uid(), after.gid()), (before.uid(), before.gid()));
        assert_ne!(
            after.ino(),
            before.ino(),
            "a new file took the place of the old one"
        );
        assert_eq!(entries(&dir), [DEFAULT_CONFIG]);

        assert!(remove(&path, "mac/new").unwrap().is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), commented());
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, 0o640);
        assert_eq!(entries(&dir), [DEFAULT_CONFIG]);
        let listed: Vec<String> = everyone(&Config::load(&path).unwrap())
            .unwrap()
            .0
            .into_iter()
            .map(|e| e.participant.name)
            .collect();
        assert_eq!(listed, ["alice", "win/builder", "lab/tester"]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn token_that_cannot_be_shown_takes_the_participant_back() {
        let dir = scratch("not-shown");
        let path = dir.join(DEFAULT_CONFIG);
        fs::write(&path, commented()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();

        let mut seen = String::new();
        let err = super::add(
            &path,
            "mac/new",
            false,
            all_chats(),
            |_| Ok(()),
            |token, _| {
                // The file already holds the participant when the token is shown.
                let text = fs::read_to_string(&path)?;
                assert!(text.contains(&sha256_hex(token.as_bytes())));
                seen = token.to_owned();
                Err(std::io::Error::other("no space left on device"))
            },
        )
        .expect_err("the command must fail");
        assert!(err.contains("could not print the token"), "{err}");
        assert!(err.contains("no space left on device"), "{err}");
        assert!(err.contains("'mac/new' was not added"), "{err}");
        assert!(!err.contains(&seen), "the token is not in the error");
        assert_eq!(fs::read_to_string(&path).unwrap(), commented());
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, 0o640);
        assert_eq!(entries(&dir), [DEFAULT_CONFIG]);
        // The name is free: the next try adds it.
        add(&path, "mac/new", false).unwrap();
        assert_eq!(Config::load(&path).unwrap().participants.len(), 4);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rolled_back_add_restores_the_owner_of_the_original_file() {
        // Only root can give a file away, which is what the test does to
        // stand for a first write that could not keep the owner.
        // SAFETY: `geteuid` has no preconditions.
        if unsafe { libc::geteuid() } != 0 {
            return;
        }
        let dir = scratch("owner-back");
        let path = dir.join(DEFAULT_CONFIG);
        fs::write(&path, commented()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::chown(&path, Some(4001), Some(4002)).unwrap();

        let err = super::add(
            &path,
            "mac/new",
            false,
            all_chats(),
            |_| Ok(()),
            |_, _| {
                // The file the edit wrote ended up with another owner.
                std::os::unix::fs::chown(&path, Some(4003), Some(4004))?;
                Err(std::io::Error::other("no space left on device"))
            },
        )
        .expect_err("the command must fail");
        assert!(err.contains("was put back as it was"), "{err}");
        assert_eq!(fs::read_to_string(&path).unwrap(), commented());
        let after = fs::metadata(&path).unwrap();
        assert_eq!((after.uid(), after.gid()), (4001, 4002));
        assert_eq!(after.mode() & 0o7777, 0o640);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn what_a_rollback_could_not_restore_is_said() {
        let dir = scratch("said");
        let path = dir.join(DEFAULT_CONFIG);
        fs::write(&path, commented()).unwrap();
        let original = File::open(&path).unwrap();
        let (_lock, lost) = replace(&path, "changed", &original).unwrap();
        assert!(lost.is_empty(), "{lost:?}");
        // `add` passes on what `replace` says, in its own words.
        let said = |put_back| {
            let failure = Failure::Unconfirmed {
                why: std::io::Error::other("no space left on device"),
                put_back,
            };
            unconfirmed("mac/new", &path, failure)
        };
        let whole = said(Ok(Vec::new()));
        assert!(whole.ends_with("was put back as it was"), "{whole}");
        let partly = said(Ok(vec![
            "could not keep the owner of the file (it was uid 0 gid 0, now it is uid 1000 gid 0)"
                .to_owned(),
        ]));
        assert!(partly.contains("'mac/new' was not added"), "{partly}");
        assert!(partly.contains("has its old text again"), "{partly}");
        assert!(partly.contains("it was uid 0 gid 0"), "{partly}");
        assert!(!partly.contains("as it was:"), "{partly}");
        let not_at_all = said(Err(std::io::Error::other("read-only file system")));
        assert!(
            not_at_all.contains("could not be put back either"),
            "{not_at_all}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    /// A POSIX access list as the kernel keeps it in an attribute: the owner
    /// reads and writes, the user 4001 and the group read, the others nothing.
    #[cfg(target_os = "linux")]
    fn access_list() -> Vec<u8> {
        let mut list = 2u32.to_le_bytes().to_vec();
        for (tag, permissions, id) in [
            (0x01u16, 6u16, u32::MAX),
            (0x02, 4, 4001),
            (0x04, 4, u32::MAX),
            (0x10, 4, u32::MAX),
            (0x20, 0, u32::MAX),
        ] {
            list.extend(tag.to_le_bytes());
            list.extend(permissions.to_le_bytes());
            list.extend(id.to_le_bytes());
        }
        list
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn extended_attributes_and_the_access_list_are_kept() {
        let dir = scratch("attributes");
        let path = dir.join(DEFAULT_CONFIG);
        fs::write(&path, commented()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let note = c"user.wireroost-test";
        let acl = c"system.posix_acl_access";
        let set = |name, value: &[u8]| xattr::set(&File::open(&path).unwrap(), name, value);
        // A file system that keeps neither has nothing to lose.
        let has_note = set(note, b"kept by hand").is_ok();
        let has_acl = set(acl, &access_list()).is_ok();
        let attributes = |path: &Path| {
            let file = File::open(path).unwrap();
            let mut found: Vec<(String, Vec<u8>)> = xattr::names(&file)
                .unwrap()
                .iter()
                .map(|name| {
                    (
                        name.to_string_lossy().into_owned(),
                        xattr::get(&file, name).unwrap(),
                    )
                })
                .collect();
            found.sort();
            found
        };
        let before = attributes(&path);
        let has = |name: &std::ffi::CStr| {
            before
                .iter()
                .any(|(found, _)| found.as_bytes() == name.to_bytes())
        };
        assert_eq!((has(note), has(acl)), (has_note, has_acl), "{before:?}");
        let inode = fs::metadata(&path).unwrap().ino();

        let added = add(&path, "mac/new", false).unwrap();
        assert!(added.warnings.is_empty(), "{:?}", added.warnings);
        assert_ne!(fs::metadata(&path).unwrap().ino(), inode);
        assert_eq!(attributes(&path), before);
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, 0o640);

        assert!(remove(&path, "mac/new").unwrap().is_empty());
        assert_eq!(attributes(&path), before);

        // A rollback gives the file of before back with them too.
        super::add(
            &path,
            "mac/new",
            false,
            all_chats(),
            |_| Ok(()),
            |_, _| Err(std::io::Error::other("no space left on device")),
        )
        .expect_err("the command must fail");
        assert_eq!(fs::read_to_string(&path).unwrap(), commented());
        assert_eq!(attributes(&path), before);
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, 0o640);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn attribute_that_cannot_be_kept_is_named_in_a_warning() {
        let dir = scratch("attribute-lost");
        let (old, new) = (dir.join("old"), dir.join("new"));
        fs::write(&old, "old").unwrap();
        fs::write(&new, "new").unwrap();
        let note = c"user.wireroost-test";
        if xattr::set(&File::open(&old).unwrap(), note, b"kept by hand").is_err() {
            // No extended attributes here: nothing to lose.
            let _ = fs::remove_dir_all(dir);
            return;
        }
        let old = File::open(&old).unwrap();
        // Kept, and no word about it.
        let file = File::open(&new).unwrap();
        assert_eq!(keep_attributes(&file, &old), Vec::<String>::new());
        assert_eq!(xattr::get(&file, note).unwrap(), b"kept by hand");
        // A new file that takes no attributes: here, a directory entry that
        // is not a file of this file system.
        let nowhere = File::open("/proc/self/status").unwrap();
        let warnings = keep_attributes(&nowhere, &old);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("user.wireroost-test"), "{warnings:?}");
        assert!(warnings[0].contains("access list"), "{warnings:?}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn configuration_the_caller_does_not_accept_is_not_written() {
        let dir = scratch("not-accepted");
        let path = dir.join(DEFAULT_CONFIG);
        fs::write(&path, commented()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();

        let err = super::add(
            &path,
            "mac/new",
            false,
            all_chats(),
            |cfg| {
                // What is judged is the file as it would be: the new one is in it.
                assert!(cfg.participants.iter().any(|p| p.name == "mac/new"));
                assert_eq!(fs::read_to_string(&path).unwrap(), commented());
                Err("the address is not usable".to_owned())
            },
            |_, _| panic!("no token may be shown for a participant that was not added"),
        )
        .expect_err("the command must fail");
        assert_eq!(err, "the address is not usable");
        assert_eq!(fs::read_to_string(&path).unwrap(), commented());
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, 0o640);
        assert_eq!(entries(&dir), [DEFAULT_CONFIG]);
        let _ = fs::remove_dir_all(dir);
    }

    /// The temporary file holds token hashes: a leftover of a killed command
    /// in a checkout must not get into git, whatever the configuration is
    /// called.
    #[test]
    fn temporary_file_is_kept_out_of_git() {
        let ignored =
            fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(".gitignore")).unwrap();
        let temp = temp_path(Path::new(DEFAULT_CONFIG));
        let name = temp.file_name().unwrap().to_str().unwrap();
        let (prefix, suffix) = (format!(".{DEFAULT_CONFIG}."), TEMP_SUFFIX);
        assert!(
            name.starts_with(&prefix) && name.ends_with(suffix),
            "{name}"
        );
        for pattern in [format!("{prefix}*{suffix}"), format!(".*.toml.*{suffix}")] {
            assert!(ignored.lines().any(|l| l == pattern), "{pattern}");
        }
    }

    #[test]
    fn leftover_temporary_files_are_removed_by_the_next_edit() {
        let dir = scratch("leftovers");
        let path = dir.join(DEFAULT_CONFIG);
        fs::write(&path, commented()).unwrap();
        // The names of the temporary files come from the name of the file.
        let temporary = |end: &str| format!(".{DEFAULT_CONFIG}.{end}");
        // What a command killed in the middle of a write leaves behind.
        for leftover in [temporary("4000000.tmp"), temporary("7.tmp")] {
            fs::write(dir.join(leftover), commented()).unwrap();
        }
        // Not ours: other names, another configuration, a directory.
        let kept = [
            temporary(".tmp"),
            temporary("12a.tmp"),
            temporary("swp"),
            ".other.toml.7.tmp".to_owned(),
            format!("{DEFAULT_CONFIG}.7.tmp"),
        ];
        for other in &kept {
            fs::write(dir.join(other), "keep").unwrap();
        }
        fs::create_dir(dir.join(temporary("8.tmp"))).unwrap();

        add(&path, "mac/new", false).unwrap();
        let mut expected: Vec<String> = kept.to_vec();
        expected.extend([temporary("8.tmp"), DEFAULT_CONFIG.to_owned()]);
        expected.sort();
        assert_eq!(entries(&dir), expected);

        // A refused edit cleans up as well and still changes nothing else.
        fs::write(dir.join(temporary("9.tmp")), "x").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(add(&path, "mac/new", false).is_err());
        assert_eq!(entries(&dir), expected);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn refused_edit_and_failed_write_leave_the_file_alone() {
        let dir = scratch("untouched");
        let path = dir.join(DEFAULT_CONFIG);
        fs::write(&path, commented()).unwrap();
        let before = fs::metadata(&path).unwrap();
        let unchanged = |what: &str| {
            assert_eq!(fs::read_to_string(&path).unwrap(), commented(), "{what}");
            assert_eq!(fs::metadata(&path).unwrap().ino(), before.ino(), "{what}");
        };

        assert!(add(&path, "alice", false).is_err());
        assert!(add(&path, "Bad_Name", false).is_err());
        assert!(remove(&path, "nobody").is_err());
        assert!(remove(&path, "alice").is_err());
        unchanged("refused edits");
        assert_eq!(entries(&dir), [DEFAULT_CONFIG]);

        // The temporary file cannot be created: its name is taken by a directory.
        let blocker = temp_path(&path);
        fs::create_dir(&blocker).unwrap();
        let err = add(&path, "mac/new", false)
            .err()
            .expect("the write must fail");
        assert!(err.contains("could not write"), "{err}");
        assert!(err.contains("left as it was"), "{err}");
        let err = remove(&path, "lab/tester").expect_err("the write must fail");
        assert!(err.contains("could not write"), "{err}");
        unchanged("failed writes");
        fs::remove_dir(&blocker).unwrap();

        let missing = dir.join("no-such.toml");
        let err = add(&missing, "alice", true).err().expect("no file");
        assert!(err.contains("could not read"), "{err}");
        assert_eq!(entries(&dir), [DEFAULT_CONFIG]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn link_to_the_configuration_stays_a_link() {
        let dir = scratch("link");
        let real_dir = dir.join("real");
        fs::create_dir(&real_dir).unwrap();
        let real = real_dir.join(DEFAULT_CONFIG);
        fs::write(&real, commented()).unwrap();
        let link = dir.join(DEFAULT_CONFIG);
        std::os::unix::fs::symlink(&real, &link).unwrap();

        add(&link, "mac/new", false).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(names(&fs::read_to_string(&real).unwrap()).len(), 4);
        assert_eq!(entries(&real_dir), [DEFAULT_CONFIG]);
        assert_eq!(entries(&dir), ["real", DEFAULT_CONFIG]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn edits_made_at_once_are_all_kept() {
        let dir = scratch("parallel");
        let path = dir.join(DEFAULT_CONFIG);
        fs::write(&path, commented()).unwrap();
        let workers: Vec<_> = (0..12)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || add(&path, &format!("load/agent-{i}"), false))
            })
            .collect();
        for w in workers {
            w.join().unwrap().unwrap();
        }
        let all = names(&fs::read_to_string(&path).unwrap());
        assert_eq!(all.len(), 3 + 12, "{all:?}");
        let workers: Vec<_> = (0..12)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || remove(&path, &format!("load/agent-{i}")))
            })
            .collect();
        for w in workers {
            w.join().unwrap().unwrap();
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), commented());
        assert_eq!(entries(&dir), [DEFAULT_CONFIG]);
        let _ = fs::remove_dir_all(dir);
    }
}
