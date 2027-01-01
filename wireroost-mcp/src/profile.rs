// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! The profile of a participant: the file with the server address and the
//! token that the setup command of `wireroost add` writes for the wrappers.
//! It is a curl configuration file, and the wrappers hand it to curl as it
//! is. The bridge has no curl, so it reads the lines such a file needs and
//! refuses a file with any other: an option left out in silence could be the
//! one that matters.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

use hyper::header::{self, HeaderName, HeaderValue};
use hyper::http::Uri;

use crate::out;

/// The line of a profile that holds the server address. For curl it is a comment.
const URL_MARK: &str = "# wireroost-url: ";

/// The address of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub https: bool,
    /// Without the brackets of an IPv6 address.
    pub host: String,
    pub port: u16,
    /// Host and port as the address has them: the `Host` header.
    pub authority: String,
    /// What the address has after the host, without a slash at its end.
    pub prefix: String,
}

impl fmt::Display for Base {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = if self.https { "https" } else { "http" };
        write!(f, "{scheme}://{}{}", self.authority, self.prefix)
    }
}

impl Base {
    fn parse(url: &str) -> Option<Base> {
        if !url.bytes().all(|b| b.is_ascii_graphic()) || url.contains(['?', '#', '@']) {
            return None;
        }
        let uri: Uri = url.trim_end_matches('/').parse().ok()?;
        let https = match uri.scheme_str()? {
            "http" => false,
            "https" => true,
            _ => return None,
        };
        let authority = uri.authority()?;
        let host = authority.host();
        let host = host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(host);
        // A port that is not a number leaves no port behind, only its colon.
        let port = match authority.port_u16() {
            Some(port) => port,
            None if authority.as_str().ends_with(authority.host()) => {
                if https {
                    443
                } else {
                    80
                }
            }
            None => return None,
        };
        if host.is_empty() {
            return None;
        }
        Some(Base {
            https,
            host: host.to_owned(),
            port,
            authority: authority.as_str().to_owned(),
            prefix: uri.path().trim_end_matches('/').to_owned(),
        })
    }
}

/// What the bridge calls the server with.
#[derive(Clone, Debug)]
pub struct Profile {
    /// The name the profile was asked for by, when it was.
    pub participant: Option<String>,
    pub base: Base,
    /// `Authorization` with the token, and the other headers of the profile.
    /// Nothing else has the token but `out.rs`, which hides it.
    pub headers: Vec<(HeaderName, HeaderValue)>,
    /// The file of the root certificates, instead of those of the system.
    pub cacert: Option<PathBuf>,
}

/// An environment variable; one that is empty counts as not set.
pub type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// The environment of this process.
pub fn process_env(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

fn var(env: Env, name: &str) -> Option<OsString> {
    env(name).filter(|value| !value.is_empty())
}

fn text_var(env: Env, name: &str) -> Result<Option<String>, String> {
    var(env, name)
        .map(|value| {
            value
                .into_string()
                .map_err(|_| format!("{name}: the value is not text in UTF-8"))
        })
        .transpose()
}

/// A participant name: one or two parts of 1 to 64 characters `[a-z0-9-]`
/// with a `/` between them. Nothing else gets into a file name.
fn valid_name(name: &str) -> bool {
    let part = |p: &str| {
        (1..=64).contains(&p.len())
            && p.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    match name.split_once('/') {
        Some((first, second)) => part(first) && part(second),
        None => part(name),
    }
}

/// The directories profiles are looked for in, the one of the wrapper that
/// belongs to the system first: `wireroost.ps1` on Windows and
/// `wireroost.sh` elsewhere. Then that of the other wrapper, which runs on
/// the same machine in PowerShell for Linux and macOS and in bash for Windows.
fn profile_dirs(os: &str, env: Env) -> Vec<PathBuf> {
    let under = |root: Option<PathBuf>, rest: &[&str]| {
        root.map(|root| rest.iter().fold(root, |path, part| path.join(part)))
    };
    let path = |name: &str| var(env, name).map(PathBuf::from);
    let dirs = if os == "windows" {
        let home = path("USERPROFILE");
        vec![
            under(path("LOCALAPPDATA"), &["wireroost"])
                .or_else(|| under(home.clone(), &["AppData", "Local", "wireroost"])),
            under(home, &[".config", "wireroost"]),
        ]
    } else {
        let home = path("HOME");
        let data = under(path("XDG_DATA_HOME"), &["wireroost"])
            .or_else(|| under(home.clone(), &[".local", "share", "wireroost"]));
        let mut dirs = vec![under(home.clone(), &[".config", "wireroost"])];
        if os == "macos" {
            dirs.push(under(
                home,
                &["Library", "Application Support", "wireroost"],
            ));
        }
        dirs.push(data);
        dirs
    };
    dirs.into_iter().flatten().collect()
}

/// Reads the profile: the one of `name` (the `--profile` option), else of
/// `WIREROOST_PROFILE`, else the file in `WIREROOST_CURL_CONFIG`. It never
/// picks one itself, also when the machine has only one: an agent that
/// forgot its name must not speak with the token of another.
///
/// An error has no token in it, also when the file is not one the bridge can
/// read, or the token stands where the name or the path belongs.
pub fn load(name: Option<String>, env: Env) -> Result<Profile, String> {
    load_on(std::env::consts::OS, name, env).map_err(|e| out::clean_of_strangers(&e))
}

fn load_on(os: &str, name: Option<String>, env: Env) -> Result<Profile, String> {
    let (name, from) = match name {
        Some(name) => (Some(name), "--profile"),
        None => (text_var(env, "WIREROOST_PROFILE")?, "WIREROOST_PROFILE"),
    };
    let path = match &name {
        Some(name) => {
            if !valid_name(name) {
                return Err(format!(
                    "{from}: a participant name is expected, such as win/builder: 1-64 characters [a-z0-9-], at most one /"
                ));
            }
            let dirs = profile_dirs(os, env);
            let file = format!("{}.curl", name.replace('/', "_"));
            let Some(first) = dirs.first() else {
                return Err("the directory of the profiles is unknown: the home directory of this user is not set".into());
            };
            dirs.iter()
                .map(|dir| dir.join(&file))
                .find(|path| path.is_file())
                .ok_or_else(|| {
                    format!(
                        "there is no profile {name}: {}. Check the name, or run the setup command that wireroost add printed for this participant",
                        first.join(&file).display()
                    )
                })?
        }
        None => var(env, "WIREROOST_CURL_CONFIG").map(PathBuf::from).ok_or(
            "no profile is selected: pass --profile NAME (or set WIREROOST_PROFILE, or WIREROOST_CURL_CONFIG)",
        )?,
    };
    let bytes = std::fs::read(&path)
        .map_err(|e| format!("cannot read the profile {}: {e}", path.display()))?;
    let url = text_var(env, "WIREROOST_URL")?;
    parse(&bytes, name, url).map_err(|e| {
        let shown = path.display().to_string();
        // A short token cannot be hidden anywhere, so the path goes.
        let short = suspects(&bytes)
            .into_iter()
            .inspect(|word| out::hide(word))
            .any(|word| word.len() < out::SHORTEST && shown.contains(&word));
        if short { e } else { format!("{e}: {shown}") }
    })
}

/// What could be the token in a file that is no profile: every word after
/// `Bearer`, or after `Authorization` in a line without that.
fn suspects(bytes: &[u8]) -> Vec<String> {
    // UTF-16 has zero bytes between the letters.
    let bytes: Vec<u8> = bytes.iter().copied().filter(|b| *b != 0).collect();
    let text = String::from_utf8_lossy(&bytes);
    let mut words = Vec::new();
    for line in text.lines() {
        let low = line.to_ascii_lowercase();
        let Some(at) = low.rfind("bearer").map(|at| at + 6).or_else(|| {
            let at = low.find("authorization")?;
            Some(at + "authorization".len())
        }) else {
            continue;
        };
        let is_end = |c: char| c == '"' || c == '\u{fffd}' || c.is_whitespace();
        words.extend(
            line[at..]
                .split(is_end)
                .map(|word| word.trim_matches([':', '=']))
                .filter(|word| !word.is_empty())
                .map(str::to_owned),
        );
    }
    words
}

/// The profile in `bytes`; `url` wins over the address in it. An error says
/// what is wrong and where, and quotes nothing of the file but option names.
fn parse(
    bytes: &[u8],
    participant: Option<String>,
    url: Option<String>,
) -> Result<Profile, String> {
    if bytes.contains(&0) {
        return Err("the profile contains a zero byte, as a file saved as UTF-16 does: save the file as UTF-8 without zero bytes".into());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "the profile is not text in UTF-8: save the file as UTF-8".to_owned())?;
    let mut addresses = Vec::new();
    let mut headers = Vec::new();
    let mut token = false;
    let mut cacert = None;
    for (number, line) in text.split('\n').enumerate() {
        let number = number + 1;
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.trim_start_matches([' ', '\t']).starts_with('\u{feff}') {
            return Err(format!(
                "line {number} of the profile starts with a UTF-8 byte order mark, which the wrappers do not accept either: save the file as UTF-8 without a byte order mark"
            ));
        }
        if let Some(address) = line.strip_prefix(URL_MARK) {
            addresses.push(address);
        }
        let Some((option, value)) = option(line) else {
            continue;
        };
        match option {
            "header" | "H" => {
                let wrong = || format!("line {number} of the profile: not a header as NAME: VALUE");
                let (name, value) = value.split_once(':').ok_or_else(wrong)?;
                let value = value.trim();
                let name: HeaderName = name.trim().parse().map_err(|_| wrong())?;
                let mut header: HeaderValue = value.parse().map_err(|_| wrong())?;
                // Every request says itself what its body is.
                if name == header::CONTENT_TYPE {
                    continue;
                }
                if [
                    header::HOST,
                    header::CONNECTION,
                    header::CONTENT_LENGTH,
                    header::TRANSFER_ENCODING,
                ]
                .contains(&name)
                {
                    return Err(format!(
                        "line {number} of the profile: the bridge sets the header {name} itself"
                    ));
                }
                if name == header::AUTHORIZATION {
                    let found = value
                        .split_once(' ')
                        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
                        .map(|(_, token)| token.trim())
                        .filter(|token| !token.is_empty())
                        .ok_or(format!(
                            "line {number} of the profile: the header Authorization must be Bearer and the token"
                        ))?;
                    out::hide(found);
                    if found.len() < out::SHORTEST {
                        return Err(format!(
                            "line {number} of the profile: the token is shorter than {} characters. The bridge cannot keep such a token out of what it says, and it is easy to guess: give the participant a new one, as wireroost add makes them",
                            out::SHORTEST
                        ));
                    }
                    if std::mem::replace(&mut token, true) {
                        return Err("the profile has more than one token, leave one".into());
                    }
                }
                header.set_sensitive(true);
                headers.push((name, header));
            }
            "cacert" => cacert = Some(PathBuf::from(value)),
            other => {
                // Only what looks like a name of curl: never a value that
                // was put on the wrong line.
                let shown = if other.len() <= 30
                    && other.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
                {
                    format!("the option {other}")
                } else {
                    "this option".to_owned()
                };
                return Err(format!(
                    "line {number} of the profile: the bridge does not know {shown}, only header and cacert"
                ));
            }
        }
    }
    if !token {
        return Err(
            "the profile has no line with the token: header = \"Authorization: Bearer TOKEN\""
                .into(),
        );
    }
    let base = match url {
        Some(url) => Base::parse(&url).ok_or(
            "WIREROOST_URL: not an address such as http://roost.local:8080. The profile",
        )?,
        None => match addresses[..] {
            [address] => Base::parse(address).ok_or("the server address in the profile is not valid: it must look like http://roost.local:8080")?,
            [] => return Err(format!("the profile has no line '{URL_MARK}URL' with the server address. Set WIREROOST_URL, or run the setup command that wireroost add printed for this participant again")),
            _ => return Err(format!("the profile has more than one server address line ('{URL_MARK}URL'), leave one")),
        },
    };
    Ok(Profile {
        participant,
        base,
        headers,
        cacert,
    })
}

/// The option and the value in a line of a curl configuration file, read the
/// way curl reads it; `None` for an empty line and a comment.
fn option(line: &str) -> Option<(&str, String)> {
    let line = line.trim_matches([' ', '\t']);
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    // After `--header` the name ends at a space only, after `header` also at
    // one of the two separators.
    let dashed = line.starts_with('-');
    let separator = |c: char| c == ' ' || c == '\t' || (!dashed && (c == '=' || c == ':'));
    let end = line.find(separator).unwrap_or(line.len());
    let (name, rest) = line.split_at(end);
    let name = name
        .strip_prefix("--")
        .or_else(|| name.strip_prefix('-'))
        .unwrap_or(name);
    let rest = rest.trim_start_matches(separator);
    let value = match rest.strip_prefix('"') {
        None => rest.split([' ', '\t']).next().unwrap_or("").to_owned(),
        Some(quoted) => {
            let mut value = String::new();
            let mut chars = quoted.chars();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some('t') => value.push('\t'),
                        Some('n') => value.push('\n'),
                        Some('r') => value.push('\r'),
                        Some('v') => value.push('\u{b}'),
                        Some(other) => value.push(other),
                        None => {}
                    },
                    other => value.push(other),
                }
            }
            value
        }
    };
    Some((name, value))
}

/// A relative path is one in the directory the bridge was started in.
pub fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn setup_profile(url: &str) -> String {
        format!(
            "# wireroost-url: {url}\nheader = \"Authorization: Bearer {TOKEN}\"\nheader = \"Content-Type: text/plain; charset=utf-8\"\n"
        )
    }

    fn read(text: &str) -> Result<Profile, String> {
        parse(text.as_bytes(), None, None)
    }

    #[test]
    fn a_profile_of_the_setup_command() {
        for text in [
            setup_profile("http://roost.local:8080"),
            setup_profile("http://roost.local:8080///").replace('\n', "\r\n"),
        ] {
            let p = read(&text).unwrap();
            assert_eq!(p.base.to_string(), "http://roost.local:8080");
            assert_eq!((p.base.host.as_str(), p.base.port), ("roost.local", 8080));
            assert_eq!(p.headers.len(), 1, "the bridge sets Content-Type itself");
            assert_eq!(p.headers[0].1, format!("Bearer {TOKEN}"));
            assert!(out::holds_token(format!("a{TOKEN}b").as_bytes()));
        }
    }

    #[test]
    fn lines_are_read_as_curl_reads_them() {
        for line in [
            "header = \"Authorization: Bearer abcabcabcabc\"",
            "header=\"Authorization: Bearer abcabcabcabc\"",
            "  header: \"Authorization: Bearer abcabcabcabc\"  # the token",
            "--header \"Authorization: Bearer abcabcabcabc\"",
            "-H \"Authorization: Bearer abcabcabcabc\"",
            "header \"authorization: bearer abcabcabcabc\"",
            "header = \"Authorization: \\Bearer abcabcabcabc\"",
        ] {
            let p = read(&format!("# wireroost-url: http://h\n\n# a note\n{line}\n")).unwrap();
            let header = p.headers[0].1.to_str().unwrap();
            assert!(header.eq_ignore_ascii_case("bearer abcabcabcabc"), "{line}");
        }
        let p = read(&format!(
            "{}cacert = \"/etc/roost root.crt\"\nheader = \"X-Gate: one two\"\n",
            setup_profile("https://h")
        ))
        .unwrap();
        assert_eq!(p.cacert.unwrap(), Path::new("/etc/roost root.crt"));
        assert_eq!(p.headers[1].0, "x-gate");
        assert_eq!(p.headers[1].1, "one two");
    }

    #[test]
    fn addresses() {
        for (url, shown, host, port) in [
            (
                "http://roost.local",
                "http://roost.local",
                "roost.local",
                80,
            ),
            (
                "https://roost.local/",
                "https://roost.local",
                "roost.local",
                443,
            ),
            (
                "http://192.0.2.10:8080",
                "http://192.0.2.10:8080",
                "192.0.2.10",
                8080,
            ),
            (
                "http://[2001:db8::1]:81",
                "http://[2001:db8::1]:81",
                "2001:db8::1",
                81,
            ),
            ("http://h/sub/", "http://h/sub", "h", 80),
        ] {
            let base = Base::parse(url).unwrap();
            assert_eq!(base.to_string(), shown);
            assert_eq!((base.host.as_str(), base.port), (host, port));
        }
        for url in [
            "",
            "roost.local",
            "roost.local:8080",
            "ftp://h",
            "http://",
            "http://h:port",
            "http://h:99999",
            "http://h h",
            "http://u:p@h",
            "http://h/?a=b",
            "http://h/#x",
        ] {
            assert_eq!(Base::parse(url), None, "{url}");
        }
    }

    #[test]
    fn a_profile_that_is_refused_says_why_and_keeps_the_token() {
        let good = setup_profile("http://h");
        for (text, part) in [
            (
                good.replace("http://h", "h"),
                "server address in the profile is not valid",
            ),
            (
                good.replace("# wireroost-url: ", "# url: "),
                "no line '# wireroost-url: URL'",
            ),
            (
                format!("# wireroost-url: http://b\n{good}"),
                "more than one server address",
            ),
            (
                format!("{good}{good}").replacen("# wireroost-url: http://h\n", "", 1),
                "more than one token",
            ),
            (
                good.replace("Bearer ", "Basic "),
                "must be Bearer and the token",
            ),
            (
                good.replace("Bearer ", "Bearer"),
                "must be Bearer and the token",
            ),
            (
                good.replace("Authorization: ", ""),
                "not a header as NAME: VALUE",
            ),
            (
                "# wireroost-url: http://h\n".into(),
                "no line with the token",
            ),
            (
                format!("\u{feff}{good}"),
                "line 1 of the profile starts with a UTF-8 byte order mark",
            ),
            (
                format!("{good} \u{feff}{good}"),
                "line 4 of the profile starts with a UTF-8 byte order mark",
            ),
            (format!("{good}\0"), "zero byte"),
            (
                format!("{good}proxy = http://p\n"),
                "line 4 of the profile: the bridge does not know the option proxy",
            ),
            (
                format!("{good}{TOKEN}\n"),
                "the bridge does not know this option",
            ),
            (
                format!("{good}header = \"Host: a\"\n"),
                "sets the header host itself",
            ),
        ] {
            let e = read(&text).unwrap_err();
            assert!(e.contains(part), "{e}\n  does not have: {part}");
            assert!(!e.contains(TOKEN), "{e}");
        }
        assert!(parse(b"\xff", None, None).unwrap_err().contains("UTF-8"));
    }

    #[test]
    fn the_token_has_no_way_into_a_text() {
        let p = read(&setup_profile("http://h")).unwrap();
        assert!(!format!("{p:?}").contains(TOKEN), "{p:?}");
    }

    #[test]
    fn where_profiles_are() {
        let env = |name: &str| -> Option<OsString> {
            Some(match name {
                "HOME" => "/home/u".into(),
                "USERPROFILE" => "/users/u".into(),
                "LOCALAPPDATA" => "/users/u/local".into(),
                _ => return None,
            })
        };
        let dirs = |os: &str| -> Vec<String> {
            profile_dirs(os, &env)
                .iter()
                .map(|p| p.to_str().unwrap().replace('\\', "/"))
                .collect()
        };
        assert_eq!(
            dirs("linux"),
            [
                "/home/u/.config/wireroost",
                "/home/u/.local/share/wireroost"
            ]
        );
        assert_eq!(
            dirs("macos"),
            [
                "/home/u/.config/wireroost",
                "/home/u/Library/Application Support/wireroost",
                "/home/u/.local/share/wireroost"
            ]
        );
        assert_eq!(
            dirs("windows"),
            ["/users/u/local/wireroost", "/users/u/.config/wireroost"]
        );
        assert!(profile_dirs("linux", &|_| None).is_empty());
    }

    #[test]
    fn which_profile_is_read() {
        let home = std::env::temp_dir().join(format!("wireroost-mcp-{}", uuid::Uuid::new_v4()));
        let dir = home.join(".config").join("wireroost");
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["alice", "win_builder"] {
            let text = setup_profile(&format!("http://{}", name.replace('_', "-")));
            std::fs::write(dir.join(format!("{name}.curl")), text).unwrap();
        }
        let load = |name: Option<&str>, vars: &[(&str, &Path)]| {
            let env = |asked: &str| {
                if asked == "HOME" {
                    return Some(home.clone().into_os_string());
                }
                vars.iter()
                    .find(|(name, _)| *name == asked)
                    .map(|(_, value)| value.as_os_str().to_owned())
            };
            load_on("linux", name.map(str::to_owned), &env).map(|p| p.base.to_string())
        };
        let alice = dir.join("alice.curl");
        let alice: &[(&str, &Path)] = &[("WIREROOST_CURL_CONFIG", &alice)];
        let by_name: &[(&str, &Path)] = &[("WIREROOST_PROFILE", Path::new("alice"))];
        assert_eq!(
            load(Some("win/builder"), by_name).unwrap(),
            "http://win-builder"
        );
        assert_eq!(load(None, by_name).unwrap(), "http://alice");
        assert_eq!(load(None, alice).unwrap(), "http://alice");
        assert_eq!(
            load(Some("win/builder"), alice).unwrap(),
            "http://win-builder"
        );
        let url: &[(&str, &Path)] = &[("WIREROOST_URL", Path::new("http://other:1/"))];
        assert_eq!(load(Some("alice"), url).unwrap(), "http://other:1");
        let bad: &[(&str, &Path)] = &[("WIREROOST_URL", Path::new("other"))];
        assert!(
            load(Some("alice"), bad)
                .unwrap_err()
                .contains("WIREROOST_URL")
        );
        assert!(
            load(None, &[])
                .unwrap_err()
                .contains("no profile is selected")
        );
        assert!(
            load(Some("bob"), &[])
                .unwrap_err()
                .contains("there is no profile bob")
        );
        for name in ["", "../alice", "/alice", "a/b/c", "Alice", "a\\b", "a_b"] {
            let e = load(Some(name), alice).unwrap_err();
            assert!(e.contains("a participant name is expected"), "{name}: {e}");
        }
        std::fs::remove_dir_all(&home).unwrap();
    }
}
