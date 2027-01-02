// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! What the tests share: a home directory with profiles, and the bridge as
//! an MCP client starts and drives it.

#![allow(dead_code, reason = "each test file uses its part")]

pub mod stub;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread::{JoinHandle, sleep};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use uuid::Uuid;

/// Long enough for a slow machine; no test waits for it when all is well.
pub const PATIENCE: Duration = Duration::from_secs(30);

pub fn new_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// Waits until `done` gives something.
pub fn until<T>(what: &str, mut done: impl FnMut() -> Option<T>) -> T {
    let begun = Instant::now();
    loop {
        if let Some(found) = done() {
            return found;
        }
        assert!(begun.elapsed() < PATIENCE, "in vain: {what}");
        sleep(Duration::from_millis(20));
    }
}

/// A home directory of its own, removed at the end.
pub struct Home(pub PathBuf);

impl Home {
    pub fn new() -> Home {
        let path = std::env::temp_dir().join(format!("wireroost-mcp-{}", Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        // macOS: the temporary directory is behind a link.
        Home(std::path::absolute(&path).unwrap())
    }

    /// Where the wrapper of this system looks for the profiles.
    pub fn profile_path(&self, name: &str) -> PathBuf {
        let dir = if cfg!(windows) {
            self.0.join("local").join("wireroost")
        } else {
            self.0.join(".config").join("wireroost")
        };
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(format!("{}.curl", name.replace('/', "_")))
    }

    /// Writes a profile as the setup command does.
    pub fn profile(&self, name: &str, url: &str, token: &str) -> PathBuf {
        let path = self.profile_path(name);
        let text = format!(
            "# wireroost-url: {url}\nheader = \"Authorization: Bearer {token}\"\nheader = \"Content-Type: text/plain; charset=utf-8\"\n"
        );
        std::fs::write(&path, text).unwrap();
        path
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_wireroost-mcp"));
        command
            .args(args)
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .env("USERPROFILE", &self.0)
            .env("LOCALAPPDATA", self.0.join("local"));
        for name in [
            "XDG_DATA_HOME",
            "WIREROOST_PROFILE",
            "WIREROOST_CURL_CONFIG",
            "WIREROOST_URL",
            "WIREROOST_TIMEOUT",
        ] {
            command.env_remove(name);
        }
        command
    }

    /// The bridge with a profile, after the handshake.
    pub fn bridge(&self, profile: &str) -> Bridge {
        let mut bridge = Bridge::start(self.command(&["--profile", profile]));
        let about = bridge.initialize();
        assert_eq!(
            about["result"]["serverInfo"]["name"], "wireroost-mcp",
            "{about}"
        );
        bridge
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What a tool answered.
#[derive(Debug)]
pub struct Reply {
    pub error: bool,
    /// The parts of the result: the text of the server and, when there is
    /// one, the note of the bridge.
    pub parts: Vec<String>,
}

impl Reply {
    fn of(answer: &Value) -> Reply {
        let result = &answer["result"];
        let parts = result["content"]
            .as_array()
            .unwrap_or_else(|| panic!("not a result of a tool: {answer}"))
            .iter()
            .map(|part| {
                assert_eq!(part["type"], "text", "{answer}");
                part["text"].as_str().unwrap().to_owned()
            })
            .collect();
        Reply {
            error: result["isError"] == true,
            parts,
        }
    }

    /// The text of a success.
    #[track_caller]
    pub fn ok(&self) -> &str {
        assert!(!self.error, "{self:?}");
        &self.parts[0]
    }

    /// The text of an error.
    #[track_caller]
    pub fn err(&self) -> &str {
        assert!(self.error, "{self:?}");
        &self.parts[0]
    }

    pub fn note(&self) -> &str {
        self.parts.get(1).map_or("", String::as_str)
    }
}

/// The bridge as a child process.
pub struct Bridge {
    child: Child,
    input: Option<ChildStdin>,
    answers: Receiver<Value>,
    /// Answers that came while another was waited for.
    early: Vec<Value>,
    errors: Option<JoinHandle<String>>,
    last: u64,
}

impl Bridge {
    pub fn start(mut command: Command) -> Bridge {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (send, answers) = channel();
        let output = BufReader::new(child.stdout.take().unwrap());
        std::thread::spawn(move || {
            for line in output.lines() {
                let line = line.unwrap();
                // Nothing but messages may come this way.
                let message = serde_json::from_str(&line)
                    .unwrap_or_else(|e| panic!("not a message: {line:?}: {e}"));
                if send.send(message).is_err() {
                    break;
                }
            }
        });
        let mut stderr = child.stderr.take().unwrap();
        let errors = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });
        Bridge {
            input: child.stdin.take(),
            child,
            answers,
            early: Vec::new(),
            errors: Some(errors),
            last: 0,
        }
    }

    pub fn write(&mut self, message: &Value) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{message}").unwrap();
        input.flush().unwrap();
    }

    /// Sends a request and gives its ID.
    pub fn ask(&mut self, method: &str, params: Value) -> u64 {
        self.last += 1;
        let id = self.last;
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    pub fn answer(&mut self, id: u64) -> Value {
        self.answer_within(id, PATIENCE)
            .unwrap_or_else(|| panic!("no answer to request {id}"))
    }

    pub fn answer_within(&mut self, id: u64, time: Duration) -> Option<Value> {
        if let Some(at) = self.early.iter().position(|answer| answer["id"] == id) {
            return Some(self.early.remove(at));
        }
        let end = Instant::now() + time;
        loop {
            match self
                .answers
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                Ok(answer) if answer["id"] == id => return Some(answer),
                Ok(other) => self.early.push(other),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.ask(method, params);
        self.answer(id)
    }

    /// The handshake of the clients before the revision of July 2026.
    pub fn initialize(&mut self) -> Value {
        let about = self.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }),
        );
        if about.get("result").is_some() {
            self.write(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        }
        about
    }

    pub fn ask_tool(&mut self, name: &str, args: Value) -> u64 {
        self.ask("tools/call", json!({"name": name, "arguments": args}))
    }

    pub fn tool(&mut self, name: &str, args: Value) -> Reply {
        let id = self.ask_tool(name, args);
        Reply::of(&self.answer(id))
    }

    pub fn reply(&mut self, id: u64) -> Reply {
        Reply::of(&self.answer(id))
    }

    pub fn cancel(&mut self, id: u64) {
        self.write(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/cancelled",
            "params": {"requestId": id, "reason": "test"}
        }));
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Closes the pipe, as a client that ends does, and gives the exit status
    /// and what went to the standard error.
    pub fn end(mut self) -> (ExitStatus, String) {
        self.input = None;
        self.wait()
    }

    pub fn wait(&mut self) -> (ExitStatus, String) {
        let status = until("the bridge ends", || self.child.try_wait().unwrap());
        (status, self.errors.take().unwrap().join().unwrap())
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The names in a directory.
pub fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}
