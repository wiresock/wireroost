//! Small helpers: time, hashes, tokens, name checks.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

/// Current time in Unix seconds.
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Unix seconds → `2026-12-16T18:20:05Z`.
pub fn format_ts(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // The civil_from_days algorithm (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

pub fn now_ts() -> String {
    format_ts(now_unix())
}

pub fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 15) as usize] as char);
    }
    s
}

/// SHA-256 in hexadecimal. This is how tokens are stored in the configuration.
pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// A random token: 32 bytes from /dev/urandom in hexadecimal.
pub fn random_token() -> std::io::Result<String> {
    random_hex(32)
}

/// `bytes` random bytes from `/dev/urandom`, as lowercase hexadecimal.
pub fn random_hex(bytes: usize) -> std::io::Result<String> {
    let mut buf = vec![0u8; bytes];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
    Ok(hex(&buf))
}

/// Bytes as base64 with padding (RFC 4648), as a `Content-Security-Policy`
/// writes the hash of a script.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> shift) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn valid_part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Chat name: 1-64 characters from `[a-z0-9-]`.
pub fn valid_chat(s: &str) -> bool {
    valid_part(s)
}

/// A chat pattern: `*` for every chat, the name of one chat, or the beginning
/// of a name followed by `*`.
pub fn valid_chat_pattern(s: &str) -> bool {
    s == "*" || valid_chat(s.strip_suffix('*').unwrap_or(s))
}

/// Whether a valid pattern stands for the chat.
pub fn chat_pattern_matches(pattern: &str, chat: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => chat.starts_with(prefix),
        None => chat == pattern,
    }
}

/// The chats a query may look into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatScope {
    All,
    /// The chats that one of the patterns stands for.
    Only(Vec<String>),
}

impl ChatScope {
    pub fn allows(&self, chat: &str) -> bool {
        match self {
            ChatScope::All => true,
            ChatScope::Only(patterns) => patterns.iter().any(|p| chat_pattern_matches(p, chat)),
        }
    }
}

/// Participant identifier: one or two `[a-z0-9-]` parts separated by `/`.
pub fn valid_participant(s: &str) -> bool {
    let mut parts = s.split('/');
    let first = parts.next().unwrap_or("");
    let second = parts.next();
    if parts.next().is_some() {
        return false;
    }
    valid_part(first) && second.map(valid_part).unwrap_or(true)
}

/// Truncates a string to `max` bytes without splitting a UTF-8 character.
pub fn truncate_utf8(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Free space in bytes on the file system that holds `path`.
pub fn free_bytes(path: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c.as_ptr(), &mut st) };
    if rc != 0 {
        return None;
    }
    // Both fields are u64 on 64-bit Linux but 32 bits wide on some 32-bit
    // targets, so the casts are needed there.
    #[allow(clippy::unnecessary_cast)]
    Some(st.f_bavail as u64 * st.f_frsize as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ts_format() {
        assert_eq!(format_ts(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_ts(1_797_445_205), "2026-12-16T18:20:05Z");
        assert_eq!(format_ts(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn names() {
        assert!(valid_chat("release-1-2"));
        assert!(valid_chat("mac"));
        assert!(!valid_chat(""));
        assert!(!valid_chat("Driver"));
        assert!(!valid_chat("a/b"));
        assert!(!valid_chat(&"a".repeat(65)));
        assert!(valid_participant("win/builder"));
        assert!(valid_participant("alice"));
        assert!(!valid_participant("a/b/c"));
        assert!(!valid_participant("a/"));
        assert!(!valid_participant("/a"));
    }

    #[test]
    fn chat_patterns() {
        let longest = "a".repeat(64);
        for good in ["*", "boringtun", "boringtun-*", "a*", "-*", &longest] {
            assert!(valid_chat_pattern(good), "{good}");
        }
        assert!(valid_chat_pattern(&format!("{longest}*")));
        let too_long = format!("{longest}a*");
        for bad in [
            "",
            "**",
            "*foo",
            "a*b",
            "a**",
            "*a*",
            "Boringtun",
            "a b",
            " *",
            "a/b",
            "a/*",
            "a?",
            "[a]",
            "é*",
            &too_long,
        ] {
            assert!(!valid_chat_pattern(bad), "{bad}");
        }
        for (pattern, chat, matches) in [
            ("*", "anything", true),
            ("boringtun", "boringtun", true),
            ("boringtun", "boringtun-docs", false),
            ("boringtun", "boring", false),
            ("boringtun-*", "boringtun-docs", true),
            // The beginning alone is a name the pattern covers, one without
            // its last character is not.
            ("boringtun-*", "boringtun-", true),
            ("boringtun-*", "boringtun", false),
            ("boringtun*", "boringtun", true),
            ("boringtun-*", "my-boringtun-docs", false),
        ] {
            assert_eq!(
                chat_pattern_matches(pattern, chat),
                matches,
                "{pattern} {chat}"
            );
            let scope = ChatScope::Only(vec!["other".into(), pattern.into()]);
            assert_eq!(scope.allows(chat), matches, "{pattern} {chat}");
        }
        assert!(ChatScope::All.allows("anything"));
    }

    #[test]
    fn utf8_cut() {
        assert_eq!(truncate_utf8("привет", 5), "пр");
        assert_eq!(truncate_utf8("abc", 10), "abc");
    }
}
