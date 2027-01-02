// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! The files on this machine: the one to attach, and the one a download is
//! saved as. Everything here blocks and belongs on a blocking thread.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use percent_encoding::percent_decode_str;
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// The most that any server takes (`attachment_max_mb` is 32 at most).
pub const LARGEST_FILE: u64 = 32 * 1024 * 1024;

/// Held while a file is being saved. Whoever ends the process takes it
/// first, so that no temporary file is left behind (see `quiet`).
static SAVING: Mutex<()> = Mutex::new(());

/// Waits for the end of a save that is under way and lets no other begin.
pub fn quiet() -> MutexGuard<'static, ()> {
    SAVING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The SHA-256 of `bytes` in lowercase hexadecimal.
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Reads the file to attach.
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    let shown = path.display();
    let cannot = |e: std::io::Error| format!("cannot read the file {shown}: {e}");
    let about = fs::metadata(path).map_err(cannot)?;
    if about.is_dir() {
        return Err(format!(
            "{shown} is a directory: pack it into one file first"
        ));
    }
    // A pipe or a device could keep the call waiting for good.
    if !about.is_file() {
        return Err(format!("{shown} is not a regular file"));
    }
    if about.len() > LARGEST_FILE {
        return Err(format!(
            "{shown} has {} bytes, more than any WireRoost server takes ({LARGEST_FILE}): put it elsewhere and send a link",
            about.len()
        ));
    }
    let bytes = fs::read(path).map_err(cannot)?;
    if bytes.is_empty() {
        return Err(format!("the file is empty: {shown}"));
    }
    Ok(bytes)
}

/// The name of a file in the `Content-Disposition` of a download.
///
/// Whoever sent the file chose it, and the server made it a safe one. It is
/// looked at once more here, where it becomes the name of a file: no
/// directory, nothing hidden, no option of a command, no control character,
/// no stream of a file on Windows.
pub fn offered_name(disposition: &str) -> Option<String> {
    let (_, encoded) = disposition.rsplit_once("filename*=UTF-8''")?;
    let name = percent_decode_str(encoded).decode_utf8().ok()?;
    let safe = !name.is_empty()
        && name.len() <= 255
        && !name.starts_with(['.', '-'])
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control);
    safe.then(|| name.into_owned())
}

/// Where a download goes: `path`, or `name` in it when it is a directory.
/// An error when something is there already.
pub fn target(path: &Path, name: &str) -> Result<PathBuf, String> {
    let target = if path.is_dir() {
        path.join(name)
    } else {
        path.to_owned()
    };
    free(&target)?;
    Ok(target)
}

/// An error when there is something at `path`, a link that leads nowhere too.
fn free(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(format!(
            "{} already exists, and download overwrites nothing: name another path",
            path.display()
        )),
        Err(_) => Ok(()),
    }
}

/// A file that is removed again when it is dropped.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Saves `bytes` as `target` and never over anything that is there.
///
/// The bytes go into a file of another name next to it, which then gets the
/// name `target` as a hard link: in one step, and only when nothing has that
/// name. So a file under it is always a whole one. There is no other way in
/// the standard library that could not replace a file another program puts
/// there; a file system without hard links is therefore an error.
pub fn save(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let _saving = quiet();
    let shown = target.display();
    let directory = match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let part = directory.join(format!(".wireroost-{}.part", Uuid::new_v4().simple()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)
        .map_err(|e| format!("cannot create a file in {}: {e}", directory.display()))?;
    let part = Part(part);
    write(&mut file, bytes)
        .map_err(|e| format!("the file could not be written and is not saved: {shown}: {e}"))?;
    drop(file);
    fs::hard_link(&part.0, target).map_err(|e| {
        if e.kind() == ErrorKind::AlreadyExists {
            return free(target).err().unwrap_or_else(|| e.to_string());
        }
        format!(
            "the file is not saved: it cannot get its name without the risk of replacing another one, for which the file system has to take hard links ({e}). Name a path on another one: {shown}"
        )
    })
}

fn write(file: &mut File, bytes: &[u8]) -> std::io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Dir {
            let dir = std::env::temp_dir().join(format!("wireroost-mcp-{}", Uuid::new_v4()));
            fs::create_dir(&dir).unwrap();
            Dir(dir)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_saved_file_is_whole_and_alone() {
        let dir = Dir::new();
        let path = target(&dir.0, "a.log").unwrap();
        save(&path, b"one").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"one");
        assert_eq!(dir.names(), ["a.log"]);
        // Found before the download, and also when it appeared since.
        for e in [
            target(&dir.0, "a.log").map(drop).unwrap_err(),
            target(&path, "b.log").map(drop).unwrap_err(),
            save(&path, b"two").unwrap_err(),
        ] {
            assert!(e.contains("a.log already exists"), "{e}");
        }
        assert_eq!(fs::read(&path).unwrap(), b"one");
        assert_eq!(dir.names(), ["a.log"], "no temporary file is left");
        let e = save(&dir.0.join("none").join("a"), b"x").unwrap_err();
        assert!(e.contains("cannot create a file in"), "{e}");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_leads_nowhere_is_something() {
        let dir = Dir::new();
        let link = dir.0.join("link");
        std::os::unix::fs::symlink(dir.0.join("away"), &link).unwrap();
        assert!(target(&link, "x").unwrap_err().contains("already exists"));
        assert!(save(&link, b"x").unwrap_err().contains("already exists"));
        assert_eq!(dir.names(), ["link"]);
    }

    #[test]
    fn what_can_be_attached() {
        let dir = Dir::new();
        let path = dir.0.join("f");
        assert!(read(&path).unwrap_err().contains("cannot read the file"));
        assert!(read(&dir.0).unwrap_err().contains("is a directory"));
        fs::write(&path, b"").unwrap();
        assert!(read(&path).unwrap_err().contains("the file is empty"));
        fs::write(&path, b"\0\xff").unwrap();
        assert_eq!(read(&path).unwrap(), b"\0\xff");
        let large = File::create(&path).unwrap();
        large.set_len(LARGEST_FILE + 1).unwrap();
        assert!(read(&path).unwrap_err().contains("more than any"));
    }

    #[test]
    fn names_from_the_server() {
        let name = |encoded: &str| {
            offered_name(&format!(
                "attachment; filename=\"x\"; filename*=UTF-8''{encoded}"
            ))
        };
        assert_eq!(name("build.log").unwrap(), "build.log");
        assert_eq!(name("%D0%BE%201%25.txt").unwrap(), "о 1%.txt");
        for bad in [
            "",
            "..%2Fa",
            "..",
            ".bashrc",
            "-rf",
            "a%2Fb",
            "a%5Cb",
            "a%0Ab",
            "a%00",
            "a%3Ab",
            "%FF",
            &"a".repeat(256),
        ] {
            assert_eq!(name(bad), None, "{bad}");
        }
        assert_eq!(offered_name("attachment; filename=\"a\""), None);
    }

    #[test]
    fn sha256_as_the_server_writes_it() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
