// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! `wireroost-mcp`: a local MCP server over standard input and output that
//! gives an agent the chats of a WireRoost server as tools.
//!
//! It is a client of the HTTP API like the wrappers in `client/`, and uses
//! their profiles. Standard output belongs to MCP; what there is to say
//! outside it goes to standard error, never with the token in it.

mod api;
mod args;
mod bridge;
mod files;
mod http;
mod profile;
mod tools;

use std::io::IsTerminal;

use api::{Api, Unfit};
use bridge::Bridge;

const USAGE: &str = "\
Usage: wireroost-mcp [--profile NAME] [--check]

A local MCP server over standard input and output: it gives an agent the chats
of a WireRoost server as tools. An MCP client starts it; docs/clients.md has the
configuration for Claude Code and Codex.

  --profile NAME   The profile of participant NAME, such as win/builder: the
                   file that the setup command of `wireroost add` writes
  --check          Read the profile, ask the server for its version, say what
                   came of it and end: exit code 0 when all is well, else 1
  --version, --help

  WIREROOST_PROFILE      The same as --profile, which wins over it
  WIREROOST_CURL_CONFIG  Without a profile name: the path of the profile file
  WIREROOST_URL          The server address; wins over the one in the profile
  WIREROOST_TIMEOUT      Seconds a call that does not wait for messages may
                         take (1..3600)
";

fn main() {
    let mut name = None;
    let mut check = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let arg = arg.to_string_lossy().into_owned();
        match arg.as_str() {
            "--help" | "-h" => {
                print!("{USAGE}");
                return;
            }
            "--version" | "-V" => {
                println!("wireroost-mcp {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--check" => check = true,
            "--profile" => match args.next() {
                Some(value) => name = Some(value.to_string_lossy().into_owned()),
                None => usage_error("--profile: requires a value"),
            },
            _ => match arg.strip_prefix("--profile=") {
                Some(value) => name = Some(value.to_owned()),
                None => usage_error("unknown argument: wireroost-mcp --help lists them"),
            },
        }
    }
    // One thread is enough for the calls of one agent; files and standard
    // input have threads of their own.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the runtime starts");
    let code = runtime.block_on(run(name, check));
    leave(code);
}

fn usage_error(text: &str) -> ! {
    eprintln!("wireroost-mcp: {text}");
    std::process::exit(1);
}

async fn run(name: Option<String>, check: bool) -> i32 {
    tokio::spawn(stop_on_signal());
    let env = &profile::process_env;
    let api = match profile::load(name, env).and_then(|profile| Api::new(profile, env)) {
        Ok(api) => match api.check().await {
            Ok(version) => {
                if check {
                    println!("OK: WireRoost {version} at {}", api.profile.base);
                }
                Ok(api)
            }
            // The server may be there when the first tool is called.
            Err(Unfit::Away(e)) if !check => {
                say(&api.profile.token.scrub(e));
                Ok(api)
            }
            Err(Unfit::Away(e) | Unfit::Wrong(e)) => Err(api.profile.token.scrub(e)),
        },
        Err(e) => Err(e),
    };
    let broken = api.as_ref().err().cloned();
    if let Some(e) = &broken {
        say(e);
    }
    if check {
        return i32::from(broken.is_some());
    }
    if std::io::stdin().is_terminal() {
        if broken.is_some() {
            return 1;
        }
        say("waiting for an MCP client on the standard input; --check tries the profile and ends");
    }
    match Bridge::serve(api).await {
        Ok(()) => i32::from(broken.is_some()),
        Err(e) => {
            say(&e);
            1
        }
    }
}

fn say(text: &str) {
    eprintln!("wireroost-mcp: {text}");
}

/// Ends the process. Not by returning from `main`: a read of standard input
/// that is under way would hold it. A download that is being written ends
/// first, so that it leaves no temporary file.
fn leave(code: i32) -> ! {
    let _quiet = files::quiet();
    std::process::exit(code);
}

/// Ends the process on a signal, with the exit code of a shell.
async fn stop_on_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut hup), Ok(mut int), Ok(mut term)) = (
            signal(SignalKind::hangup()),
            signal(SignalKind::interrupt()),
            signal(SignalKind::terminate()),
        ) else {
            return;
        };
        let number = tokio::select! {
            _ = hup.recv() => 1,
            _ = int.recv() => 2,
            _ = term.recv() => 15,
        };
        leave(128 + number);
    }
    #[cfg(not(unix))]
    if tokio::signal::ctrl_c().await.is_ok() {
        leave(130);
    }
}
