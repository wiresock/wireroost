// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! The bridge over its standard input and output against a stand-in for the
//! server, on every system. `server.rs` has the tests with a real server.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::PrivateKeyDer;

use common::stub::{Act, Seen, Stub, about, error, text, version};
use common::{Bridge, Home, Reply, names, new_token};

/// What a server of 0.3.3 can do.
const NEEDED: &str =
    "agents chats history idempotency inbox read-new requests search send status text-format";

const SHA256_OF_ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

/// A home with the profile `win/builder` for a stand-in.
fn home_for(stub: &Stub) -> (Home, String) {
    let (home, token) = (Home::new(), new_token());
    home.profile("win/builder", &stub.url, &token);
    (home, token)
}

fn echo(seen: &Seen) -> Act {
    text(format!("{}\n", seen.line))
}

#[test]
fn clients_of_both_kinds_are_served() {
    let stub = Stub::of_this_version(echo);
    let (home, _) = home_for(&stub);

    let mut old = Bridge::start(home.command(&["--profile", "win/builder"]));
    let hello = old.initialize();
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18", "{hello}");
    let instructions = hello["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("Your name there is win/builder."));
    assert!(instructions.len() < 2048, "a client may cut more off");
    let tools = old.request("tools/list", json!({}))["result"]["tools"].clone();
    let listed: Vec<_> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        listed,
        [
            "inbox",
            "read_new",
            "ack",
            "send",
            "history",
            "get_message",
            "search",
            "requests",
            "agents",
            "set_status",
            "chats",
            "attach",
            "attachments",
            "download"
        ]
    );
    assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);
    assert_eq!(tools[3]["annotations"]["destructiveHint"], false);
    assert_eq!(
        old.tool("agents", json!({})).ok(),
        "GET /agents?format=text"
    );

    // Since the revision of July 2026 there is no handshake: a request says
    // itself what it speaks.
    let meta = modern();
    let mut new = Bridge::start(home.command(&["--profile=win/builder"]));
    let found = new.request("server/discover", json!({ "_meta": meta }));
    let versions = found["result"]["supportedVersions"].as_array();
    assert!(versions.unwrap().contains(&json!("2026-07-28")), "{found}");
    let again = new.request("tools/list", json!({ "_meta": meta }));
    assert_eq!(again["result"]["tools"], tools);
    assert_eq!(again["result"]["resultType"], "complete");
    let called = new.request(
        "tools/call",
        json!({"name": "agents", "arguments": {}, "_meta": meta}),
    );
    assert_eq!(
        called["result"]["content"][0]["text"],
        "GET /agents?format=text"
    );

    // A client that closes the pipe ends the bridge, and there is nothing to say.
    for bridge in [old, new] {
        let (status, errors) = bridge.end();
        assert_eq!((status.code(), errors.as_str()), (Some(0), ""));
    }
}

#[test]
fn a_tool_is_one_call() {
    let stub = Stub::of_this_version(echo);
    let (home, token) = home_for(&stub);
    std::fs::write(home.0.join("a b.log"), b"\0\xfflog").unwrap();
    let mut bridge = home.bridge("win/builder");
    for (tool, args, line) in [
        ("inbox", json!({}), "GET /inbox?format=text"),
        (
            "inbox",
            json!({"to_me": true, "wait": 1}),
            "GET /inbox?format=text&to_me=true&wait=1",
        ),
        (
            "read_new",
            json!({"chat": "lab"}),
            "GET /c/lab/new?format=text&max_bytes=32768",
        ),
        (
            "read_new",
            json!({"chat": "lab", "wait": 2, "limit": 5}),
            "GET /c/lab/new?format=text&max_bytes=32768&limit=5&wait=2",
        ),
        (
            "ack",
            json!({"chat": "lab", "id": 7}),
            "POST /c/lab/ack?format=text&id=7",
        ),
        (
            "history",
            json!({"chat": "lab"}),
            "GET /c/lab?format=text&max_bytes=32768",
        ),
        (
            "history",
            json!({"chat": "lab", "before": 9, "limit": 1}),
            "GET /c/lab?format=text&max_bytes=32768&before=9&limit=1",
        ),
        (
            "get_message",
            json!({"chat": "lab", "id": 7}),
            "GET /c/lab/messages/7?format=text",
        ),
        (
            "search",
            json!({"q": "a&b=ж", "from": "win/builder", "type": "result", "before": 3}),
            "GET /search?format=text&q=a%26b%3D%D0%B6&from=win%2Fbuilder&type=result&before=3",
        ),
        (
            "requests",
            json!({"to": "lab/tester"}),
            "GET /requests?to=lab%2Ftester",
        ),
        ("agents", json!({}), "GET /agents?format=text"),
        (
            "chats",
            json!({"limit": 1000}),
            "GET /chats?format=text&limit=1000",
        ),
        (
            "attachments",
            json!({"chat": "lab", "before": 4}),
            "GET /c/lab/attachments?format=text&before=4",
        ),
    ] {
        assert_eq!(bridge.tool(tool, args).ok(), line);
        let seen = stub.last();
        assert_eq!(seen.header("authorization"), format!("Bearer {token}"));
        assert!(seen.header("user-agent").starts_with("wireroost-mcp/"));
        assert_eq!(format!("http://{}", seen.header("host")), stub.url);
        assert_eq!(seen.body, b"", "{tool}");
    }

    let reply = bridge.tool("set_status", json!({"state": "working", "text": "a build"}));
    assert_eq!(reply.ok(), "POST /status?format=text&state=working");
    assert_eq!(stub.last().body, b"a build");

    let reply = bridge.tool(
        "send",
        json!({"chat": "lab", "text": "Готово.\n", "to": "lab/tester", "type": "result", "reply_to": 5, "ack": "6"}),
    );
    assert_eq!(
        reply.ok(),
        "POST /c/lab?format=text&to=lab%2Ftester&type=result&reply_to=5&ack=6"
    );
    let seen = stub.last();
    assert_eq!(seen.body, "Готово.\n".as_bytes());
    assert_eq!(seen.header("content-type"), "text/plain; charset=utf-8");
    assert!(seen.header("idempotency-key").starts_with("mcp-"));

    // A relative path is one in the directory the bridge runs in.
    let reply = bridge.tool("attach", json!({"chat": "lab", "path": "a b.log"}));
    assert_eq!(
        reply.ok(),
        "POST /c/lab/attachments?format=text&name=a%20b.log&text_bytes=0"
    );
    assert_eq!(stub.last().body, b"\0\xfflog");
    let path = home.0.join("a b.log");
    let reply = bridge.tool(
        "attach",
        json!({"chat": "lab", "path": path, "name": "b", "text": "é", "to": "alice", "idempotency_key": "k 1"}),
    );
    assert_eq!(
        reply.ok(),
        "POST /c/lab/attachments?format=text&to=alice&name=b&text_bytes=2"
    );
    let seen = stub.last();
    assert_eq!(seen.body, [b"\xc3\xa9".as_slice(), b"\0\xfflog"].concat());
    assert_eq!(seen.header("content-type"), "application/octet-stream");
    assert_eq!(seen.header("idempotency-key"), "k 1");
}

#[test]
fn a_bad_call_does_not_reach_the_server() {
    let stub = Stub::of_this_version(echo);
    let (home, token) = home_for(&stub);
    std::fs::write(home.0.join("there"), b"x").unwrap();
    let mut bridge = home.bridge("win/builder");
    for (tool, args, part) in [
        ("read_new", json!({}), "chat: is required"),
        (
            "read_new",
            json!({"chat": "../status"}),
            "chat: a chat name has",
        ),
        (
            "read_new",
            json!({"chat": "lab", "wait": 51}),
            "wait: must be an integer from 0 to 50",
        ),
        (
            "inbox",
            json!({"wait": 120}),
            "wait: must be an integer from 0 to 50",
        ),
        (
            "history",
            json!({"chat": "lab", "after": 1, "before": 2}),
            "do not go together",
        ),
        ("ack", json!({"chat": "lab"}), "id: is required"),
        (
            "send",
            json!({"chat": "lab", "text": "a", "too": "lab/tester"}),
            "unknown argument \"too\"",
        ),
        (
            "send",
            json!({"chat": "lab", "text": "a", "to": ""}),
            "to: must not be empty",
        ),
        (
            "send",
            json!({"chat": "lab", "text": "a", "idempotency_key": "ж"}),
            "idempotency_key:",
        ),
        (
            "send",
            json!({"chat": "lab", "text": format!("my token is {token}")}),
            "holds the token of your profile",
        ),
        (
            "set_status",
            json!({"state": "idle", "text": token.as_str()}),
            "holds the token of your profile",
        ),
        (
            "attach",
            json!({"chat": "lab", "path": "none"}),
            "cannot read the file",
        ),
        (
            "attach",
            json!({"chat": "lab", "path": "."}),
            "is a directory",
        ),
        (
            "attach",
            json!({"chat": "lab", "path": home.profile_path("win/builder")}),
            "the file holds the token of your profile",
        ),
        (
            "download",
            json!({"chat": "lab", "id": 1}),
            "path: is required",
        ),
        (
            "download",
            json!({"chat": "lab", "id": 1, "path": "there"}),
            "already exists",
        ),
    ] {
        let reply = bridge.tool(tool, args);
        assert!(
            reply.err().contains(part),
            "{reply:?}\n  does not have: {part}"
        );
        assert!(!reply.err().contains(&token), "{reply:?}");
    }
    let unknown = bridge.request("tools/call", json!({"name": "delete", "arguments": {}}));
    assert_eq!(unknown["error"]["code"], -32602, "{unknown}");
    assert_eq!(stub.seen().len(), 0);
}

#[test]
fn cancelling_a_wait_ends_its_request() {
    let stub = Stub::of_this_version(|seen| {
        if seen.line.contains("wait=50") {
            Act::Hold
        } else {
            echo(seen)
        }
    });
    let (home, _) = home_for(&stub);
    let mut bridge = home.bridge("win/builder");
    let begun = Instant::now();
    let wait = bridge.ask_tool("read_new", json!({"chat": "lab", "wait": 50}));
    let other = bridge.ask_tool("inbox", json!({"wait": 50}));
    stub.until_seen(2);
    // A wait does not keep other calls.
    bridge.tool("agents", json!({})).ok();

    bridge.cancel(wait);
    stub.until_gone(1);
    // A client that cancelled a call is not to get an answer to it.
    assert_eq!(bridge.answer_within(wait, Duration::from_millis(300)), None);
    assert_eq!(bridge.answer_within(other, Duration::from_millis(1)), None);
    bridge.tool("agents", json!({})).ok();

    // And a client that ends leaves no request behind.
    let (status, errors) = bridge.end();
    stub.until_gone(2);
    assert_eq!((status.code(), errors.as_str()), (Some(0), ""));
    assert!(begun.elapsed() < Duration::from_secs(20));

    // A client without a handshake cancels the same way.
    let mut new = Bridge::start(home.command(&["--profile", "win/builder"]));
    let wait = new.ask(
        "tools/call",
        json!({"name": "inbox", "arguments": {"wait": 50}, "_meta": modern()}),
    );
    stub.until_seen(5);
    new.cancel(wait);
    stub.until_gone(3);
    assert_eq!(new.answer_within(wait, Duration::from_millis(300)), None);
}

#[test]
fn a_message_that_never_left_is_not_called_unknown() {
    // Answers once, the question for the version, and is gone.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (home, token) = (Home::new(), new_token());
    let address = listener.local_addr().unwrap();
    home.profile("alice", &format!("http://{address}"), &token);
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 4096]);
        let Act::Answer(_, _, body) = version() else {
            unreachable!()
        };
        write!(
            stream,
            "HTTP/1.1 200 X\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .unwrap();
        stream.write_all(&body).unwrap();
    });
    let mut bridge = home.bridge("alice");
    server.join().unwrap();
    let reply = bridge.tool("send", json!({"chat": "lab", "text": "Done."}));
    assert!(
        reply.err().contains("The message was not sent"),
        "{reply:?}"
    );
}

/// What a request carries since there is no handshake.
fn modern() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"}
    })
}

#[test]
fn a_client_gets_the_reason_why_there_is_no_bridge() {
    let (home, token) = (Home::new(), new_token());
    let start = |args: &[&str]| Bridge::start(home.command(args));
    let mut cases = vec![
        (start(&[]), "no profile is selected".to_owned(), None),
        (
            start(&["--profile", "bob"]),
            "there is no profile in ".into(),
            None,
        ),
    ];
    type Server = fn(&Seen) -> Act;
    let servers: [(Server, &str); 5] = [
        (|_| text("<html>"), "is not a WireRoost server"),
        (|_| about("Other", "1", "send"), "is not a WireRoost server"),
        (
            |_| error(404, "no such call"),
            "a version from before 0.2.0",
        ),
        (
            |_| {
                about(
                    "WireRoost",
                    "0.2.9",
                    "agents chats history idempotency inbox read-new send status",
                )
            },
            "is WireRoost 0.2.9, which does not work with wireroost-mcp",
        ),
        (
            // As a server that would quote the token.
            |seen| {
                error(
                    401,
                    &format!("the token does not match: {}", seen.header("authorization")),
                )
            },
            "HTTP 401: the token does not match: Bearer [token removed]",
        ),
    ];
    for (i, (act, part)) in servers.into_iter().enumerate() {
        let stub = Stub::start(act);
        let name = format!("a{i}");
        home.profile(&name, &stub.url, &token);
        cases.push((start(&["--profile", &name]), part.into(), Some(stub)));
    }
    for (mut bridge, part, _stub) in cases {
        let answer = bridge.initialize();
        let message = answer["error"]["message"].as_str().unwrap_or("");
        assert!(message.contains(&part), "{answer}\n  does not have: {part}");
        let (status, errors) = bridge.end();
        assert_eq!(status.code(), Some(1));
        assert_eq!(errors.trim_end(), format!("wireroost-mcp: {message}"));
        assert!(!errors.contains(&token));
    }

    // The same for a client without a handshake, and --check says it as well.
    let mut new = start(&["--profile", "bob"]);
    let meta = modern();
    for method in ["server/discover", "tools/list"] {
        let answer = new.request(method, json!({ "_meta": meta }));
        let message = answer["error"]["message"].as_str().unwrap();
        assert!(message.contains("there is no profile in "), "{answer}");
    }
    let (status, errors) = start(&["--profile", "bob", "--check"]).wait();
    assert_eq!(status.code(), Some(1));
    assert!(errors.contains("there is no profile in "), "{errors}");
}

#[test]
fn the_server_may_come_later() {
    let busy = Arc::new(AtomicUsize::new(0));
    let asked = busy.clone();
    let stub = Stub::start(move |seen| {
        match (seen.line.as_str(), asked.fetch_add(1, Ordering::SeqCst)) {
            ("GET /version", 0 | 1) => Act::Hang,
            ("GET /version", 2) => Act::Answer(502, vec![], b"<h1>Bad gateway".to_vec()),
            ("GET /version", _) => about(
                "WireRoost",
                "0.3.3",
                "agents chats history idempotency inbox read-new requests search send status text-format",
            ),
            _ => echo(seen),
        }
    });
    let (home, _) = home_for(&stub);
    // No answer at the start: the tools are there all the same.
    let mut bridge = home.bridge("win/builder");
    for part in [
        "broke before the answer was there",
        "HTTP 502, and the answer is not one of WireRoost",
    ] {
        let reply = bridge.tool("agents", json!({}));
        assert!(reply.err().contains(part), "{reply:?}");
    }
    bridge.tool("agents", json!({})).ok();
    assert_eq!(busy.load(Ordering::SeqCst), 5);
    bridge.tool("agents", json!({})).ok();
    assert_eq!(
        busy.load(Ordering::SeqCst),
        6,
        "the version is asked for once"
    );
    // A server from before attachments does all but the files.
    let reply = bridge.tool("attachments", json!({"chat": "lab"}));
    assert!(
        reply
            .err()
            .contains("is WireRoost 0.3.3, which has no attachments"),
        "{reply:?}"
    );
}

#[test]
fn a_repeated_send_keeps_its_key() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let stub = Stub::of_this_version(move |_| match count.fetch_add(1, Ordering::SeqCst) {
        // The first call: three tries, and nobody knows what became of them.
        0 => Act::Hang,
        1 => Act::Answer(503, vec![], b"{\"error\":\"busy\"}".to_vec()),
        2 => Act::Hang,
        // Its repeat: the server had it.
        3 => text("Already sent as #5 in lab."),
        // Refused, then a new try, which is stored; then a repeat of that one.
        4 => error(400, "no participant 'bob'"),
        5 => Act::Answer(201, vec![], b"Sent #6 in lab.".to_vec()),
        6 => text("Already sent as #6 in lab."),
        _ => Act::Answer(201, vec![], b"Sent #7 in lab.".to_vec()),
    });
    let (home, _) = home_for(&stub);
    let mut bridge = home.bridge("win/builder");
    let message = json!({"chat": "lab", "text": "Done.", "to": "alice"});

    let reply = bridge.tool("send", message.clone());
    assert!(
        reply.err().contains("broke before the answer was there"),
        "{reply:?}"
    );
    assert!(
        reply
            .err()
            .contains("not known whether the message was stored"),
        "{reply:?}"
    );
    let reply = bridge.tool("send", message.clone());
    assert_eq!(reply.ok(), "Already sent as #5 in lab.");
    assert!(reply.note().contains("counts as a repeat"), "{reply:?}");

    let message = json!({"chat": "lab", "text": "Done.", "to": "bob"});
    assert_eq!(
        bridge.tool("send", message.clone()).err(),
        "HTTP 400: no participant 'bob'"
    );
    let reply = bridge.tool("send", message.clone());
    assert_eq!((reply.ok(), reply.note()), ("Sent #6 in lab.", ""));
    assert!(
        bridge
            .tool("send", message.clone())
            .note()
            .contains("idempotency_key")
    );
    let mut again = message;
    again["idempotency_key"] = json!("on purpose");
    let reply = bridge.tool("send", again);
    assert_eq!((reply.ok(), reply.note()), ("Sent #7 in lab.", ""));

    let keys: Vec<_> = stub
        .seen()
        .iter()
        .map(|seen| seen.header("idempotency-key").to_owned())
        .collect();
    assert!(keys[..4].iter().all(|key| *key == keys[0]), "{keys:?}");
    assert!(
        keys[4] != keys[0] && keys[5] != keys[4] && keys[6] == keys[5],
        "{keys:?}"
    );
    assert_eq!(keys[7], "on purpose");
}

/// What a server does with a send, besides noting its key.
#[derive(Clone, Copy)]
enum Store {
    /// Stores the message, or finds the one it has under this key.
    Well,
    /// The same, and something on the way back loses the answer.
    Unseen(u16),
    /// The same, and the answer does not come.
    Silent,
    /// Stores nothing.
    Refuse(u16),
}

/// A stand-in that keeps one message per key, as the server does, and takes
/// the sends the way `script` says; after its end all goes well. Also gives
/// the keys it has.
fn keeper(script: Vec<Store>) -> (Stub, Arc<Mutex<Vec<String>>>) {
    let kept = Arc::new(Mutex::new(Vec::<String>::new()));
    let (shared, calls) = (kept.clone(), AtomicUsize::new(0));
    let stub = Stub::of_this_version(move |seen| {
        let call = calls.fetch_add(1, Ordering::SeqCst);
        let how = script.get(call).copied().unwrap_or(Store::Well);
        if let Store::Refuse(status) = how {
            return error(status, "not now");
        }
        let key = seen.header("idempotency-key").to_owned();
        let mut kept = shared.lock().unwrap();
        let known = kept.contains(&key);
        if !known {
            kept.push(key);
        }
        match how {
            Store::Unseen(status) => Act::Answer(status, vec![], b"<h1>Gateway".to_vec()),
            Store::Silent => Act::Hold,
            _ if known => text("Already sent."),
            _ => Act::Answer(201, vec![], b"Sent.".to_vec()),
        }
    });
    (stub, kept)
}

/// The bridge with such a stand-in, and a message to send with a tool.
struct Sending {
    stub: Stub,
    kept: Arc<Mutex<Vec<String>>>,
    _home: Home,
    bridge: Bridge,
    tool: &'static str,
    args: Value,
}

impl Sending {
    /// Runs `test` with `send` and with `attach`.
    fn with_both(script: &[Store], test: impl Fn(Sending)) {
        for tool in ["send", "attach"] {
            let (stub, kept) = keeper(script.to_vec());
            let (home, _) = home_for(&stub);
            let mut args = json!({"chat": "lab", "text": "Done."});
            if tool == "attach" {
                let path = home.0.join("build.log");
                std::fs::write(&path, b"abc").unwrap();
                args["path"] = json!(path);
            }
            let bridge = home.bridge("win/builder");
            test(Sending {
                stub,
                kept,
                _home: home,
                bridge,
                tool,
                args,
            });
        }
    }

    fn call(&mut self) -> Reply {
        self.bridge.tool(self.tool, self.args.clone())
    }

    /// A refused call, which also says what is known about the message.
    fn refused(&mut self, known: &str) {
        let reply = self.call();
        assert!(reply.err().starts_with("HTTP 429: not now"), "{reply:?}");
        assert!(reply.err().contains(known), "{reply:?}");
    }

    fn stored_once(&mut self) {
        assert_eq!(self.call().ok(), "Already sent.");
        assert_eq!(self.kept.lock().unwrap().len(), 1, "{}", self.tool);
    }
}

const UNKNOWN: &str = "not known whether the message was stored";

// A refusal says that this try stored nothing. It says nothing about the
// tries before it and beside it.

#[test]
fn a_refused_second_try_keeps_the_key_of_the_first() {
    use Store::{Refuse, Unseen};
    Sending::with_both(&[Unseen(503), Refuse(429), Refuse(429)], |mut sending| {
        // The two tries of one call, and then a repeat of the call.
        sending.refused(UNKNOWN);
        sending.refused(UNKNOWN);
        sending.stored_once();
    });
}

#[test]
fn a_refused_repeat_keeps_the_key_of_a_success() {
    use Store::{Refuse, Well};
    Sending::with_both(&[Well, Refuse(429)], |mut sending| {
        assert_eq!(sending.call().ok(), "Sent.");
        sending.refused("the server has the message already");
        sending.stored_once();
    });
}

#[test]
fn a_refused_call_keeps_the_key_of_one_under_way() {
    use Store::{Refuse, Silent};
    Sending::with_both(&[Silent, Refuse(429)], |mut sending| {
        let first = sending.bridge.ask_tool(sending.tool, sending.args.clone());
        sending.stub.until_seen(1);
        sending.refused(UNKNOWN);
        sending.stored_once();
        // Nor does the key go with the one that never got an answer.
        sending.bridge.cancel(first);
        sending.stub.until_gone(1);
        sending.stored_once();
    });
}

#[test]
fn a_call_that_was_only_refused_leaves_nothing() {
    use Store::Refuse;
    Sending::with_both(&[Refuse(429)], |mut sending| {
        assert_eq!(sending.call().err(), "HTTP 429: not now");
        let reply = sending.call();
        assert_eq!((reply.ok(), reply.note()), ("Sent.", ""));
        let seen = sending.stub.seen();
        let key = |i: usize| seen[i].header("idempotency-key");
        assert_ne!(key(0), key(1));
    });
}

#[test]
fn a_cancelled_send_is_repeated_with_its_key() {
    let first = AtomicUsize::new(0);
    let stub = Stub::of_this_version(move |_| match first.fetch_add(1, Ordering::SeqCst) {
        0 => Act::Hold,
        _ => text("Already sent as #5 in lab."),
    });
    let (home, _) = home_for(&stub);
    let mut bridge = home.bridge("win/builder");
    let message = json!({"chat": "lab", "text": "Done."});
    let call = bridge.ask_tool("send", message.clone());
    stub.until_seen(1);
    bridge.cancel(call);
    stub.until_gone(1);
    bridge.tool("send", message).ok();
    let seen = stub.seen();
    assert_eq!(
        seen[0].header("idempotency-key"),
        seen[1].header("idempotency-key")
    );
}

#[test]
fn a_page_of_new_messages_says_what_to_acknowledge() {
    let stub = Stub::of_this_version(|_| {
        let headers = vec![
            ("X-WireRoost-First-Id", "126".to_owned()),
            ("X-WireRoost-Last-Id", "126".to_owned()),
            ("X-WireRoost-Has-More", "true".to_owned()),
        ];
        let page = b"#126 from=alice type=message ts=T\n  Hello.\n";
        Act::Answer(200, headers, page.to_vec())
    });
    let (home, _) = home_for(&stub);
    let mut bridge = home.bridge("win/builder");
    let reply = bridge.tool("read_new", json!({"chat": "lab"}));
    assert_eq!(reply.ok(), "#126 from=alice type=message ts=T\n  Hello.");
    assert!(
        reply.note().contains("ack with chat=lab, id=126"),
        "{reply:?}"
    );
    assert_eq!(stub.seen().len(), 1, "nothing is acknowledged by itself");
}

#[test]
fn a_download_is_checked_and_replaces_nothing() {
    let stub = Stub::of_this_version(|seen| {
        let sha256 = ("X-WireRoost-Sha256", SHA256_OF_ABC.to_owned());
        let name = |name: &str| {
            let value = format!("attachment; filename=\"x\"; filename*=UTF-8''{name}");
            ("Content-Disposition", value)
        };
        let file = |headers| Act::Answer(200, headers, b"abc".to_vec());
        match seen.line.rsplit('/').next().unwrap() {
            "1" => file(vec![sha256, name("build%201.log")]),
            "2" => file(vec![sha256, name("..%2F..%2Fevil")]),
            "3" => file(vec![name("a")]),
            "4" => Act::Answer(200, vec![sha256, name("a")], b"abd".to_vec()),
            // Cut off in the middle.
            "5" => Act::Answer(
                200,
                vec![("Content-Length", "9".into()), sha256],
                b"abc".to_vec(),
            ),
            _ => error(410, "the file is no longer on the server"),
        }
    });
    let (home, _) = home_for(&stub);
    let dir = home.0.join("files");
    std::fs::create_dir(&dir).unwrap();
    let mut bridge = home.bridge("win/builder");
    let mut download = |id: u64, path: &std::path::Path| {
        bridge.tool("download", json!({"chat": "lab", "id": id, "path": path}))
    };

    let saved = dir.join("build 1.log");
    let reply = download(1, &dir);
    assert_eq!(
        reply.ok(),
        format!(
            "Saved attachment 1 as {}: 3 bytes, sha256={SHA256_OF_ABC} verified.",
            saved.display()
        )
    );
    assert_eq!(std::fs::read(&saved).unwrap(), b"abc");
    download(1, &dir.join("other")).ok();
    download(2, &dir).ok();
    std::fs::write(&saved, b"mine").unwrap();
    for (id, path, part) in [
        (1, &dir, "already exists"),
        (1, &saved, "already exists"),
        (3, &dir, "has no SHA-256"),
        (4, &dir, "came damaged"),
        (6, &dir, "HTTP 410: the file is no longer on the server"),
        (1, &dir.join("none").join("a"), "cannot create a file in"),
    ] {
        let reply = download(id, path);
        assert!(
            reply.err().contains(part),
            "{reply:?}\n  does not have: {part}"
        );
    }
    let reply = download(5, &dir);
    assert!(
        reply.err().contains("broke before the answer was there"),
        "{reply:?}"
    );
    assert_eq!(std::fs::read(&saved).unwrap(), b"mine");
    assert_eq!(names(&dir), ["attachment-2", "build 1.log", "other"]);
}

#[test]
fn the_token_is_taken_out_of_every_text() {
    let stub = Stub::of_this_version(|seen| {
        let token = seen.header("authorization").to_owned();
        if seen.line.contains("/agents") {
            error(500, &token)
        } else {
            text(format!("  {token}"))
        }
    });
    let (home, token) = home_for(&stub);
    let mut bridge = home.bridge("win/builder");
    assert_eq!(
        bridge.tool("chats", json!({})).ok(),
        "  Bearer [token removed]"
    );
    assert_eq!(
        bridge.tool("agents", json!({})).err(),
        "HTTP 500: Bearer [token removed]"
    );
    let (_, errors) = bridge.end();
    assert!(!errors.contains(&token), "{errors}");
}

/// Every way out of the process that is no result of a tool.
#[test]
fn the_token_is_in_nothing_the_bridge_says_about_itself() {
    let (home, token) = (Home::new(), new_token());
    let run = |command: &mut std::process::Command| {
        let out = command.stdin(Stdio::null()).output().unwrap();
        let text = [out.stdout, out.stderr].concat();
        (out.status.code().unwrap(), String::from_utf8(text).unwrap())
    };
    let clean = |text: &str, part: &str| {
        assert!(!text.contains(&token), "{text}");
        assert!(text.contains(part), "{text}\n  does not have: {part}");
    };

    // A server that gives the token as its version.
    let quoted = token.clone();
    let stub = Stub::start(move |_| about("WireRoost", &quoted, NEEDED));
    home.profile("alice", &stub.url, &token);
    let (code, text) = run(&mut home.command(&["--profile", "alice", "--check"]));
    assert_eq!(code, 0);
    clean(&text, "OK: WireRoost [token removed] at http://");
    let old = token.clone();
    let stub = Stub::start(move |_| about("WireRoost", &old, "send"));
    home.profile("old", &stub.url, &token);

    // Files with the token in their name: certificates, and profiles that
    // are refused, among them some the token can hardly be read from.
    let missing = home.0.join(format!("{token}.crt"));
    let path = home.profile("bob", "https://localhost:1", &token);
    let line = format!("cacert = {}\n", Value::from(missing.to_str().unwrap()));
    std::fs::write(&path, std::fs::read_to_string(&path).unwrap() + &line).unwrap();
    let good = format!("# wireroost-url: http://h\nheader = \"Authorization: Bearer {token}\"\n");
    let utf16: Vec<u8> = good.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let bad = [
        (
            format!("{good}proxy = p\n").into_bytes(),
            "does not know this option",
        ),
        (
            good.replace("Bearer ", "Bearer").into_bytes(),
            "must be Bearer",
        ),
        (format!("{good}{good}").into_bytes(), "more than one token"),
        (utf16, "zero byte"),
        ([good.as_bytes(), b"\xff"].concat(), "not text in UTF-8"),
    ];
    let mut cases = vec![
        (vec!["--profile", "old"], None, "which does not work with"),
        (
            vec!["--profile", "bob"],
            None,
            "cannot use the certificates in",
        ),
        // The token where the name belongs.
        (vec!["--profile", &token], None, "there is no profile"),
        (vec![], Some(missing), "cannot read the profile"),
    ];
    for (i, (bytes, part)) in bad.into_iter().enumerate() {
        let path = home.0.join(format!("{i}-{token}.curl"));
        std::fs::write(&path, bytes).unwrap();
        cases.push((vec![], Some(path), part));
    }
    for (args, file, part) in cases {
        let command = |args: &[&str]| {
            let mut command = home.command(args);
            if let Some(file) = &file {
                command.env("WIREROOST_CURL_CONFIG", file);
            }
            command
        };
        let (code, text) = run(&mut command(&[&args[..], &["--check"]].concat()));
        assert_eq!(code, 1);
        clean(&text, part);
        for method in ["initialize", "server/discover", "tools/list"] {
            let mut bridge = Bridge::start(command(&args));
            let answer = match method {
                "initialize" => bridge.initialize(),
                _ => bridge.request(method, json!({ "_meta": modern() })),
            };
            clean(&answer.to_string(), part);
            let (_, errors) = bridge.end();
            clean(&errors, part);
        }
    }
}

/// Too short to be hidden: it would be found in any word, and the holes would
/// show what it is.
#[test]
fn a_short_token_is_refused() {
    let stub = Stub::of_this_version(echo);
    let home = Home::new();
    for (token, good) in [
        ("removed", false),
        ("roost-lab-7", false),
        ("roost-lab-07", true),
    ] {
        home.profile("alice", &stub.url, token);
        let out = home
            .command(&["--profile", "alice", "--check"])
            .output()
            .unwrap();
        let errors = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.success(), good, "{errors}");
        if !good {
            assert!(errors.contains("shorter than 12 characters"), "{errors}");
            assert!(errors.contains("--profile"), "{errors}");
            assert!(!errors.contains(token), "{errors}");
        }
    }
    assert_eq!(stub.seen().len(), 0);

    // Not even as a part of the path.
    let path = home.0.join("roost-7.curl");
    std::fs::write(
        &path,
        "# wireroost-url: http://h\nheader = \"Authorization: Bearer roost-7\"\n",
    )
    .unwrap();
    let mut command = home.command(&["--check"]);
    command.env("WIREROOST_CURL_CONFIG", &path);
    let (_, errors) = Bridge::start(command).wait();
    assert!(errors.contains("shorter than 12 characters"), "{errors}");
    assert!(!errors.contains("roost-7"), "{errors}");
}

/// A token that was made by hand can be anything a profile, a name or a
/// number can be.
#[test]
fn a_token_made_by_hand_is_in_no_error_about_a_profile() {
    let home = Home::new();
    for token in [
        "prefixbearerx",
        "bearerbearer",
        "x-authorization",
        "lab-token-made-by-hand",
        "123456789012",
        "a\\\"b=c:d/e+f12=",
    ] {
        let escaped = token.replace('\\', "\\\\").replace('"', "\\\"");
        let good =
            format!("# wireroost-url: http://h\nheader = \"Authorization: Bearer {escaped}\"\n");
        let utf16 =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let mut files = vec![
            format!("{token}\n{good}").into_bytes(),
            format!("--{token}\n{good}").into_bytes(),
            format!("{good}{token} = 1\n").into_bytes(),
            format!("{token}\n").into_bytes(),
            format!("# {token}\nproxy = p\n").into_bytes(),
            format!("header = \"{escaped}: Bearer {escaped}\"\n{good}{good}").into_bytes(),
            format!("header = {token}\n{good}").into_bytes(),
            good.replace("Bearer ", "Bearer").into_bytes(),
            good.replace("Bearer ", "Basic ").into_bytes(),
            good.replace("Authorization: Bearer ", "").into_bytes(),
            good.replace("http://h", "h").into_bytes(),
            good.replace("http://h", &format!("http://h/{token}"))
                .into_bytes(),
            utf16(&good),
            utf16(&format!("{token}\n")),
            [good.as_bytes(), b"\xff"].concat(),
        ];
        // And a file that is not there, whose name is all there is.
        files.push(Vec::new());
        for (i, bytes) in files.iter().enumerate() {
            // Where the name of a file can have it.
            let name = if token.contains(['/', '"']) {
                "hand"
            } else {
                token
            };
            let path = home.0.join(format!("{i}-{name}.curl"));
            if !bytes.is_empty() {
                std::fs::write(&path, bytes).unwrap();
            }
            let mut command = home.command(&["--check"]);
            let out = command
                .env("WIREROOST_CURL_CONFIG", &path)
                .output()
                .unwrap();
            let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
            assert_eq!(out.status.code(), Some(1), "{token} {i}: {text}");
            assert!(!text.contains(token), "{token} {i}: {text}");
            assert!(text.contains("profile"), "{token} {i}: {text}");
        }
        // Nor does it quote the client, whose token is as unknown then.
        let mut bridge = Bridge::start(home.command(&["--profile", "bob"]));
        for (method, params) in [
            (token, json!({"_meta": modern()})),
            ("tools/call", json!({"_meta": modern(), "name": token})),
            ("resources/read", json!({"_meta": modern(), "uri": token})),
            ("prompts/get", json!({"_meta": modern(), "name": token})),
        ] {
            let answer = bridge.request(method, params);
            assert!(answer["error"].is_object(), "{answer}");
            let message = &answer["error"];
            assert!(
                !message.to_string().contains(&json!(token).to_string()[1..]),
                "{answer}"
            );
        }
        let out = home.command(&["--profile", token]).output().unwrap();
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert!(!text.contains(token), "{text}");
    }
}

/// A token of digits is a number as well, and an ID goes into the address of
/// a request, which a server or a proxy writes to its log.
#[test]
fn a_token_that_is_a_number_goes_nowhere() {
    let stub = Stub::of_this_version(echo);
    let home = Home::new();
    let token = "123456789012";
    home.profile("alice", &stub.url, token);
    let mut bridge = home.bridge("alice");
    let number: u64 = token.parse().unwrap();
    for value in [
        json!(number),
        json!(number as f64),
        json!(-(number as i64)),
        json!(token),
        json!(format!("00{token}")),
        json!([number]),
        json!({"a": [{"b": number}]}),
        json!({ token: 1 }),
    ] {
        for (tool, name, mut args) in [
            ("get_message", "id", json!({"chat": "lab"})),
            ("ack", "id", json!({"chat": "lab"})),
            ("download", "id", json!({"chat": "lab", "path": "a"})),
            ("history", "after", json!({"chat": "lab"})),
            ("history", "before", json!({"chat": "lab"})),
            ("search", "before", json!({"q": "a"})),
            ("requests", "before", json!({})),
            ("chats", "before", json!({})),
            ("attachments", "before", json!({"chat": "lab"})),
            ("send", "reply_to", json!({"chat": "lab", "text": "a"})),
            ("send", "ack", json!({"chat": "lab", "text": "a"})),
            ("attach", "ack", json!({"chat": "lab", "path": "a"})),
            ("inbox", "wait", json!({})),
        ] {
            args[name] = value.clone();
            let reply = bridge.tool(tool, args);
            assert!(
                reply.err().contains("holds the token of your profile"),
                "{tool} {value}: {reply:?}"
            );
            assert!(!reply.err().contains(token), "{reply:?}");
        }
    }
    assert_eq!(stub.seen().len(), 0);
    // The ID next to it is an ordinary one.
    let args = json!({"chat": "lab", "id": number + 1});
    bridge.tool("get_message", args).ok();

    // The ID of a request is the client's own, and comes back as it was: the
    // client knows the answer by it.
    bridge.write(&json!({"jsonrpc": "2.0", "id": number, "method": token}));
    let answer = bridge.answer(number);
    assert_eq!(answer["error"]["message"], "unknown method", "{answer}");
}

/// The address is in every request, and in the log of whatever passes it on.
#[test]
fn a_token_in_the_address_is_refused() {
    let stub = Stub::of_this_version(echo);
    let (home, token) = (Home::new(), new_token());
    let url = format!("{}/{token}", stub.url);
    home.profile("alice", &url, &token);
    home.profile("bob", &stub.url, &token);
    for (name, url) in [("alice", ""), ("bob", url.as_str())] {
        let mut command = home.command(&["--profile", name, "--check"]);
        let out = command.env("WIREROOST_URL", url).output().unwrap();
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert_eq!(out.status.code(), Some(1), "{text}");
        assert!(
            text.contains("the server address holds the token"),
            "{text}"
        );
        assert!(!text.contains(&token), "{text}");
    }
    assert_eq!(stub.requests(), 0);
}

/// The token from the side of the client: in no answer, and in no request.
#[test]
fn a_token_in_a_call_goes_nowhere() {
    let stub = Stub::of_this_version(echo);
    let (home, token) = home_for(&stub);
    let file = home.0.join(format!("{token}.log"));
    std::fs::write(&file, b"abc").unwrap();
    let mut bridge = home.bridge("win/builder");
    for (tool, args) in [
        ("send", json!({"chat": "lab", "text": "a", "to": &token})),
        (
            "send",
            json!({"chat": "lab", "text": "a", "idempotency_key": &token}),
        ),
        ("send", json!({"chat": &token, "text": "a"})),
        ("search", json!({"q": &token})),
        ("set_status", json!({"state": "idle", "text": &token})),
        ("attach", json!({"chat": "lab", "path": &file})),
        (
            "attach",
            json!({"chat": "lab", "path": &file, "name": "a.log"}),
        ),
        (
            "attach",
            json!({"chat": "lab", "path": home.profile_path("win/builder")}),
        ),
        ("agents", json!({ &token: 1 })),
        ("inbox", json!({"wait": &token})),
    ] {
        let reply = bridge.tool(tool, args);
        assert!(!reply.err().contains(&token), "{reply:?}");
    }
    for (method, params) in [
        (token.as_str(), json!({})),
        ("tools/call", json!({"name": &token, "arguments": {}})),
        ("tools/call", json!({"name": "agents", "arguments": &token})),
        ("tools/call", json!({"name": [&token]})),
        ("tools/list", json!({"cursor": [&token]})),
        ("resources/read", json!({"uri": &token})),
        ("prompts/get", json!({"name": &token})),
        ("logging/setLevel", json!({"level": &token})),
    ] {
        let answer = bridge.request(method, params);
        assert!(!answer.to_string().contains(&token), "{answer}");
    }
    assert_eq!(stub.seen().len(), 0);
    let (_, errors) = bridge.end();
    assert!(!errors.contains(&token), "{errors}");
}

#[test]
fn https_with_the_certificate_of_the_profile() {
    let signed = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    let key = PrivateKeyDer::try_from(signed.signing_key.serialize_der()).unwrap();
    let tls = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![signed.cert.der().clone()], key)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let stub = Stub::on(listener, Some(Arc::new(tls)), |seen| {
        match seen.line.as_str() {
            "GET /version" => version(),
            _ => echo(seen),
        }
    });
    assert!(stub.url.starts_with("https://"));
    let (home, token) = (Home::new(), new_token());
    let root = home.0.join("root 1.crt");
    std::fs::write(&root, signed.cert.pem()).unwrap();
    let trusting = home.profile("alice", &stub.url, &token);
    let mut text = std::fs::read_to_string(&trusting).unwrap();
    text.push_str(&format!(
        "cacert = {}\n",
        Value::from(root.to_str().unwrap())
    ));
    std::fs::write(&trusting, text).unwrap();
    home.bridge("alice").tool("agents", json!({})).ok();

    // Without the line the certificate is unknown, and the token stays here.
    home.profile("bob", &stub.url, &token);
    let before = stub.seen().len();
    let reply = home.bridge("bob").tool("agents", json!({}));
    assert!(reply.err().contains("secure connection"), "{reply:?}");
    assert_eq!(stub.seen().len(), before);
}

#[test]
fn the_command_line() {
    let stub = Stub::of_this_version(echo);
    let (home, _) = home_for(&stub);
    let run = |args: &[&str]| {
        let out = home.command(args).output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (
            out.status.code().unwrap(),
            text(out.stdout),
            text(out.stderr),
        )
    };
    let (code, out, _) = run(&["--version"]);
    assert_eq!(
        (code, out.trim_end()),
        (0, concat!("wireroost-mcp ", env!("CARGO_PKG_VERSION")))
    );
    let (code, out, _) = run(&["--help"]);
    assert!(code == 0 && out.contains("--profile NAME"), "{out}");
    let (code, out, errors) = run(&["--profile", "win/builder", "--check"]);
    assert_eq!((code, errors.as_str()), (0, ""));
    assert_eq!(
        out.trim_end(),
        format!("OK: WireRoost 0.4.0 at {}", stub.url)
    );
    for args in [&["--profile"][..], &["--token", "secret"], &["win/builder"]] {
        let (code, out, errors) = run(args);
        assert_eq!((code, out.as_str()), (1, ""));
        assert!(!errors.contains("secret") && !errors.is_empty(), "{errors}");
    }
}
