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
        let (key, repeat) = match own_key {
            Some(key) => (key, None),
            None => {
                let call = crate::files::sha256(&[path.as_bytes(), b"\0", &body].concat());
                let (key, since) = self.keys().of(&call, Instant::now());
                (key, Some((call, since)))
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
        let (result, reached) = self.try_send(call).await;
        // A key stays when the message may be there, and goes when the server
        // has said that it is not.
        let outcome = match &result {
            Ok(answer) if answer.status.is_success() => Some(true),
            Ok(answer) if settled(answer.status) => Some(false),
            _ => None,
        };
        let since = repeat.and_then(|(call, since)| {
            if let Some(stored) = outcome {
                self.keys().settle(&call, stored, Instant::now());
            }
            since
        });
        match result {
            Ok(answer) if answer.status.is_success() => Ok(Sent {
                // 200: the server had the message already. 201: it is new.
                repeat_of: since.filter(|_| answer.status == StatusCode::OK),
                answer,
            }),
            Ok(answer) if outcome.is_some() => Err(refusal(&answer)),
            other => {
                let error = other.map_or_else(|e| e.to_string(), |answer| refusal(&answer));
                if !reached {
                    return Err(format!(
                        "{error}. The message was not sent: call the tool again later"
                    ));
                }
                Err(format!(
                    "{error}. It is not known whether the message was stored. Call the tool again with the same arguments: it repeats the message under the same key, and the server stores it once"
                ))
            }
        }
    }

    /// Tries a send again when the server was not reached or is busy, always
    /// with the same key and within the time of one call. Also tells whether
    /// the server may have seen any of the tries.
    async fn try_send(&self, call: Call) -> (Result<Answer, Failure>, bool) {
        let end = Instant::now() + call.limit;
        let mut tried = 0;
        let mut reached = false;
        loop {
            let limit = end.saturating_duration_since(Instant::now());
            let result = self
                .client
                .call(Call {
                    limit,
                    ..call.clone()
                })
                .await;
            tried += 1;
            reached |= !matches!(result, Err(Failure::NotSent(_)));
            let again = match &result {
                Ok(answer) => matches!(answer.status.as_u16(), 502..=504),
                Err(_) => true,
            };
            if !again || tried == TRIES || Instant::now() + PAUSE >= end {
                return (result, reached);
            }
            sleep(PAUSE).await;
        }
    }

    fn keys(&self) -> std::sync::MutexGuard<'_, Keys> {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A message that the server has.
pub struct Sent {
    pub answer: Answer,
    /// How long ago the same call was made, when the server had the message
    /// from that one.
    pub repeat_of: Option<Duration>,
}

/// Whether the server has said for certain that it did not store a message.
fn settled(status: StatusCode) -> bool {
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
#[derive(Default)]
struct Keys(HashMap<String, Key>);

struct Key {
    key: String,
    since: Instant,
    /// Since when it is known that the message was stored.
    stored: Option<Instant>,
}

impl Keys {
    /// The key for a call, and how long ago the same call was made before.
    fn of(&mut self, call: &str, now: Instant) -> (String, Option<Duration>) {
        self.0.retain(|_, k| match k.stored {
            Some(stored) => now.duration_since(stored) < REPEAT_WINDOW,
            None => now.duration_since(k.since) < UNKNOWN_WINDOW,
        });
        if let Some(k) = self.0.get(call) {
            return (k.key.clone(), Some(now.duration_since(k.since)));
        }
        let key = format!("mcp-{}", Uuid::new_v4().simple());
        self.0.insert(
            call.to_owned(),
            Key {
                key: key.clone(),
                since: now,
                stored: None,
            },
        );
        (key, None)
    }

    fn settle(&mut self, call: &str, stored: bool, now: Instant) {
        if !stored {
            self.0.remove(call);
        } else if let Some(k) = self.0.get_mut(call) {
            k.stored.get_or_insert(now);
        }
    }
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

    #[tokio::test(start_paused = true)]
    async fn a_repeated_call_gets_the_key_of_the_first() {
        let mut keys = Keys::default();
        let later = |k: &mut Keys, call: &str| k.of(call, Instant::now());
        let (first, since) = later(&mut keys, "a");
        assert_eq!(since, None);
        assert_ne!(later(&mut keys, "b").0, first);

        // Nobody knows what became of it: hours later it is still a repeat.
        sleep(Duration::from_secs(3600)).await;
        let (again, since) = later(&mut keys, "a");
        assert_eq!(
            (again, since),
            (first.clone(), Some(Duration::from_secs(3600)))
        );

        // Stored: a repeat for some minutes, counted from the first success.
        keys.settle("a", true, Instant::now());
        sleep(REPEAT_WINDOW / 2).await;
        assert_eq!(later(&mut keys, "a").0, first);
        keys.settle("a", true, Instant::now());
        sleep(REPEAT_WINDOW / 2).await;
        let (second, since) = later(&mut keys, "a");
        assert_ne!(second, first);
        assert_eq!(since, None);

        // Refused: the next one is a new try.
        keys.settle("a", false, Instant::now());
        assert_eq!(later(&mut keys, "a").1, None);
    }

    #[test]
    fn what_says_that_nothing_was_stored() {
        for code in [400, 401, 403, 404, 409, 413, 429, 507] {
            assert!(settled(StatusCode::from_u16(code).unwrap()), "{code}");
        }
        for code in [408, 500, 502, 503, 504] {
            assert!(!settled(StatusCode::from_u16(code).unwrap()), "{code}");
        }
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
