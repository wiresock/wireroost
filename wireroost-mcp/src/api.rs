// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! The WireRoost server as the tools see it: the calls with their time
//! limits, its errors as texts, whether it is a server this bridge works
//! with, and the keys that keep a repeated send from becoming two messages.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use hyper::body::Bytes;
use hyper::header::{self, HeaderName, HeaderValue};
use hyper::{Method, StatusCode};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use tokio::sync::OnceCell;
use tokio::time::{Instant, sleep};
use uuid::Uuid;

use crate::http::{Answer, Call, Client, Failure};
use crate::profile::{Env, Profile};

/// What the server must be able to do. Every version that answers
/// `GET /version` at all has these; files came later (see `ATTACHMENTS`).
const NEEDED: [&str; 11] = [
    "agents",
    "chats",
    "history",
    "idempotency",
    "inbox",
    "read-new",
    "requests",
    "search",
    "send",
    "status",
    "text-format",
];

/// What the three tools for files need.
const ATTACHMENTS: &str = "attachments";

/// How long the question for the version may take. A client gives a server
/// that is starting about ten seconds.
const VERSION_LIMIT: Duration = Duration::from_secs(5);

/// A call that does not wait for messages, and one that may carry a megabyte
/// or more. The first ends before the minute after which some clients give a
/// tool up, so that the agent gets an error that says what happened.
const SHORT_LIMIT: Duration = Duration::from_secs(50);
const LONG_LIMIT: Duration = Duration::from_secs(300);

/// What a call that waits for messages may take on top of its wait.
const WAIT_MARGIN: Duration = Duration::from_secs(7);

/// The most bytes of a text answer: one message has 1 MiB at most, and its
/// text form can be a few times longer.
const MAX_TEXT: usize = 8 * 1024 * 1024;
/// The largest file with room to spare.
const MAX_FILE: usize = 40 * 1024 * 1024;

/// How often a send is tried, and the pause between two tries.
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(2);

/// How long a call with the same arguments as one that succeeded is taken
/// for a repeat of it, and how long one whose outcome is unknown.
const REPEAT_WINDOW: Duration = Duration::from_secs(10 * 60);
const UNKNOWN_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);

const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");

/// Everything but the unreserved characters of RFC 3986.
const QUERY: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// The parameters of a call.
#[derive(Default)]
pub struct Query(String);

impl Query {
    /// For an answer as plain text.
    pub fn text() -> Query {
        Query::default().with("format", Some("text"))
    }

    pub fn with(mut self, name: &str, value: Option<impl ToString>) -> Query {
        if let Some(value) = value {
            self.0.push(if self.0.is_empty() { '?' } else { '&' });
            self.0.push_str(name);
            self.0.push('=');
            self.0
                .extend(utf8_percent_encode(&value.to_string(), QUERY));
        }
        self
    }
}

/// The server, once it has said what it is.
struct Server {
    version: String,
    files: bool,
}

/// Why the server cannot be used.
pub enum Unfit {
    /// No answer, or one that says nothing about the server: it may be
    /// better at the next call.
    Away(String),
    /// Another product, a version that is too old, or a token it does not
    /// know. Calling again does not help.
    Wrong(String),
}

pub struct Api {
    client: Client,
    pub profile: Profile,
    server: OnceCell<Server>,
    keys: Mutex<Keys>,
    short: Duration,
    long: Duration,
}

impl Api {
    pub fn new(profile: Profile, env: Env) -> Result<Api, String> {
        // The variable of the wrappers.
        let own = match env("WIREROOST_TIMEOUT").filter(|v| !v.is_empty()) {
            None => None,
            Some(value) => Some(Duration::from_secs(
                value
                    .to_str()
                    .and_then(|v| v.parse().ok())
                    .filter(|seconds| (1..=3600).contains(seconds))
                    .ok_or("WIREROOST_TIMEOUT: must be an integer from 1 to 3600")?,
            )),
        };
        Ok(Api {
            client: Client::new(&profile)?,
            profile,
            server: OnceCell::new(),
            keys: Mutex::default(),
            short: own.unwrap_or(SHORT_LIMIT),
            long: own.unwrap_or(LONG_LIMIT),
        })
    }

    /// Asks the server what it is, until it has answered once. The result is
    /// its version.
    pub async fn check(&self) -> Result<&str, Unfit> {
        self.server
            .get_or_try_init(|| self.ask_version())
            .await
            .map(|server| server.version.as_str())
    }

    async fn ask_version(&self) -> Result<Server, Unfit> {
        let base = &self.profile.base;
        let call = Call {
            limit: VERSION_LIMIT.min(self.short),
            ..self.get("/version".into())
        };
        let answer = self
            .client
            .call(call)
            .await
            .map_err(|e| Unfit::Away(e.to_string()))?;
        match answer.status {
            StatusCode::OK => {}
            StatusCode::UNAUTHORIZED => {
                return Err(Unfit::Wrong(format!("server {base}: {}", refusal(&answer))));
            }
            StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED => {
                return Err(Unfit::Wrong(format!(
                    "server {base} has no GET /version: it is not WireRoost, or a version from before 0.2.0. Check the address, or update the server"
                )));
            }
            _ => {
                return Err(Unfit::Away(format!("server {base}: {}", refusal(&answer))));
            }
        }
        let about: Value = serde_json::from_slice(&answer.body).unwrap_or_default();
        if about["product"] != "WireRoost" {
            return Err(Unfit::Wrong(format!(
                "server {base} is not a WireRoost server. Check the address"
            )));
        }
        let version = about["version"].as_str().unwrap_or("unknown").to_owned();
        let has = |name: &str| {
            about["capabilities"]
                .as_array()
                .is_some_and(|all| all.iter().any(|c| c == name))
        };
        let missing: Vec<_> = NEEDED.into_iter().filter(|name| !has(name)).collect();
        if !missing.is_empty() {
            return Err(Unfit::Wrong(format!(
                "server {base} is WireRoost {version}, which does not work with wireroost-mcp {}: it has no {}. Update the server",
                env!("CARGO_PKG_VERSION"),
                missing.join(", ")
            )));
        }
        Ok(Server {
            version,
            files: has(ATTACHMENTS),
        })
    }

    /// An error when the server takes no files at all.
    pub fn files(&self) -> Result<(), String> {
        match self.server.get() {
            Some(server) if !server.files => Err(format!(
                "server {} is WireRoost {}, which has no attachments: they came with 0.4.0",
                self.profile.base, server.version
            )),
            _ => Ok(()),
        }
    }

    fn get(&self, path: String) -> Call {
        Call {
            method: Method::GET,
            path,
            headers: Vec::new(),
            body: Bytes::new(),
            limit: self.short,
            max_answer: MAX_TEXT,
        }
    }

    /// A call that reads. An answer that is no success is an error.
    pub async fn read(&self, path: &str, query: Query) -> Result<Answer, String> {
        self.run(self.get(format!("{path}{}", query.0))).await
    }

    /// The same for an answer that may have a megabyte or more.
    pub async fn read_long(&self, path: &str, query: Query) -> Result<Answer, String> {
        let call = self.get(format!("{path}{}", query.0));
        self.run(Call {
            limit: self.long,
            ..call
        })
        .await
    }

    /// The same for one that waits up to `wait` seconds for messages.
    pub async fn read_wait(&self, path: &str, query: Query, wait: u64) -> Result<Answer, String> {
        let query = query.with("wait", (wait > 0).then_some(wait));
        let call = self.get(format!("{path}{}", query.0));
        let limit = if wait == 0 {
            self.short
        } else {
            Duration::from_secs(wait) + WAIT_MARGIN
        };
        self.run(Call { limit, ..call }).await
    }

    /// The bytes of a file.
    pub async fn download(&self, path: &str) -> Result<Answer, String> {
        let call = self.get(path.to_owned());
        self.run(Call {
            limit: self.long,
            max_answer: MAX_FILE,
            ..call
        })
        .await
    }

    /// A call that writes something a repeat does not change: an
    /// acknowledgement or a status.
    pub async fn write(&self, path: &str, query: Query, body: String) -> Result<Answer, String> {
        let call = self.get(format!("{path}{}", query.0));
        self.run(Call {
            method: Method::POST,
            headers: vec![content_type("text/plain; charset=utf-8")],
            body: body.into(),
            ..call
        })
        .await
    }

    async fn run(&self, call: Call) -> Result<Answer, String> {
        let answer = self.client.call(call).await.map_err(|e| e.to_string())?;
        if answer.status.is_success() {
            Ok(answer)
        } else {
            Err(refusal(&answer))
        }
    }

    /// Sends a message, once. `own_key` is a key the agent gave; without one
    /// a call that repeats an earlier one goes with the key of that one (see
    /// `Keys`), and the server then answers with the message it has.
    pub async fn send(
        &self,
        path: &str,
        query: Query,
        kind: &'static str,
        body: Bytes,
        own_key: Option<String>,
    ) -> Result<Sent, String> {
        let path = format!("{path}{}", query.0);
        let (key, turn) = match own_key {
            Some(key) => (key, None),
            None => {
                let call = crate::files::sha256(&[path.as_bytes(), b"\0", &body].concat());
                let turn = Turn::begin(&self.keys, call);
                (turn.key.clone(), Some(turn))
            }
        };
        let header = HeaderValue::from_str(&key)
            .map_err(|_| "idempotency_key: 1 to 200 printable ASCII characters".to_owned())?;
        let call = Call {
            method: Method::POST,
            headers: vec![content_type(kind), (IDEMPOTENCY_KEY, header)],
            body,
            limit: self.long,
            ..self.get(path)
        };
        // When the call is cancelled here, the turn ends as `Unknown`.
        let tries = self.try_send(call).await;
        let since = turn.as_ref().and_then(|turn| turn.since);
        let known = match turn {
            Some(turn) => turn.end(tries.fate),
            None => tries.fate,
        };
        let error = match tries.last {
            Ok(answer) if answer.status.is_success() => {
                return Ok(Sent {
                    // 200: the server had the message already. 201: it is new.
                    repeat_of: since.filter(|_| answer.status == StatusCode::OK),
                    answer,
                });
            }
            Ok(answer) => refusal(&answer),
            Err(Failure::NotSent(e)) if known == Fate::Absent => {
                return Err(format!(
                    "{e}. The message was not sent: call the tool again later"
                ));
            }
            Err(e) => e.to_string(),
        };
        Err(match known {
            Fate::Absent => error,
            Fate::Stored => format!(
                "{error}. But the server has the message already: an earlier call with the same arguments stored it"
            ),
            Fate::Unknown => format!(
                "{error}. It is not known whether the message was stored. Call the tool again with the same arguments: it repeats the message under the same key, and the server stores it once"
            ),
        })
    }

    /// Tries a send again when the server was not reached or is busy, always
    /// with the same key and within the time of one call.
    async fn try_send(&self, call: Call) -> Tries {
        let end = Instant::now() + call.limit;
        let mut tried = 0;
        let mut fate = Fate::Absent;
        loop {
            let limit = end.saturating_duration_since(Instant::now());
            let last = self
                .client
                .call(Call {
                    limit,
                    ..call.clone()
                })
                .await;
            tried += 1;
            fate = fate.max(Fate::of(&last));
            let again = match &last {
                Ok(answer) => matches!(answer.status.as_u16(), 502..=504),
                Err(_) => true,
            };
            if !again || tried == TRIES || Instant::now() + PAUSE >= end {
                return Tries { last, fate };
            }
            sleep(PAUSE).await;
        }
    }
}

/// A message that the server has.
pub struct Sent {
    pub answer: Answer,
    /// How long ago the same call was made, when the server had the message
    /// from that one.
    pub repeat_of: Option<Duration>,
}

/// What came of the tries of one send.
struct Tries {
    last: Result<Answer, Failure>,
    /// After all of them: a refusal of the last one takes back nothing that an
    /// earlier one may have done.
    fate: Fate,
}

/// What is known about a message on the server. The greater one wins: one
/// call that stored it makes up for all that did not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fate {
    /// Nothing that was tried can have stored it.
    Absent,
    Unknown,
    Stored,
}

impl Fate {
    /// What one try says about the message.
    fn of(result: &Result<Answer, Failure>) -> Fate {
        match result {
            Ok(answer) if answer.status.is_success() => Fate::Stored,
            Ok(answer) if refused(answer.status) => Fate::Absent,
            Err(Failure::NotSent(_)) => Fate::Absent,
            _ => Fate::Unknown,
        }
    }
}

/// Whether the server has said for certain that this try stored nothing.
fn refused(status: StatusCode) -> bool {
    status.is_client_error() && status != StatusCode::REQUEST_TIMEOUT
        || status == StatusCode::INSUFFICIENT_STORAGE
}

/// The keys of the messages sent, by what was sent.
///
/// An agent repeats a call when it got no answer: its client gave the call
/// up, it was cancelled, the connection broke. The repeat is a new tool call
/// and does not say that it is one, so the bridge goes by the arguments: a
/// call with the same ones gets the key of the first. When that one is known
/// to have been stored, this holds for a few minutes only, since the same
/// words an hour later are a new message.
///
/// A key goes early only when no call with it can have stored the message:
/// every one of them has ended, and every one was refused. It never goes
/// while a call with it is under way, so a call always ends on the key it
/// began with.
#[derive(Default)]
struct Keys(HashMap<String, Key>);

struct Key {
    key: String,
    since: Instant,
    /// The calls with it that have not ended.
    under_way: usize,
    /// What the calls that have ended say about the message.
    fate: Fate,
    /// When a call last ended without a success. Its agent is not through
    /// with the message and repeats the call.
    failed: Option<Instant>,
    /// When it goes, if no call is under way then.
    until: Instant,
}

impl Keys {
    fn begin(&mut self, call: &str, now: Instant) -> (String, Option<Duration>) {
        self.0.retain(|_, k| k.under_way > 0 || now < k.until);
        if let Some(k) = self.0.get_mut(call) {
            k.under_way += 1;
            return (k.key.clone(), Some(now.duration_since(k.since)));
        }
        let key = format!("mcp-{}", Uuid::new_v4().simple());
        let new = Key {
            key: key.clone(),
            since: now,
            under_way: 1,
            fate: Fate::Absent,
            failed: None,
            until: now,
        };
        self.0.insert(call.to_owned(), new);
        (key, None)
    }

    /// Ends a call that began at `begun`, and gives what is known about the
    /// message now.
    fn end(&mut self, call: &str, begun: Instant, fate: Fate, now: Instant) -> Fate {
        let Some(k) = self.0.get_mut(call) else {
            return fate;
        };
        k.under_way -= 1;
        let first = k.fate != Fate::Stored;
        k.fate = k.fate.max(fate);
        let window = match fate {
            Fate::Unknown => UNKNOWN_WINDOW,
            _ => REPEAT_WINDOW,
        };
        match (fate, k.failed) {
            // Counted from the first success, not from every repeat of it.
            (Fate::Stored, None) if !first => {}
            // The repeat that a failed call asked for.
            (Fate::Stored, Some(at)) if at < begun => {
                k.failed = None;
                k.until = now + window;
            }
            // Not for a call that ran beside this one: its repeat is to come.
            (Fate::Stored, _) => k.until = k.until.max(now + window),
            (Fate::Unknown | Fate::Absent, _) => {
                k.failed = Some(now);
                k.until = k.until.max(now + window);
            }
        }
        match (k.fate, k.under_way) {
            (Fate::Absent, 0) => {
                self.0.remove(call);
                Fate::Absent
            }
            // The other call may be storing it right now.
            (Fate::Absent, _) => Fate::Unknown,
            (fate, _) => fate,
        }
    }
}

/// One call with a key of `Keys`. When it is dropped before its end, because
/// the client cancelled the call, nobody knows what came of it.
struct Turn<'a> {
    keys: &'a Mutex<Keys>,
    call: String,
    key: String,
    begun: Instant,
    /// How long before this one the first call with the key was made.
    since: Option<Duration>,
    ended: bool,
}

impl<'a> Turn<'a> {
    fn begin(keys: &'a Mutex<Keys>, call: String) -> Turn<'a> {
        let begun = Instant::now();
        let (key, since) = locked(keys).begin(&call, begun);
        Turn {
            keys,
            call,
            key,
            begun,
            since,
            ended: false,
        }
    }

    fn end(mut self, fate: Fate) -> Fate {
        self.ended = true;
        locked(self.keys).end(&self.call, self.begun, fate, Instant::now())
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if !self.ended {
            locked(self.keys).end(&self.call, self.begun, Fate::Unknown, Instant::now());
        }
    }
}

fn locked(keys: &Mutex<Keys>) -> std::sync::MutexGuard<'_, Keys> {
    keys.lock().unwrap_or_else(PoisonError::into_inner)
}

fn content_type(kind: &'static str) -> (HeaderName, HeaderValue) {
    (header::CONTENT_TYPE, HeaderValue::from_static(kind))
}

/// An error answer as a text: the status and the words of the server. What
/// is not an error of WireRoost, such as the page of a proxy, is named but
/// not shown.
fn refusal(answer: &Answer) -> String {
    let code = answer.status.as_u16();
    let error = serde_json::from_slice::<Value>(&answer.body)
        .ok()
        .and_then(|body| Some(body["error"].as_str()?.to_owned()));
    match error {
        Some(error) => format!("HTTP {code}: {error}"),
        None => format!("HTTP {code}, and the answer is not one of WireRoost"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries() {
        let query = Query::text()
            .with("q", Some("a b&c=ж/%"))
            .with("to", None::<&str>)
            .with("limit", Some(5));
        assert_eq!(query.0, "?format=text&q=a%20b%26c%3D%D0%B6%2F%25&limit=5");
        assert_eq!(Query::default().0, "");
    }

    fn begin<'a>(keys: &'a Mutex<Keys>, call: &str) -> Turn<'a> {
        Turn::begin(keys, call.to_owned())
    }

    /// A call from its beginning to its end, for the tests of the keys.
    fn whole(keys: &Mutex<Keys>, call: &str, fate: Fate) -> (String, Option<Duration>, Fate) {
        let turn = begin(keys, call);
        let (key, since) = (turn.key.clone(), turn.since);
        (key, since, turn.end(fate))
    }

    #[tokio::test(start_paused = true)]
    async fn a_repeated_call_gets_the_key_of_the_first() {
        let keys = Mutex::default();
        let (first, since, _) = whole(&keys, "a", Fate::Unknown);
        assert_eq!(since, None);
        assert_ne!(whole(&keys, "b", Fate::Unknown).0, first);

        // Nobody knows what became of it: hours later it is still a repeat.
        let hour = Duration::from_secs(3600);
        sleep(hour).await;
        assert_eq!(
            whole(&keys, "a", Fate::Stored),
            (first.clone(), Some(hour), Fate::Stored)
        );

        // Stored: a repeat for some minutes, counted from the first success.
        sleep(REPEAT_WINDOW / 2).await;
        assert_eq!(whole(&keys, "a", Fate::Stored).0, first);
        sleep(REPEAT_WINDOW / 2).await;
        let (second, since, _) = whole(&keys, "a", Fate::Stored);
        assert_ne!(second, first);
        assert_eq!(since, None);

        // A repeat of it that failed is to be repeated, and that takes time.
        sleep(REPEAT_WINDOW / 2).await;
        assert_eq!(whole(&keys, "a", Fate::Absent).0, second);
        sleep(REPEAT_WINDOW * 3 / 4).await;
        assert_eq!(
            whole(&keys, "a", Fate::Unknown),
            (second.clone(), Some(REPEAT_WINDOW * 5 / 4), Fate::Stored)
        );
        sleep(UNKNOWN_WINDOW - hour).await;
        assert_eq!(whole(&keys, "a", Fate::Stored).0, second);
        sleep(REPEAT_WINDOW).await;
        assert_eq!(whole(&keys, "a", Fate::Stored).1, None);

        // A success is no repeat of a call that failed while it ran.
        let (good, bad) = (begin(&keys, "c"), begin(&keys, "c"));
        let third = bad.key.clone();
        bad.end(Fate::Unknown);
        sleep(PAUSE).await;
        good.end(Fate::Stored);
        sleep(hour).await;
        assert_eq!(whole(&keys, "c", Fate::Stored).0, third);
        sleep(REPEAT_WINDOW).await;
        assert_ne!(whole(&keys, "c", Fate::Stored).0, third);
    }

    #[tokio::test(start_paused = true)]
    async fn a_key_goes_early_only_when_nothing_can_be_stored() {
        use Fate::{Absent, Stored, Unknown};
        let keys = Mutex::default();
        let begin = || begin(&keys, "a");

        // Refused, and nothing else: the next one is a new message.
        let (refused, _, known) = whole(&keys, "a", Absent);
        assert_eq!(known, Absent);
        let turn = begin();
        assert_ne!(turn.key, refused);
        assert_eq!(turn.since, None);

        // Refused beside one that is under way.
        let first = turn.key.clone();
        assert_eq!(whole(&keys, "a", Absent).2, Unknown);
        let other = begin();
        assert_eq!(other.key, first);
        // Longer than any window, and nothing has ended well.
        sleep(UNKNOWN_WINDOW * 2).await;
        assert_eq!(begin().key, first);
        drop(other);
        assert_eq!(turn.end(Absent), Unknown, "one was dropped");
        assert_eq!(whole(&keys, "a", Stored), {
            (first.clone(), Some(UNKNOWN_WINDOW * 2), Stored)
        });
        // And refused after the success.
        assert_eq!(whole(&keys, "a", Absent).2, Stored);
        assert_eq!(begin().key, first);

        // All that are under way are refused: only the last one ends it.
        let pair = [(); 2].map(|()| super::tests::begin(&keys, "b"));
        let key = pair[0].key.clone();
        assert_eq!(pair.map(|turn| turn.end(Absent)), [Unknown, Absent]);
        assert_ne!(whole(&keys, "b", Absent).0, key);
        assert!(!locked(&keys).0.contains_key("b"));
    }

    #[test]
    fn what_a_try_says_about_the_message() {
        let answer = |code: u16| {
            Ok(Answer {
                status: StatusCode::from_u16(code).unwrap(),
                headers: Default::default(),
                body: Bytes::new(),
            })
        };
        for code in [400, 401, 403, 404, 409, 413, 429, 507] {
            assert_eq!(Fate::of(&answer(code)), Fate::Absent, "{code}");
        }
        for code in [302, 408, 500, 502, 503, 504] {
            assert_eq!(Fate::of(&answer(code)), Fate::Unknown, "{code}");
        }
        for code in [200, 201] {
            assert_eq!(Fate::of(&answer(code)), Fate::Stored, "{code}");
        }
        let failure = |f: fn(String) -> Failure| Fate::of(&Err(f(String::new())));
        assert_eq!(failure(Failure::NotSent), Fate::Absent);
        assert_eq!(failure(Failure::NoAnswer), Fate::Unknown);
    }

    #[test]
    fn errors_are_the_words_of_the_server() {
        let answer = |body: &'static str| Answer {
            status: StatusCode::BAD_GATEWAY,
            headers: Default::default(),
            body: body.into(),
        };
        assert_eq!(refusal(&answer(r#"{"error":"busy"}"#)), "HTTP 502: busy");
        assert_eq!(
            refusal(&answer("<html>")),
            "HTTP 502, and the answer is not one of WireRoost"
        );
    }
}
