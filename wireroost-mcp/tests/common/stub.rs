// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! A stand-in for the server: it notes every request and answers what the
//! test says. The WireRoost server does not run on Windows, and it does not
//! break an answer, which some tests need.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio_rustls::rustls::{ServerConfig, ServerConnection, StreamOwned};

use super::until;

/// A request as it came.
#[derive(Clone, Debug)]
pub struct Seen {
    /// `GET /path?query`
    pub line: String,
    /// The names in lowercase.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn header(&self, name: &str) -> &str {
        let mut all = self.headers.iter().filter(|(n, _)| n == name);
        let value = all.next().map_or("", |(_, value)| value.as_str());
        assert!(all.next().is_none(), "{name} came twice: {self:?}");
        value
    }
}

pub enum Act {
    /// The status, more headers, the body.
    Answer(u16, Vec<(&'static str, String)>, Vec<u8>),
    /// Closes the connection without an answer.
    Hang,
    /// Says nothing until the client closes the connection.
    Hold,
}

pub fn text(body: impl Into<String>) -> Act {
    Act::Answer(200, Vec::new(), body.into().into_bytes())
}

pub fn error(status: u16, error: &str) -> Act {
    let body = serde_json::json!({ "error": error }).to_string();
    Act::Answer(status, Vec::new(), body.into_bytes())
}

/// What a server of this version says about itself.
pub fn version() -> Act {
    about(
        "WireRoost",
        "0.4.0",
        "agents attachments chats history idempotency inbox read-new requests search send status text-format",
    )
}

pub fn about(product: &str, version: &str, capabilities: &str) -> Act {
    let capabilities: Vec<_> = capabilities.split(' ').collect();
    text(
        serde_json::json!({"product": product, "version": version, "capabilities": capabilities})
            .to_string(),
    )
}

#[derive(Default)]
struct Notes {
    seen: Vec<Seen>,
    /// How many clients closed a connection that was held.
    gone: usize,
}

pub struct Stub {
    pub url: String,
    notes: Arc<Mutex<Notes>>,
}

impl Stub {
    pub fn start(act: impl Fn(&Seen) -> Act + Send + Sync + 'static) -> Stub {
        Stub::on(TcpListener::bind("127.0.0.1:0").unwrap(), None, act)
    }

    /// `GET /version` is answered as a server of this version does.
    pub fn of_this_version(act: impl Fn(&Seen) -> Act + Send + Sync + 'static) -> Stub {
        Stub::start(move |seen| match seen.line.as_str() {
            "GET /version" => version(),
            _ => act(seen),
        })
    }

    pub fn on(
        listener: TcpListener,
        tls: Option<Arc<ServerConfig>>,
        act: impl Fn(&Seen) -> Act + Send + Sync + 'static,
    ) -> Stub {
        let address = listener.local_addr().unwrap();
        // A certificate needs a name.
        let host = if tls.is_some() {
            "https://localhost"
        } else {
            "http://127.0.0.1"
        };
        let notes = Arc::new(Mutex::new(Notes::default()));
        let (shared, act) = (notes.clone(), Arc::new(act));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                // On Windows the sockets are shut down before the process ends, and every
                // `accept` fails from then on: a thread for each of them would keep it from ending.
                let Ok(stream) = stream else { return };
                let (notes, act, tls) = (shared.clone(), act.clone(), tls.clone());
                std::thread::spawn(move || {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(60)))
                        .unwrap();
                    match tls {
                        None => serve(stream, &notes, &*act),
                        Some(tls) => {
                            let tls = ServerConnection::new(tls).unwrap();
                            serve(StreamOwned::new(tls, stream), &notes, &*act);
                        }
                    }
                });
            }
        });
        Stub {
            url: format!("{host}:{}", address.port()),
            notes,
        }
    }

    /// The requests so far but for the question for the version.
    pub fn seen(&self) -> Vec<Seen> {
        let notes = self.notes.lock().unwrap();
        let calls = notes.seen.iter().filter(|s| s.line != "GET /version");
        calls.cloned().collect()
    }

    /// How many requests came, with the question for the version.
    pub fn requests(&self) -> usize {
        self.notes.lock().unwrap().seen.len()
    }

    pub fn last(&self) -> Seen {
        self.seen().pop().expect("a request")
    }

    pub fn until_seen(&self, count: usize) {
        until("the server sees the request", || {
            (self.seen().len() >= count).then_some(())
        });
    }

    pub fn until_gone(&self, count: usize) {
        until("the connection is closed", || {
            (self.notes.lock().unwrap().gone >= count).then_some(())
        });
    }
}

fn serve(
    mut stream: impl Read + Write,
    notes: &Mutex<Notes>,
    act: &(impl Fn(&Seen) -> Act + ?Sized),
) {
    let Some(seen) = receive(&mut stream) else {
        return;
    };
    notes.lock().unwrap().seen.push(seen.clone());
    match act(&seen) {
        Act::Hang => {}
        Act::Hold => {
            let end = stream.read(&mut [0]);
            let closed = match &end {
                Ok(n) => *n == 0,
                Err(e) => !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
            };
            assert!(closed, "the client did not close the connection: {end:?}");
            notes.lock().unwrap().gone += 1;
        }
        Act::Answer(status, headers, body) => {
            let mut head = format!("HTTP/1.1 {status} X\r\n");
            // One of the test's own stands for an answer that is cut off.
            if !headers.iter().any(|(name, _)| *name == "Content-Length") {
                head.push_str(&format!("Content-Length: {}\r\n", body.len()));
            }
            for (name, value) in headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str("\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    }
}

fn receive(stream: &mut impl Read) -> Option<Seen> {
    let mut bytes = Vec::new();
    let mut part = [0; 4096];
    let (head, mut body) = loop {
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            let body = bytes.split_off(at + 4);
            break (String::from_utf8(bytes).unwrap(), body);
        }
        match stream.read(&mut part) {
            Ok(n) if n > 0 => bytes.extend(&part[..n]),
            _ => return None,
        }
    };
    let mut lines = head.trim_end().split("\r\n");
    let line = lines.next()?.strip_suffix(" HTTP/1.1")?.to_owned();
    let headers: Vec<_> = lines
        .map(|line| {
            let (name, value) = line.split_once(':').unwrap();
            (name.to_ascii_lowercase(), value.trim().to_owned())
        })
        .collect();
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .map_or(0, |(_, value)| value.parse().unwrap());
    while body.len() < length {
        match stream.read(&mut part) {
            Ok(n) if n > 0 => body.extend(&part[..n]),
            _ => return None,
        }
    }
    Some(Seen {
        line,
        headers,
        body,
    })
}
