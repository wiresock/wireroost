//! Sessions of the web page: what a signed-in browser has instead of a token.
//!
//! `POST /session` gives the browser of an owner a cookie that scripts cannot
//! read, and the server remembers it here, in memory only: a restart ends
//! every session. Agents, the wrappers and the command line know nothing of
//! this: a request with an `Authorization` header is never looked up here.

use crate::util::sha256_hex;
use axum::http::HeaderMap;
use axum::http::header::{COOKIE, HOST, ORIGIN};
use std::collections::HashMap;

/// The name of the cookie.
pub const COOKIE_NAME: &str = concat!(command_name!(), "_session");
/// How long a session lasts from the sign-in, in seconds: 30 days, also when
/// it is in use.
pub const MAX_AGE: i64 = 30 * 24 * 60 * 60;
/// How many sessions are kept; one more drops the oldest.
pub const MAX_SESSIONS: usize = 64;

/// Whose session it is: the name and the hash of the token the owner signed in
/// with. Both are compared with the participants the server knows at the
/// moment of every request, so a session ends with the token it came from.
#[derive(Clone)]
pub struct Session {
    pub participant: String,
    pub token_sha256: String,
}

struct Stored {
    session: Session,
    created: i64,
    /// The order of creation: tells sessions of the same second apart.
    number: u64,
}

/// The sessions, by the SHA-256 of the value of the cookie. The value itself
/// is not kept.
#[derive(Default)]
pub struct Sessions {
    by_hash: HashMap<String, Stored>,
    created: u64,
}

impl Sessions {
    /// Remembers a session that begins at `now`. Drops the expired ones and,
    /// if there are still `MAX_SESSIONS`, the oldest.
    pub fn insert(&mut self, token: &str, session: Session, now: i64) {
        self.by_hash.retain(|_, s| !s.expired(now));
        while self.by_hash.len() >= MAX_SESSIONS {
            let oldest = self
                .by_hash
                .iter()
                .min_by_key(|(_, s)| (s.created, s.number))
                .map(|(hash, _)| hash.clone());
            match oldest {
                Some(hash) => self.by_hash.remove(&hash),
                None => break,
            };
        }
        self.created += 1;
        self.by_hash.insert(
            sha256_hex(token.as_bytes()),
            Stored {
                session,
                created: now,
                number: self.created,
            },
        );
    }

    /// The session with this hash. An expired one is removed and is not there.
    pub fn get(&mut self, hash: &str, now: i64) -> Option<Session> {
        if self.by_hash.get(hash)?.expired(now) {
            self.by_hash.remove(hash);
            return None;
        }
        self.by_hash.get(hash).map(|s| s.session.clone())
    }

    pub fn remove(&mut self, hash: &str) {
        self.by_hash.remove(hash);
    }

    /// Drops the sessions that `keep` refuses.
    pub fn retain(&mut self, keep: impl Fn(&Session) -> bool) {
        self.by_hash.retain(|_, s| keep(&s.session));
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.by_hash.len()
    }
}

impl Stored {
    fn expired(&self, now: i64) -> bool {
        now.saturating_sub(self.created) >= MAX_AGE
    }
}

/// The hashes of the session cookies of a request: none when it has no such
/// cookie. A browser sends one; there can be more when another program on the
/// same host set a cookie of this name for a path. Read as bytes: a cookie of
/// another program next to it can hold anything.
pub fn cookie_hashes(headers: &HeaderMap) -> Vec<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .flat_map(|line| line.as_bytes().split(|b| *b == b';'))
        .filter_map(|pair| {
            let at = pair.iter().position(|b| *b == b'=')?;
            let (name, value) = (&pair[..at], &pair[at + 1..]);
            (name.trim_ascii() == COOKIE_NAME.as_bytes()).then(|| sha256_hex(value.trim_ascii()))
        })
        .collect()
}

/// The `Set-Cookie` value that gives the browser a session.
pub fn set_cookie(token: &str, secure: bool) -> String {
    cookie(token, MAX_AGE, secure)
}

/// The `Set-Cookie` value that takes the cookie away again.
pub fn clear_cookie(secure: bool) -> String {
    cookie("", 0, secure)
}

fn cookie(value: &str, max_age: i64, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{COOKIE_NAME}={value}; HttpOnly; SameSite=Strict; Path=/; Max-Age={max_age}{secure}")
}

/// Whether a request that changes something comes from the server's own page
/// (see `own_page`).
pub fn same_origin(headers: &HeaderMap, public_url: Option<&str>) -> bool {
    own_page(headers, public_url, true)
}

/// Whether a request comes from the server's own page: `write` for one that
/// changes something, as opposed to a read. Asked only of requests the cookie
/// authorizes: the browser adds the cookie by itself, also to a request made
/// by a page on another port of this host, which `SameSite=Strict` takes for
/// the same site.
///
/// Two headers tell where a request comes from, and each that is there has
/// to agree:
///
/// - `Sec-Fetch-Site`, which the browser sets and a page cannot: it has to
///   be `same-origin`. A read may also have `none`, which is an address the
///   user typed or kept, not a request of some page.
/// - `Origin`, the address of the page. It has to be the host the request
///   came to or `public_url`, for a proxy that changes `Host`. Whether a proxy
///   in front speaks HTTPS is not known here, and forwarding headers are not
///   looked at, so the host is taken with either scheme, unless `public_url`
///   says that the server is reached over HTTPS: then only with that one,
///   and a page loaded over plain HTTP is not the server's own.
///
/// With neither header, a write is refused. A read is let through: a browser
/// too old for `Sec-Fetch-Site` sends no `Origin` with the reads of the page
/// itself either.
pub fn own_page(headers: &HeaderMap, public_url: Option<&str>, write: bool) -> bool {
    let only = |name: &str| {
        let mut values = headers.get_all(name).iter();
        match (values.next(), values.next()) {
            (Some(value), None) => value.to_str().ok(),
            _ => None,
        }
    };
    const SITE: &str = "sec-fetch-site";
    let vouched = match (headers.contains_key(SITE), only(SITE)) {
        (false, _) => false,
        (true, Some("same-origin")) => true,
        (true, Some("none")) if !write => true,
        (true, _) => return false,
    };
    if !headers.contains_key(ORIGIN) {
        return vouched || !write;
    }
    let Some(origin) = only(ORIGIN.as_str()).and_then(normal_origin) else {
        return false;
    };
    let https_only = public_url.is_some_and(|url| url.starts_with("https://"));
    let schemes: &[&str] = if https_only {
        &["https"]
    } else {
        &["http", "https"]
    };
    let from_host = only(HOST.as_str()).is_some_and(|host| {
        schemes
            .iter()
            .any(|scheme| normal_origin(&format!("{scheme}://{host}")).as_ref() == Some(&origin))
    });
    from_host || public_url.and_then(normal_origin).as_ref() == Some(&origin)
}

/// `http://HOST[:PORT]` or `https://HOST[:PORT]` in lowercase and without the
/// default port of the scheme. `None` for anything else, `null` included: the
/// host and the port are what `url_from_host_header` accepts.
fn normal_origin(origin: &str) -> Option<String> {
    let origin = origin.to_ascii_lowercase();
    let (scheme, host) = origin.split_once("://")?;
    let default_port = match scheme {
        "http" => ":80",
        "https" => ":443",
        _ => return None,
    };
    crate::setup::url_from_host_header(host)?;
    let host = host.strip_suffix(default_port).unwrap_or(host);
    Some(format!("{scheme}://{host}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(name: &str) -> Session {
        Session {
            participant: name.to_owned(),
            token_sha256: sha256_hex(name.as_bytes()),
        }
    }

    fn has(sessions: &mut Sessions, token: &str, now: i64) -> bool {
        sessions.get(&sha256_hex(token.as_bytes()), now).is_some()
    }

    #[test]
    fn a_session_lasts_thirty_days_from_the_sign_in() {
        let mut sessions = Sessions::default();
        sessions.insert("t", session("alice"), 1000);
        assert!(has(&mut sessions, "t", 1000));
        // Using it does not make it longer.
        assert!(has(&mut sessions, "t", 1000 + MAX_AGE - 1));
        assert!(!has(&mut sessions, "t", 1000 + MAX_AGE));
        assert_eq!(sessions.len(), 0, "an expired session is removed");
        assert_eq!(MAX_AGE, 2_592_000);
    }

    #[test]
    fn one_session_too_many_drops_the_oldest() {
        let mut sessions = Sessions::default();
        // All in the same second: the order of creation decides.
        for n in 0..MAX_SESSIONS {
            sessions.insert(&format!("t{n}"), session("alice"), 1000);
        }
        assert!(has(&mut sessions, "t0", 1000));
        sessions.insert("one more", session("alice"), 1000);
        assert_eq!(sessions.len(), MAX_SESSIONS);
        assert!(!has(&mut sessions, "t0", 1000));
        assert!(has(&mut sessions, "t1", 1000) && has(&mut sessions, "one more", 1000));

        // Expired sessions go first: nobody else has to make room.
        let mut sessions = Sessions::default();
        sessions.insert("old", session("alice"), 0);
        for n in 1..MAX_SESSIONS {
            sessions.insert(&format!("t{n}"), session("alice"), 5000);
        }
        sessions.insert("one more", session("alice"), MAX_AGE);
        assert_eq!(sessions.len(), MAX_SESSIONS);
        assert!(has(&mut sessions, "t1", MAX_AGE));
    }

    #[test]
    fn the_cookie_is_found_among_others() {
        let hashes = |lines: &[&[u8]]| {
            let mut headers = HeaderMap::new();
            for line in lines {
                headers.append(COOKIE, axum::http::HeaderValue::from_bytes(line).unwrap());
            }
            cookie_hashes(&headers)
        };
        let abc = sha256_hex(b"abc");
        for lines in [
            &[&b"wireroost_session=abc"[..]][..],
            &[b"a=1; wireroost_session=abc; b=2"],
            &[b"a=1;wireroost_session=abc"],
            &[b"a=1", b" wireroost_session = abc "],
            &[b"other=\xd1\x8f; wireroost_session=abc"],
        ] {
            assert_eq!(hashes(lines), std::slice::from_ref(&abc), "{lines:?}");
        }
        for lines in [
            &[][..],
            &[&b""[..]],
            &[b"wireroost_session"],
            &[b"xwireroost_session=abc"],
            &[b"Wireroost_Session=abc"],
            &[b"a=wireroost_session=abc"],
        ] {
            assert!(hashes(lines).is_empty(), "{lines:?}");
        }
        assert_eq!(hashes(&[b"wireroost_session="]), [sha256_hex(b"")]);
        assert_eq!(
            hashes(&[b"wireroost_session=abc; wireroost_session=x"]).len(),
            2
        );
    }

    #[test]
    fn a_write_with_the_cookie_must_come_from_the_page() {
        type Sent<'a> = &'a [(&'static str, &'a str)];
        let check = |sent: Sent, public_url: Option<&str>| {
            let mut headers = HeaderMap::new();
            for (name, value) in sent {
                headers.append(*name, value.parse().unwrap());
            }
            same_origin(&headers, public_url)
        };
        const PI: &str = "192.0.2.9:8080";
        let accepted: &[(Sent, Option<&str>)] = &[
            // The same host and port, over http and behind a proxy with HTTPS.
            (&[("host", PI), ("origin", "http://192.0.2.9:8080")], None),
            (&[("host", PI), ("origin", "https://192.0.2.9:8080")], None),
            // Default ports, written or not, on either side; case.
            (
                &[
                    ("host", "roost.example"),
                    ("origin", "http://roost.example"),
                ],
                None,
            ),
            (
                &[
                    ("host", "roost.example:80"),
                    ("origin", "http://roost.example"),
                ],
                None,
            ),
            (
                &[
                    ("host", "roost.example"),
                    ("origin", "http://roost.example:80"),
                ],
                None,
            ),
            (
                &[
                    ("host", "roost.example:443"),
                    ("origin", "https://roost.example"),
                ],
                None,
            ),
            (
                &[
                    ("host", "Roost.Example"),
                    ("origin", "https://roost.example:443"),
                ],
                None,
            ),
            (
                &[("host", "[::1]:8080"), ("origin", "http://[::1]:8080")],
                None,
            ),
            // A proxy that changes Host: public_url tells the address.
            (
                &[
                    ("host", "127.0.0.1:8080"),
                    ("origin", "https://roost.example"),
                ],
                Some("https://roost.example"),
            ),
            (
                &[
                    ("host", "127.0.0.1:8080"),
                    ("origin", "https://roost.example"),
                ],
                Some("https://ROOST.example:443"),
            ),
            (
                &[("origin", "http://roost.example:8080")],
                Some("http://roost.example:8080"),
            ),
            // Both headers, and they agree.
            (
                &[
                    ("host", PI),
                    ("origin", "http://192.0.2.9:8080"),
                    ("sec-fetch-site", "same-origin"),
                ],
                None,
            ),
            (&[("host", PI), ("sec-fetch-site", "same-origin")], None),
        ];
        for (sent, public_url) in accepted {
            assert!(check(sent, *public_url), "{sent:?} {public_url:?}");
        }
        let refused: &[(Sent, Option<&str>)] = &[
            (&[("host", PI), ("origin", "http://evil.example")], None),
            (
                &[("host", PI), ("origin", "http://evil.example")],
                Some("http://roost.example"),
            ),
            // Another port of the same host is the same site, not the same origin.
            (&[("host", PI), ("origin", "http://192.0.2.9:3000")], None),
            (&[("host", PI), ("origin", "http://192.0.2.9")], None),
            // 443 is not the default port of http.
            (
                &[
                    ("host", "roost.example"),
                    ("origin", "http://roost.example:443"),
                ],
                None,
            ),
            // The scheme of public_url counts: http there is another origin.
            (
                &[
                    ("host", "127.0.0.1:8080"),
                    ("origin", "http://roost.example"),
                ],
                Some("https://roost.example"),
            ),
            // With public_url on HTTPS the host counts over HTTPS only: a
            // page loaded over plain HTTP is not the server's own.
            (
                &[
                    ("host", "roost.example"),
                    ("origin", "http://roost.example"),
                ],
                Some("https://roost.example"),
            ),
            (
                &[
                    ("host", "roost.example:8080"),
                    ("origin", "http://roost.example:8080"),
                ],
                Some("https://roost.example"),
            ),
            // What the browser says of the request counts next to Origin: a
            // page on another port of this host is the same site only.
            (
                &[
                    ("host", PI),
                    ("origin", "http://192.0.2.9:8080"),
                    ("sec-fetch-site", "cross-site"),
                ],
                None,
            ),
            (
                &[
                    ("host", PI),
                    ("origin", "http://192.0.2.9:8080"),
                    ("sec-fetch-site", "same-site"),
                ],
                None,
            ),
            (&[("host", PI), ("origin", "null")], None),
            (
                &[
                    ("host", PI),
                    ("origin", "null"),
                    ("sec-fetch-site", "same-origin"),
                ],
                None,
            ),
            (&[("host", PI), ("origin", "")], None),
            (&[("host", PI), ("origin", "http://192.0.2.9:8080/")], None),
            (&[("host", PI), ("origin", "ftp://192.0.2.9:8080")], None),
            (&[("host", PI), ("origin", "http://u@192.0.2.9:8080")], None),
            (
                &[
                    ("host", PI),
                    ("origin", "http://192.0.2.9:8080"),
                    ("origin", "http://192.0.2.9:8080"),
                ],
                None,
            ),
            // Two Host headers: neither is believed.
            (
                &[
                    ("host", PI),
                    ("host", PI),
                    ("origin", "http://192.0.2.9:8080"),
                ],
                None,
            ),
            (&[("origin", "http://192.0.2.9:8080")], None),
            (&[("host", PI), ("sec-fetch-site", "same-site")], None),
            (&[("host", PI), ("sec-fetch-site", "cross-site")], None),
            // A write is never an address the user typed.
            (&[("host", PI), ("sec-fetch-site", "none")], None),
            (
                &[
                    ("host", PI),
                    ("sec-fetch-site", "same-origin"),
                    ("sec-fetch-site", "same-origin"),
                ],
                None,
            ),
            (&[("host", PI)], None),
        ];
        for (sent, public_url) in refused {
            assert!(!check(sent, *public_url), "{sent:?} {public_url:?}");
        }
    }

    /// A read needs no header, but the ones that are there have to agree.
    #[test]
    fn a_read_with_the_cookie_must_not_come_from_elsewhere() {
        type Sent<'a> = &'a [(&'static str, &'a str)];
        let read = |sent: Sent, public_url: Option<&str>| {
            let mut headers = HeaderMap::new();
            for (name, value) in sent {
                headers.append(*name, value.parse().unwrap());
            }
            own_page(&headers, public_url, false)
        };
        const PI: &str = "192.0.2.9:8080";
        let accepted: &[Sent] = &[
            // A browser without Sec-Fetch-Site, or a program with the cookie.
            &[("host", PI)],
            // The page itself, and an address the user typed or kept.
            &[("host", PI), ("sec-fetch-site", "same-origin")],
            &[("host", PI), ("sec-fetch-site", "none")],
            &[("host", PI), ("origin", "http://192.0.2.9:8080")],
            &[
                ("host", PI),
                ("origin", "http://192.0.2.9:8080"),
                ("sec-fetch-site", "same-origin"),
            ],
        ];
        for sent in accepted {
            assert!(read(sent, None), "{sent:?}");
        }
        let refused: &[Sent] = &[
            // Another port of this host, with the cookie that the browser adds.
            &[("host", PI), ("sec-fetch-site", "same-site")],
            &[("host", PI), ("sec-fetch-site", "cross-site")],
            &[("host", PI), ("sec-fetch-site", "")],
            &[("host", PI), ("origin", "http://192.0.2.9:3000")],
            &[
                ("host", PI),
                ("origin", "http://192.0.2.9:3000"),
                ("sec-fetch-site", "same-origin"),
            ],
            &[
                ("host", PI),
                ("origin", "http://192.0.2.9:8080"),
                ("sec-fetch-site", "same-site"),
            ],
            &[
                ("host", PI),
                ("sec-fetch-site", "none"),
                ("sec-fetch-site", "same-site"),
            ],
        ];
        for sent in refused {
            assert!(!read(sent, None), "{sent:?}");
        }
        assert!(!read(
            &[
                ("host", "roost.example"),
                ("origin", "http://roost.example")
            ],
            Some("https://roost.example")
        ));
    }

    #[test]
    fn the_cookie_is_out_of_reach_of_scripts_and_other_sites() {
        assert_eq!(
            set_cookie("abc", false),
            "wireroost_session=abc; HttpOnly; SameSite=Strict; Path=/; Max-Age=2592000"
        );
        assert_eq!(
            set_cookie("abc", true),
            "wireroost_session=abc; HttpOnly; SameSite=Strict; Path=/; Max-Age=2592000; Secure"
        );
        assert_eq!(
            clear_cookie(false),
            "wireroost_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"
        );
        assert!(clear_cookie(true).ends_with("; Max-Age=0; Secure"));
    }
}
