//! Rules for the small files that messages carry: the limits of the
//! configuration, the names files are kept under, and the header that names
//! a file in a download.
//!
//! A file name comes from whoever sends the file and ends up in a response
//! header, on the web page, in the plain-text answers and on the disk of
//! whoever saves the file. So it is made harmless once, when the file comes
//! in (`safe_name`), and only that name is kept.

/// The limits of the configuration, in bytes and days.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The largest file; 0 when files are not taken at all.
    pub max_file: u64,
    /// All the files the server keeps, together.
    pub total: u64,
    /// Those of them that one participant sent: half of `total`, so that one
    /// agent in a loop leaves room to the others, and never less than one
    /// file of the largest size.
    pub total_of_one: u64,
    /// How many days a file is kept; 0 for as long as its message.
    pub max_age_days: u64,
}

pub const MIB: u64 = 1024 * 1024;

/// The longest name a file is kept under, in bytes. File systems take 255;
/// the rest is room for what a program adds to a name while it saves a file.
pub const MAX_NAME: usize = 160;

/// The longest name a request may give, in bytes: a path, say, of which only
/// the last part is kept.
pub const MAX_RAW_NAME: usize = 4096;

/// The longest extension that a name keeps when it is cut.
const MAX_EXTENSION: usize = 16;

/// What a name becomes when nothing of it is left.
const NAMELESS: &str = "file";

/// Device names of Windows: a file cannot be called that there, with any
/// extension.
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

/// A character that has no place in the name of a file: a control character;
/// one that Windows does not take in a name; a quote or a backtick, which
/// would end the name where it is quoted; and the invisible ones, which
/// turn the direction of a text around or hide a part of it (a name that
/// ends in `gpj.exe` can be shown as one that ends in `exe.jpg`).
fn unwanted(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '"' | '`' | '<' | '>' | ':' | '|' | '?' | '*' | '/' | '\\'
        )
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}')
}

/// The name a file is kept under, made of the one its sender gave: the last
/// part of a path, with a `_` in place of every unwanted character, without
/// spaces and dots at its end, not hidden and not an option (a `_` in place
/// of a `.` or a `-` at its start), not a device of Windows, and at most
/// `MAX_NAME` bytes, with the extension kept. Never empty. A name that is
/// harmless already stays as it is.
pub fn safe_name(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let name: String = last
        .chars()
        .map(|c| if unwanted(c) { '_' } else { c })
        .collect();
    let name = name
        .trim_start()
        .trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    let mut name = match name.strip_prefix(['.', '-']) {
        Some(rest) => format!("_{rest}"),
        None => name.to_owned(),
    };
    if name.is_empty() {
        return NAMELESS.to_owned();
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_lowercase();
    let numbered = |device: &str| {
        stem.strip_prefix(device).is_some_and(|n| {
            matches!(
                n.chars().collect::<Vec<_>>()[..],
                ['1'..='9' | '¹' | '²' | '³']
            )
        })
    };
    if RESERVED.contains(&stem.as_str()) || numbered("com") || numbered("lpt") {
        name.insert(0, '_');
    }
    if name.len() <= MAX_NAME {
        return name;
    }
    let extension = name
        .rfind('.')
        .map(|at| &name[at..])
        .filter(|e| e.len() <= MAX_EXTENSION)
        .unwrap_or("");
    let stem = &name[..name.len() - extension.len()];
    let stem = crate::util::truncate_utf8(stem, MAX_NAME - extension.len());
    format!("{}{extension}", stem.trim_end_matches([' ', '.']))
}

/// The value of `Content-Disposition` for a download: `attachment`, the name
/// in ASCII for old clients, with a `_` in place of everything else, and the
/// name itself, percent-encoded (RFC 6266). `name` is one `safe_name` made;
/// whatever it holds, the value is one line of ASCII with nothing in it that
/// ends the quoted name.
pub fn content_disposition(name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| match c {
            // A percent sign: some clients decode one here as well.
            '"' | '\\' | '%' => '_',
            ' '..='~' => c,
            _ => '_',
        })
        .collect();
    format!(
        "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
        percent_encoded(name)
    )
}

/// Every byte but the unreserved ones of RFC 3986 percent-encoded.
fn percent_encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &b in text.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harmless_names_stay_as_they_are() {
        for name in [
            "build.zip",
            "crash report (2) [final].tar.gz",
            "журнал сборки.log",
            "a",
            "it's 100% ready & done.txt",
            "console.log",
            "com10.txt",
            "com.txt",
            "日本語.zip",
        ] {
            assert_eq!(safe_name(name), name);
        }
        let longest = format!("{}.zip", "a".repeat(MAX_NAME - 4));
        assert_eq!(safe_name(&longest), longest);
    }

    #[test]
    fn names_are_made_harmless() {
        for (raw, kept) in [
            // Only the last part of a path.
            ("../../etc/passwd", "passwd"),
            ("C:\\Users\\a\\logs.zip", "logs.zip"),
            ("/tmp/", "file"),
            ("..", "file"),
            ("...", "file"),
            ("", "file"),
            // A tab is a control character, so something is left of this one.
            (" \t ", "_"),
            // Header, HTML and line tricks.
            ("a\r\nSet-Cookie: x=1.zip", "a__Set-Cookie_ x=1.zip"),
            ("a\"; filename=\"b.exe", "a_; filename=_b.exe"),
            (
                "<img src=x onerror=alert(1)>.png",
                "_img src=x onerror=alert(1)_.png",
            ),
            ("a\u{0}b\u{7f}c\u{9b}d", "a_b_c_d"),
            ("a\u{2028}b", "a_b"),
            // The direction of the text turned around.
            ("report\u{202e}gpj.exe", "report_gpj.exe"),
            ("a\u{200b}.zip", "a_.zip"),
            // Hidden, or an option of a command.
            (".bashrc", "_bashrc"),
            ("-rf", "_rf"),
            ("--output.txt", "_-output.txt"),
            // Windows drops these at the end of a name.
            ("a.zip. . ", "a.zip"),
            ("  a.zip", "a.zip"),
            ("NUL", "_NUL"),
            ("con.tar.gz", "_con.tar.gz"),
            ("Lpt1.txt", "_Lpt1.txt"),
            ("a:b|c?d*e", "a_b_c_d_e"),
        ] {
            let name = safe_name(raw);
            assert_eq!(name, kept, "{raw:?}");
            assert_eq!(safe_name(&name), name, "the second time changes nothing");
        }
    }

    #[test]
    fn long_names_are_cut_and_keep_the_extension() {
        let name = safe_name(&format!("{}.tar.gz", "x".repeat(400)));
        assert_eq!(name.len(), MAX_NAME);
        assert!(name.ends_with("x.gz"), "{name}");
        // Between characters, not inside one.
        let name = safe_name(&format!("{}.zip", "ж".repeat(400)));
        assert!(
            name.len() <= MAX_NAME && name.len() > MAX_NAME - 4,
            "{name}"
        );
        assert!(name.ends_with("ж.zip"), "{name}");
        // What follows the last dot is no extension here.
        let name = safe_name(&format!("a.{}", "y".repeat(400)));
        assert_eq!(name.len(), MAX_NAME);
    }

    #[test]
    fn the_header_is_one_line_of_ascii_with_the_name_quoted() {
        assert_eq!(
            content_disposition("build.zip"),
            "attachment; filename=\"build.zip\"; filename*=UTF-8''build.zip"
        );
        assert_eq!(
            content_disposition("отчёт 1%.txt"),
            "attachment; filename=\"_____ 1_.txt\"; \
             filename*=UTF-8''%D0%BE%D1%82%D1%87%D1%91%D1%82%201%25.txt"
        );
        // Also for a name that did not go through `safe_name`.
        let value = content_disposition("a\"\r\nX: y\\\u{7f}");
        assert!(value.bytes().all(|b| (b' '..=b'~').contains(&b)), "{value}");
        assert_eq!(value.matches('"').count(), 2, "{value}");
    }
}
