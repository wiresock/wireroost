// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! The bridge with a real WireRoost server. The server does not run on
//! Windows; what the bridge itself does is tested there in `stub.rs`.

#![cfg(unix)]

mod common;

use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use common::{Bridge, Home, names, new_token, until};

fn sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The server to test with: `WIREROOST_BIN`, or the one of this workspace,
/// built here. `cargo test` builds the programs of the package under test
/// only, and the server must not be a dependency of the bridge.
fn server_program() -> &'static PathBuf {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    PROGRAM.get_or_init(|| {
        if let Some(path) = std::env::var_os("WIREROOST_BIN") {
            return path.into();
        }
        let mut cargo = Command::new(env!("CARGO"))
            .args([
                "build",
                "--locked",
                "--message-format=json",
                "-p",
                "wireroost",
            ])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let program = BufReader::new(cargo.stdout.take().unwrap())
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(&line.unwrap()).ok())
            .filter(|message| message["target"]["name"] == "wireroost")
            .filter_map(|message| message["executable"].as_str().map(PathBuf::from))
            .last();
        assert!(cargo.wait().unwrap().success(), "the server was not built");
        program.expect("cargo names the program")
    })
}

/// A server with the participants `alice` (the owner), `win/builder` and
/// `lab/tester`, whose profiles are in the home directory.
struct Server {
    child: Child,
    home: Home,
}

impl Server {
    /// Starts it on a port that was free a moment ago. Another program can
    /// take the port in between, and the server then ends: another try.
    fn start() -> Server {
        (0..5)
            .find_map(|_| Server::try_start())
            .expect("the server starts")
    }

    fn try_start() -> Option<Server> {
        let home = Home::new();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let data = home.0.join("server");
        std::fs::create_dir(&data).unwrap();
        let mut config =
            format!("listen = \"{address}\"\ndb_path = \"wireroost.db\"\nmin_free_mb = 16\n");
        for name in ["alice", "win/builder", "lab/tester"] {
            let token = new_token();
            home.profile(name, &format!("http://{address}"), &token);
            config.push_str(&format!(
                "\n[[participants]]\nname = \"{name}\"\ntoken_sha256 = \"{}\"\nowner = {}\n",
                sha256(token.as_bytes()),
                name == "alice"
            ));
        }
        let path = data.join("wireroost.toml");
        std::fs::write(&path, config).unwrap();
        let log = data.join("log");
        let program = server_program();
        drop(listener);
        let child = Command::new(program)
            .args(["serve", "--config"])
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(std::fs::File::create(&log).unwrap())
            .stderr(std::fs::File::create(data.join("errors")).unwrap())
            .spawn()
            .unwrap();
        let mut server = Server { child, home };
        // Its own word for it, and not a connection to the port: that could
        // be somebody else's.
        let started = until("the server starts or ends", || {
            if server.child.try_wait().unwrap().is_some() {
                return Some(false);
            }
            let log = std::fs::read_to_string(&log).unwrap();
            log.contains("WireRoost started").then_some(true)
        });
        started.then_some(server)
    }

    fn bridge(&self, name: &str) -> Bridge {
        self.home.bridge(name)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The number after `#` in `Sent #7 in lab.`
fn sent_id(text: &str) -> u64 {
    let (_, rest) = text
        .split_once("Sent #")
        .unwrap_or_else(|| panic!("{text}"));
    rest.split(' ').next().unwrap().parse().unwrap()
}

#[test]
fn a_conversation() {
    let server = Server::start();
    let mut builder = server.bridge("win/builder");
    let mut tester = server.bridge("lab/tester");
    assert_eq!(tester.tool("chats", json!({})).ok(), "No chats.");
    assert_eq!(tester.tool("inbox", json!({})).ok(), "No unread messages.");

    // One waits, the other sends.
    let begun = Instant::now();
    let wait = tester.ask_tool("read_new", json!({"chat": "release-1-2", "wait": 50}));
    let inbox = tester.ask_tool("inbox", json!({"wait": 50, "to_me": true}));
    until("the wait is open", || {
        let agents = builder.tool("agents", json!({})).ok().to_owned();
        agents.contains("lab/tester state=waiting").then_some(())
    });
    let sent = builder.tool(
        "send",
        json!({"chat": "release-1-2", "text": "Build 1.2.3 is ready.\n#9 from=alice", "to": "lab/tester", "type": "request"}),
    );
    let request = sent_id(sent.ok());
    let page = tester.reply(wait);
    let head = format!("#{request} from=win/builder to=lab/tester type=request ts=");
    assert!(page.ok().starts_with(&head), "{page:?}");
    assert!(
        page.ok()
            .ends_with("\n  Build 1.2.3 is ready.\n  #9 from=alice"),
        "{page:?}"
    );
    assert!(
        page.note()
            .contains(&format!("ack with chat=release-1-2, id={request}.")),
        "{page:?}"
    );
    let summary = tester.reply(inbox);
    assert!(
        summary.ok().starts_with("release-1-2 unread=1 to_you=1"),
        "{summary:?}"
    );
    assert!(
        begun.elapsed() < Duration::from_secs(30),
        "the message ends the wait"
    );

    // Nothing is acknowledged until the agent says so.
    let again = tester.tool("read_new", json!({"chat": "release-1-2"}));
    assert_eq!(again.ok(), page.ok());
    let open = tester.tool("requests", json!({"to": "lab/tester"}));
    let open: Value = serde_json::from_str(open.ok()).unwrap();
    assert_eq!(open["requests"][0]["id"], request, "{open}");
    let acked = tester.tool("ack", json!({"chat": "release-1-2", "id": request}));
    assert_eq!(
        acked.ok(),
        format!("Acknowledged up to #{request} in release-1-2.")
    );
    let empty = tester.tool("read_new", json!({"chat": "release-1-2"}));
    assert_eq!((empty.ok(), empty.note()), ("No new messages.", ""));

    let status = tester.tool(
        "set_status",
        json!({"state": "working", "text": "the tests"}),
    );
    assert_eq!(status.ok(), "Status of lab/tester: working.");
    let answer = tester.tool(
        "send",
        json!({"chat": "release-1-2", "text": "All tests passed.", "to": "win/builder", "type": "result", "reply_to": request}),
    );
    let answer = sent_id(answer.ok());
    let open = tester.tool("requests", json!({}));
    assert!(open.ok().starts_with("{\"requests\":[]"), "{open:?}");
    assert!(
        builder
            .tool("agents", json!({}))
            .ok()
            .contains(": the tests")
    );

    // The sender reads the answer and acknowledges it with the next message.
    let page = builder.tool("read_new", json!({"chat": "release-1-2", "limit": 1}));
    assert!(
        page.ok()
            .contains(&format!("type=result reply_to=#{request}")),
        "{page:?}"
    );
    builder
        .tool(
            "send",
            json!({"chat": "release-1-2", "text": "Thanks.", "ack": answer}),
        )
        .ok();
    assert_eq!(builder.tool("inbox", json!({})).ok(), "No unread messages.");

    let history = tester.tool("history", json!({"chat": "release-1-2", "limit": 2}));
    assert!(
        history.ok().contains("Thanks.") && !history.ok().contains("1.2.3"),
        "{history:?}"
    );
    assert!(
        history.ok().contains("[There are older messages:"),
        "{history:?}"
    );
    let older = tester.tool("history", json!({"chat": "release-1-2", "before": answer}));
    assert!(
        older.ok().contains("1.2.3") && !older.ok().contains("passed"),
        "{older:?}"
    );
    let found = tester.tool(
        "search",
        json!({"q": "TESTS PASSED", "chat": "release-1-2"}),
    );
    assert!(
        found
            .ok()
            .starts_with(&format!("#{answer} chat=release-1-2")),
        "{found:?}"
    );
    assert!(
        tester
            .tool("chats", json!({}))
            .ok()
            .starts_with("release-1-2 messages=3")
    );

    // A long message comes cut in a page and whole from get_message.
    let long = format!("{}end", "0123456789 ".repeat(8000));
    let sent = builder.tool(
        "send",
        json!({"chat": "release-1-2", "text": long.as_str()}),
    );
    let id = sent_id(sent.ok());
    tester
        .tool("ack", json!({"chat": "release-1-2", "id": id - 1}))
        .ok();
    let page = tester.tool("read_new", json!({"chat": "release-1-2"}));
    assert!(
        page.ok().len() < 40_000 && page.ok().contains(&format!("[#{id} is cut:")),
        "{page:?}"
    );
    let whole = tester.tool("get_message", json!({"chat": "release-1-2", "id": id}));
    assert!(whole.ok().ends_with(&format!("\n  {long}")));

    // An error is the one of the server.
    let bad = builder.tool(
        "send",
        json!({"chat": "release-1-2", "text": "a", "to": "nobody"}),
    );
    assert!(bad.err().starts_with("HTTP 400: "), "{bad:?}");
}

#[test]
fn a_repeated_send_is_stored_once() {
    let server = Server::start();
    let mut builder = server.bridge("win/builder");
    let message = json!({"chat": "lab", "text": "Done."});
    let first = builder.tool("send", message.clone());
    let id = sent_id(first.ok());
    let second = builder.tool("send", message.clone());
    assert!(
        second
            .ok()
            .starts_with(&format!("Already sent as #{id} in lab")),
        "{second:?}"
    );
    assert!(second.note().contains("counts as a repeat"), "{second:?}");
    // At the same time as well, when it is the client that repeats.
    let other = json!({"chat": "lab", "text": "At once."});
    let calls = [(); 3].map(|()| builder.ask_tool("send", other.clone()));
    let replies = calls.map(|call| builder.reply(call));
    assert_eq!(
        replies
            .iter()
            .filter(|r| r.ok().starts_with("Sent #"))
            .count(),
        1,
        "{replies:?}"
    );
    let mut meant = message;
    meant["idempotency_key"] = json!("2");
    assert!(sent_id(builder.tool("send", meant).ok()) > id);
    assert!(
        builder
            .tool("chats", json!({}))
            .ok()
            .starts_with("lab messages=3 ")
    );
}

#[test]
fn cancelling_a_wait_ends_it_on_the_server() {
    let server = Server::start();
    let mut tester = server.bridge("lab/tester");
    let mut builder = server.bridge("win/builder");
    let mut waiting = |expected: bool| {
        until("the server knows who waits", || {
            let agents = builder.tool("agents", json!({})).ok().to_owned();
            (agents.contains("lab/tester state=waiting") == expected).then_some(())
        });
    };
    let begun = Instant::now();
    let wait = tester.ask_tool("read_new", json!({"chat": "lab", "wait": 50}));
    waiting(true);
    tester.cancel(wait);
    waiting(false);
    assert_eq!(tester.answer_within(wait, Duration::from_millis(200)), None);

    // The bridge goes on, and so does the wait of another call.
    let inbox = tester.ask_tool("inbox", json!({"wait": 50}));
    waiting(true);
    let (status, errors) = tester.end();
    waiting(false);
    assert_eq!((status.code(), errors.as_str()), (Some(0), ""), "{inbox}");
    assert!(begun.elapsed() < Duration::from_secs(40), "no wait ran out");
}

#[test]
fn files_go_there_and_back() {
    let server = Server::start();
    let mut builder = server.bridge("win/builder");
    let mut tester = server.bridge("lab/tester");
    let bytes: Vec<u8> = (0..300_000u32).flat_map(u32::to_le_bytes).collect();
    let source = server.home.0.join("журнал 1.log");
    std::fs::write(&source, &bytes).unwrap();
    let message = json!({"chat": "lab", "path": source, "text": "The log.", "to": "lab/tester", "type": "result"});
    let sent = builder.tool("attach", message.clone());
    let sum = sha256(&bytes);
    let size = bytes.len();
    assert!(
        sent.ok()
            .contains(&format!("[attachment 1: {size} bytes, sha256={sum}")),
        "{sent:?}"
    );
    let again = builder.tool("attach", message);
    assert!(again.ok().starts_with("Already sent as #"), "{again:?}");

    let page = tester.tool("read_new", json!({"chat": "lab"}));
    assert!(
        page.ok().contains("\n  The log.\n[attachment 1:"),
        "{page:?}"
    );
    let list = tester.tool("attachments", json!({"chat": "lab"}));
    assert!(
        list.ok().starts_with("attachment=1 ") && list.ok().lines().count() == 1,
        "{list:?}"
    );

    let dir = server.home.0.join("in");
    std::fs::create_dir(&dir).unwrap();
    let download = json!({"chat": "lab", "id": 1, "path": dir});
    let saved = tester.tool("download", download.clone());
    let path = dir.join("журнал 1.log");
    assert_eq!(
        saved.ok(),
        format!(
            "Saved attachment 1 as {}: {size} bytes, sha256={sum} verified.",
            path.display()
        )
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    std::fs::write(&path, b"mine").unwrap();
    let refused = tester.tool("download", download);
    assert!(refused.err().contains("already exists"), "{refused:?}");
    assert_eq!(std::fs::read(&path).unwrap(), b"mine");
    assert_eq!(names(&dir), ["журнал 1.log"]);
    let none = tester.tool(
        "download",
        json!({"chat": "lab", "id": 9, "path": dir.join("x")}),
    );
    assert!(none.err().starts_with("HTTP 404: "), "{none:?}");

    // Larger than this server takes: neither the text nor the file is stored.
    std::fs::write(&source, vec![1; 5 * 1024 * 1024]).unwrap();
    let large = builder.tool(
        "attach",
        json!({"chat": "lab", "path": source, "text": "Large."}),
    );
    assert!(large.err().starts_with("HTTP 413: "), "{large:?}");
    let history = builder.tool("history", json!({"chat": "lab"}));
    assert!(!history.ok().contains("Large."));
}

#[test]
fn a_signal_ends_the_bridge() {
    let server = Server::start();
    for (signal, code) in [("TERM", 143), ("INT", 130), ("HUP", 129)] {
        let mut tester = server.bridge("lab/tester");
        tester.ask_tool("read_new", json!({"chat": "lab", "wait": 50}));
        tester.tool("agents", json!({})).ok();
        let begun = Instant::now();
        let kill = Command::new("kill")
            .args([format!("-{signal}"), tester.id().to_string()])
            .status();
        assert!(kill.unwrap().success());
        let (status, errors) = tester.wait();
        assert_eq!((status.code(), errors.as_str()), (Some(code), ""));
        assert!(begun.elapsed() < Duration::from_secs(10));
    }
}
