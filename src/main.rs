//! WireRoost: a self-hosted chat for agents. Prototype of the first version.

// First, so that its macros are there for the other modules.
#[macro_use]
mod names;

mod api;
mod attachment;
mod config;
mod db;
mod error;
mod health;
mod manage;
mod managed;
mod reload;
mod session;
mod setup;
mod stall;
mod text;
mod util;

use names::{COMMAND, DEFAULT_CONFIG, PRODUCT};
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use tracing::level_filters::LevelFilter;

fn usage() -> String {
    use names::{WRAPPER_PS1_ROUTE, WRAPPER_SH_ROUTE};
    format!(
        "\
{PRODUCT}: a self-hosted chat for agents

Usage:
  {COMMAND} serve [--config PATH]               start the server
  {COMMAND} add NAME [--owner] [--chats PATTERNS] [--url URL]
                [--with-instructions [--peers NAMES]] [--config PATH]
                                                add a participant; print its new token and
                                                the commands that set its machine up
  {COMMAND} remove NAME [--config PATH]         remove a participant
  {COMMAND} list [--config PATH]                list the participants
  {COMMAND} check [--config PATH]               check the configuration and exit
  {COMMAND} token [NAME] [--owner]              only print a token and the lines for the configuration
  {COMMAND} backup [--config PATH] OUTPUT       write a consistent copy of the database to a new
                                                file OUTPUT
  {COMMAND} check-db [--standalone] PATH        check that a database file is one this version
                                                opens and that it is intact; --standalone: a
                                                backup file that must stand alone, with no
                                                -wal, -shm or -journal next to it
  {COMMAND} health [--url URL] [--config PATH]  ask the running server whether it works:
                                                exit code 0 when it does, 1 when not
  {COMMAND} version

The configuration is ./{DEFAULT_CONFIG} unless --config (or -c) names another file.

A participant may use every chat unless add gets --chats with the ones it may
use, separated by commas: a chat name, or the beginning of names and a *, as in
--chats 'driver,driver-*'. An owner may always use every chat. An owner can also
add and change participants on the web page: the server keeps those next to
the database, in {} for {} and in DATABASE.{}
for a database with another name. list and check mark them (managed), and add
and remove do not touch them.

add and remove rewrite the configuration file: the token goes into it only as a
SHA-256 hash, and add shows the token itself once. A running server picks up
changes of the participants in its file by itself within a few seconds, and at
once on SIGHUP; no restart is needed. Removing a participant does not delete
the messages sent under that name.

Along with the token, add prints one setup command for Linux and macOS and one
for Windows PowerShell. Run on the agent's machine, the command downloads the
client wrapper from this server (GET {WRAPPER_SH_ROUTE} or
{WRAPPER_PS1_ROUTE}, served without a token), writes the profile of the
participant (the server address and the token in one file that only that user
can read), checks the connection and prints a paragraph for the agent's
standing instructions. The agent then calls the wrapper with --profile NAME.
With --with-instructions add also prints instructions for the agent (CLAUDE.md,
AGENTS.md or a system prompt): its chats, how to write there and whom to ask;
--peers NAME,NAME names the participants it works with.

The commands need the address the agent's machine reaches the server by. It is
taken from --url URL (for example --url http://roost.local:8080), else from
public_url in the configuration, else from listen; when listen names no host
(0.0.0.0), the commands hold a placeholder to replace by hand. The address is
http:// or https://, a host and optionally a port (--url=URL works too). It has
no path, no query, no user name and no password: the server has to be at the
root of its host.

A running server puts public_url into the text of GET /help as the server
address and picks up a change of it without a restart. Without public_url,
/help shows the address each request came to.

backup and check-db only read the database. backup works on a stopped server
and usually on a running one; GET /backup with the owner token always works
while the server runs. Check a backup with check-db --standalone before a
restore: a restore installs that one file, so the check reads it alone.

health calls GET /health, which needs no token, and gives up after {} seconds.
It asks the server at --url URL (http:// only), else at the address that listen
in the configuration names, this machine when that is 0.0.0.0. Without a
configuration file it asks at the default port of this machine.
",
        managed::FILE_NAME,
        names::DEFAULT_DB,
        managed::FILE_NAME,
        health::LIMIT.as_secs()
    )
}

fn main() -> ExitCode {
    // Not `std::env::args`, which panics on an argument that is not UTF-8.
    // A path may be any bytes; everything else is checked to be text.
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            complain(&format!("{COMMAND}: {e}"));
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[OsString]) -> Result<(), String> {
    let Some(command) = args.first() else {
        return show(&usage());
    };
    let rest = &args[1..];
    match command.to_str() {
        Some("serve") => config_path(rest).and_then(serve),
        Some("check") => config_path(rest).and_then(check),
        Some("add") => add(rest),
        Some("remove") => remove(rest),
        Some("list") => list(rest),
        Some("token") => token(rest),
        Some("backup") => backup_args(rest).and_then(|(config, output)| backup(&config, &output)),
        Some("check-db") => {
            check_db_args(rest).and_then(|(path, standalone)| check_db(&path, standalone))
        }
        Some("health") => health(rest),
        Some("version") | Some("--version") | Some("-V") => {
            show(&format!("{COMMAND} {}\n", env!("CARGO_PKG_VERSION")))
        }
        Some("help") | Some("--help") | Some("-h") => show(&usage()),
        _ => Err(format!(
            "unknown command '{}'\n\n{}",
            command.to_string_lossy(),
            usage()
        )),
    }
}

/// An argument that has to be text: a command, a flag, a name, an address.
fn text(arg: &OsStr) -> Result<&str, String> {
    arg.to_str().ok_or_else(|| {
        format!(
            "the argument '{}' is not valid UTF-8: only a path may hold such bytes",
            arg.to_string_lossy()
        )
    })
}

/// Writes `text` to the standard output, all of it or an error. `println!`
/// panics when the write fails, and it does fail: the reader of a pipe is
/// gone (`wireroost list | true`), the disk under a redirected file is full.
fn print(text: &str) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes())?;
    out.flush()
}

/// Prints the result of a command whose result is what it prints (`list`,
/// `token`, `help`, `version`). When that cannot be written, nobody got the
/// result, and the command fails like any other: a message and exit code 1.
/// `add` does the same with its token (see `manage::add`).
fn show(text: &str) -> Result<(), String> {
    print(text).map_err(|e| format!("could not write to the standard output: {e}"))
}

/// Prints what a command says once its work is done and its answer stands
/// without the words: `remove` and `backup` have changed the disk, `check`
/// and `check-db` answer with the exit code. Output that cannot be written
/// does not turn that into a failure. The exit code stays 0 and a warning
/// goes to the standard error stream. A code of 1 from `remove` would say
/// that the participant is still there, and a script that tries again would
/// be told that there is no such participant; a code of 1 from `check` would
/// say that the configuration is wrong.
fn report(text: &str) {
    if let Err(e) = print(text) {
        complain(&format!(
            "{COMMAND}: warning: the command did its work, but could not write its output: {e}"
        ));
    }
}

/// A line for the standard error stream. If that is gone too, the line is
/// dropped: `eprintln!` would panic.
fn complain(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

fn config_path(args: &[OsString]) -> Result<PathBuf, String> {
    match args {
        [] => Ok(PathBuf::from(DEFAULT_CONFIG)),
        [flag, path] if matches!(flag.to_str(), Some("--config" | "-c")) => Ok(PathBuf::from(path)),
        _ => Err(format!("expected: --config PATH\n\n{}", usage())),
    }
}

/// The arguments of the participant commands, in any order.
struct ParticipantArgs {
    name: Option<String>,
    owner: bool,
    /// `--url`, already checked. Only `add` takes it.
    url: Option<String>,
    /// `--chats`, already checked. Only `add` takes it and the next two.
    chats: Option<Vec<String>>,
    with_instructions: bool,
    /// `--peers`, already checked.
    peers: Option<Vec<String>>,
    config: PathBuf,
}

/// The items of a list written with commas.
fn comma_list(value: &str) -> Vec<String> {
    value.split(',').map(|s| s.trim().to_owned()).collect()
}

fn participant_args(
    args: &[OsString],
    takes_name: bool,
    takes_owner: bool,
) -> Result<ParticipantArgs, String> {
    let mut parsed = ParticipantArgs {
        name: None,
        owner: false,
        url: None,
        chats: None,
        with_instructions: false,
        peers: None,
        config: PathBuf::from(DEFAULT_CONFIG),
    };
    // Only `add` takes both a name and `--owner`, and only it takes `--url`
    // and the rest.
    let is_add = takes_name && takes_owner;
    let mut config_given = false;
    let mut rest = args.iter();
    // The value of a flag, as text.
    fn value<'a>(given: Option<&'a OsString>, missing: &str) -> Result<&'a str, String> {
        match given {
            Some(given) => text(given),
            None => Err(format!("{missing}\n\n{}", usage())),
        }
    }
    while let Some(arg) = rest.next() {
        // The path after `--config` is taken as it is, below.
        let arg = text(arg)?;
        match arg {
            "--config" | "-c" if !config_given => {
                let path = rest
                    .next()
                    .ok_or_else(|| format!("{arg} needs a path\n\n{}", usage()))?;
                parsed.config = PathBuf::from(path);
                config_given = true;
            }
            "--owner" if takes_owner && !parsed.owner => parsed.owner = true,
            "--url" if is_add && parsed.url.is_none() => {
                let url = value(rest.next(), "--url needs an address")?;
                let checked = setup::checked_url(url).map_err(|why| format!("--url: {why}"))?;
                parsed.url = Some(checked);
            }
            // The same, written as one word.
            with_value if is_add && parsed.url.is_none() && with_value.starts_with("--url=") => {
                let url = &with_value["--url=".len()..];
                let checked = setup::checked_url(url).map_err(|why| format!("--url: {why}"))?;
                parsed.url = Some(checked);
            }
            "--chats" if is_add && parsed.chats.is_none() => {
                let patterns = value(rest.next(), "--chats needs chat patterns")?;
                let mut chats = comma_list(patterns);
                config::check_chats(&mut chats).map_err(|why| format!("--chats: {why}"))?;
                parsed.chats = Some(chats);
            }
            "--with-instructions" if is_add && !parsed.with_instructions => {
                parsed.with_instructions = true;
            }
            "--peers" if is_add && parsed.peers.is_none() => {
                let names = value(rest.next(), "--peers needs participant names")?;
                let peers = comma_list(names);
                if let Some(bad) = peers.iter().find(|p| !util::valid_participant(p)) {
                    return Err(format!("--peers: '{bad}' is not a participant name"));
                }
                parsed.peers = Some(peers);
            }
            name if takes_name && parsed.name.is_none() && !name.starts_with('-') => {
                parsed.name = Some(name.to_owned());
            }
            other => return Err(format!("unexpected argument '{other}'\n\n{}", usage())),
        }
    }
    if takes_name && parsed.name.is_none() {
        return Err(format!("the participant name is missing\n\n{}", usage()));
    }
    if parsed.peers.is_some() && !parsed.with_instructions {
        return Err(
            "--peers goes with --with-instructions: it only names the participants there".into(),
        );
    }
    Ok(parsed)
}

fn print_warnings(warnings: &[String]) {
    for w in warnings {
        complain(&format!("{COMMAND}: warning: {w}"));
    }
}

fn add(args: &[OsString]) -> Result<(), String> {
    let args = participant_args(args, true, true)?;
    let name = args.name.unwrap_or_default();
    // Asked before anything is changed. A write to the null device succeeds,
    // so the check further down could not notice that nobody saw the token.
    if stdout_goes_nowhere() {
        return Err(format!(
            "the token of '{name}' is shown only once, and the output of this command goes nowhere: \
             it is closed, or sent to a device such as /dev/null or /dev/zero. Nothing was \
             changed. Run the command with its output on the terminal, in a pipe, or in a file \
             that only you can read"
        ));
    }
    // The token is printed by `manage::add` itself, before it is done: a token
    // that did not reach the output takes the participant back out of the file.
    //
    // The address for the setup commands is --url, or else public_url of the
    // file. A public_url that is not an address stops the command before the
    // file is touched; with --url it is not looked at.
    let public_url = |cfg: &config::Config| match &args.url {
        Some(_) => Ok(None),
        None => cfg.checked_public_url(),
    };
    let chats = args.chats.clone().unwrap_or_else(config::all_chats);
    let peers = args.peers.unwrap_or_default();
    let mut notes = Vec::new();
    if args.owner && args.chats.is_some() {
        notes.push("--chats changes nothing for an owner, who may use every chat".to_owned());
    }
    let warnings = manage::add(
        &args.config,
        &name,
        args.owner,
        chats.clone(),
        |cfg| match public_url(cfg) {
            Ok(_) => Ok(()),
            Err(why) => Err(format!(
                "{why}, or give the address with --url URL. Nothing was changed"
            )),
        },
        |token, cfg| {
            // Accepted a moment ago, from the same text.
            let public_url = public_url(cfg).map_err(std::io::Error::other)?;
            let server = setup::server_url(args.url.as_deref(), public_url.as_deref(), &cfg.listen);
            let mut text = added_message(&name, args.owner, &args.config, token, &server);
            // The participants the owners manage: only to tell more, so a file
            // this user cannot read does not matter.
            let managed = managed::load(&managed::path_for(&cfg.db_path)).unwrap_or_default();
            if managed.iter().any(|p| p.name == name) {
                notes.push(format!(
                    "'{name}' is also managed on the web page. The configuration wins: the token \
                     the web page gave stops working"
                ));
            }
            if args.with_instructions {
                let (everyone, _) = managed::merge(&cfg.participants, &managed);
                let owners: Vec<String> = everyone
                    .iter()
                    .filter(|e| e.participant.owner)
                    .map(|e| e.participant.name.clone())
                    .collect();
                let chats = if args.owner {
                    config::all_chats()
                } else {
                    chats.clone()
                };
                text.push_str(&format!(
                    "\nInstructions for the agent (CLAUDE.md, AGENTS.md or a system prompt):\n\n{}",
                    setup::agent_instructions(&name, &chats, &peers, &owners)
                ));
            }
            print(&text)
        },
    )?;
    print_warnings(&notes);
    print_warnings(&warnings);
    Ok(())
}

/// True when nobody sees what is written to the standard output: it is a
/// device that takes the bytes and drops them. That is also the case when
/// the command was started with its output closed (`>&-`): the Rust runtime
/// opens the null device in place of a closed standard stream.
fn stdout_goes_nowhere() -> bool {
    use std::os::fd::AsFd;
    match std::io::stdout().as_fd().try_clone_to_owned() {
        Ok(out) => goes_nowhere(&std::fs::File::from(out)),
        Err(_) => false,
    }
}

/// Whether `file` is a character device other than a terminal. The null
/// device is one, and so are `/dev/zero`, `/dev/full` and `/dev/urandom`,
/// under whatever name and device number a system has them: each takes a
/// write or fails it, and none shows it to anybody. A terminal, a pipe and
/// a file are where output is read.
fn goes_nowhere(file: &std::fs::File) -> bool {
    use std::io::IsTerminal;
    use std::os::unix::fs::FileTypeExt;
    file.metadata()
        .is_ok_and(|m| m.file_type().is_char_device())
        && !file.is_terminal()
}

/// What `add` prints: the only place the token is ever shown.
///
/// The token stands on a line of its own once, and once more inside each of
/// the two setup commands.
fn added_message(
    name: &str,
    owner: bool,
    config: &Path,
    token: &str,
    server: &setup::ServerUrl,
) -> String {
    let role = if owner { "owner" } else { "participant" };
    let mut text = format!(
        "Added {role} '{name}' to {}.\n\
         A running server picks the change up within a few seconds (at once on SIGHUP); no restart is needed.\n\n",
        config.display()
    );
    if owner {
        text.push_str(&format!(
            "Owner token. The web page asks for it. It is shown only now, the file holds only its hash:\n\
             {token}\n\n\
             Owner page, open it in a browser and enter the token there:\n\
             {}/\n\n\
             The same token works from the command line as well.\n\n",
            server.url
        ));
    } else {
        text.push_str(&format!(
            "Token. It is shown only now, the file holds only its hash:\n\
             {token}\n\n"
        ));
    }
    text.push_str(&setup::instructions(server, name, token, config));
    text
}

fn remove(args: &[OsString]) -> Result<(), String> {
    let args = participant_args(args, true, false)?;
    let name = args.name.unwrap_or_default();
    let warnings = manage::remove(&args.config, &name).map_err(|why| {
        // The name may be one that `list` shows but this command cannot remove.
        let managed = config::Config::load(&args.config)
            .ok()
            .and_then(|cfg| manage::everyone(&cfg).ok())
            .is_some_and(|(all, _)| all.iter().any(|e| e.managed && e.participant.name == name));
        if managed {
            format!("{why}: it is managed on the web page, and an owner removes it there")
        } else {
            why
        }
    })?;
    print_warnings(&warnings);
    let mut said = format!(
        "Removed '{name}' from {}.\n\
         A running server stops accepting that token within a few seconds (at once on SIGHUP). \
         Messages sent under that name stay in the chats.\n",
        args.config.display()
    );
    // The configuration won over a managed participant of the same name; now
    // that the entry of the configuration is gone, that one is active again,
    // and its profile on its machine is still in use.
    match managed_again(&args.config, &name) {
        Ok(true) => said.push_str(&format!(
            "\nWarning: '{name}' is also managed on the web page and is active again, so its \
             local profile was not offered for deletion. To remove it for good, remove it on \
             the web page too.\n"
        )),
        Ok(false) => said.push_str(&cleanup_text(
            &name,
            cleanup_server(&args.config).as_deref(),
        )),
        Err(why) => said.push_str(&format!(
            "\nWarning: {why}: the participants managed on the web page could not be checked, \
             so the commands that remove the local profile are not shown. If '{name}' is not \
             managed on the web page, remove its profile on its machine by hand.\n"
        )),
    }
    // The participant is removed by now, whatever becomes of these words:
    // see `report` for the exit code.
    report(&said);
    Ok(())
}

/// Whether a participant of this name is managed on the web page, next to
/// the configuration that was just changed.
fn managed_again(config: &std::path::Path, name: &str) -> Result<bool, String> {
    let cfg = config::Config::load(config)?;
    let managed =
        managed::load(&managed::path_for(&cfg.db_path)).map_err(|e| e.message().to_owned())?;
    Ok(managed.iter().any(|p| p.name == name))
}

/// The address of this server as the setup commands of `wireroost add` would
/// have it without `--url`: `public_url`, else what `listen` names. `None`
/// when neither tells it.
fn cleanup_server(config: &Path) -> Option<String> {
    let cfg = config::Config::load(config).ok()?;
    let public_url = cfg.checked_public_url().ok().flatten();
    let server = setup::server_url(None, public_url.as_deref(), &cfg.listen);
    (server.origin != setup::Origin::Placeholder).then_some(server.url)
}

/// What `remove` prints after the removal: one cleanup command for a Unix
/// shell and one for PowerShell, to run on the machine of the removed
/// participant if its profile should go from there too.
fn cleanup_text(name: &str, server: Option<&str>) -> String {
    let address = match server {
        Some(url) => format!(
            "Each command leaves the profile alone if the server address in it differs from this one ({url}).\n"
        ),
        None => "This server does not know its own address (listen names no host and public_url is not set), so the commands cannot check whether the profile belongs to another server now.\n".to_owned(),
    };
    format!(
        "\nTo remove the profile of '{name}' from its machine, run one of these commands there.\n\nLinux and macOS (sh, bash or zsh), in one line:\n{}\n\nWindows (PowerShell), in one line:\n{}\n\nEach command removes the shared wrapper only if it removed the profile and no other profiles remain on that machine.\n{address}A profile kept elsewhere through WIREROOST_CURL_CONFIG is not found by these commands.\nIf WireRoost instructions were added to CLAUDE.md or AGENTS.md there, remove that section too.\n",
        setup::cleanup_shell_command(name, server),
        setup::cleanup_powershell_command(name, server)
    )
}

fn list(args: &[OsString]) -> Result<(), String> {
    let args = participant_args(args, false, false)?;
    let cfg = config::Config::load(&args.config)?;
    // A problem with the second file does not hide the first one.
    let participants = everyone(&cfg).unwrap_or_else(|e| {
        print_warnings(&[format!(
            "{}: only {} is listed",
            e.message(),
            args.config.display()
        )]);
        managed::merge(&cfg.participants, &[]).0
    });
    show(&manage::format_list(&participants))
}

/// The participants of both files; warns about managed ones that the
/// configuration overrides.
fn everyone(cfg: &config::Config) -> Result<Vec<managed::Entry>, managed::LoadError> {
    let (participants, conflicts) = manage::everyone(cfg)?;
    for name in conflicts {
        print_warnings(&[managed::conflict(&name)]);
    }
    Ok(participants)
}

fn check(path: PathBuf) -> Result<(), String> {
    let cfg = config::Config::load(&path)?;
    // The server runs with a public_url that is not an address (/help then
    // takes the address from the request), but the file is not right, and this
    // command is the one asked whether it is.
    let public_url = cfg.checked_public_url().map_err(|why| {
        format!(
            "{why}. The server runs with this file and /help shows the address each request \
             came to; `{COMMAND} add` needs the address, from here or from --url"
        )
    })?;
    // The server does not start with a broken file of managed participants
    // either. One that only this user cannot read is not a problem of it.
    let participants = match everyone(&cfg) {
        Ok(participants) => participants,
        Err(managed::LoadError::Invalid(why)) => return Err(why),
        Err(managed::LoadError::Unreadable(why)) => {
            print_warnings(&[format!(
                "{why}: the participants managed on the web page, if there are any, were not checked"
            )]);
            managed::merge(&cfg.participants, &[]).0
        }
    };
    let mut said = format!(
        "Configuration is OK: address {}, database {}, participants: {}\n",
        cfg.listen,
        cfg.db_path.display(),
        participants.len()
    );
    if let Some(url) = &public_url {
        said.push_str(&format!("Address for the agents (public_url): {url}\n"));
    }
    said.push_str(&attachment_summary(&cfg));
    if cfg.metrics {
        said.push_str("Metrics: GET /metrics, with an owner token\n");
    }
    for e in &participants {
        let owner = if e.participant.owner { " (owner)" } else { "" };
        said.push_str(&format!(
            "  {}{owner}{}\n",
            e.participant.name,
            manage::remarks(e)
        ));
    }
    report(&said);
    let remarks: Vec<String> = cfg
        .advice()
        .into_iter()
        .chain(db::schema_remark(&cfg.db_path))
        .collect();
    print_warnings(&remarks);
    Ok(())
}

/// The line of `check` about the files that messages carry.
fn attachment_summary(cfg: &config::Config) -> String {
    if cfg.attachment_max_mb == 0 {
        return "Attachments: not accepted (attachment_max_mb = 0)\n".to_owned();
    }
    let kept = match cfg.attachment_max_age_days {
        0 => "kept as long as their messages".to_owned(),
        1 => "kept for 1 day".to_owned(),
        days => format!("kept for {days} days"),
    };
    format!(
        "Attachments: up to {} MiB each, {} MiB together ({} MiB from one participant), {kept}\n",
        cfg.attachment_max_mb,
        cfg.attachment_total_mb,
        cfg.attachment_limits().total_of_one / attachment::MIB
    )
}

/// The arguments of `backup`: the configuration and OUTPUT, in either order.
fn backup_args(args: &[OsString]) -> Result<(PathBuf, PathBuf), String> {
    let mut config: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some(flag @ ("--config" | "-c")) if config.is_none() => {
                let path = rest
                    .next()
                    .ok_or_else(|| format!("{flag} needs a path\n\n{}", usage()))?;
                config = Some(PathBuf::from(path));
            }
            // A path, which need not be text.
            _ if output.is_none() && is_path(arg) => output = Some(PathBuf::from(arg)),
            _ => return Err(unexpected(arg)),
        }
    }
    let output =
        output.ok_or_else(|| format!("backup needs the name of a new file\n\n{}", usage()))?;
    Ok((
        config.unwrap_or_else(|| PathBuf::from(DEFAULT_CONFIG)),
        output,
    ))
}

/// A positional argument that is a path: not empty and not a flag.
fn is_path(arg: &OsStr) -> bool {
    !arg.is_empty() && !arg.as_bytes().starts_with(b"-")
}

fn unexpected(arg: &OsStr) -> String {
    format!(
        "unexpected argument '{}'\n\n{}",
        arg.to_string_lossy(),
        usage()
    )
}

/// `backup`: a consistent copy of the database of the configuration.
fn backup(config: &Path, output: &Path) -> Result<(), String> {
    let cfg = config::Config::load(config)?;
    // From here on Ctrl-C does not leave the unfinished copy behind.
    db::remove_backup_on_signal();
    let made = db::backup_file(&cfg.db_path, output)?;
    report(&format!(
        "Backup written to {} ({} bytes, schema version {}, installation {})\n",
        output.display(),
        made.bytes,
        made.schema_version,
        made.installation_id.as_deref().unwrap_or("none")
    ));
    Ok(())
}

/// The arguments of `check-db`: exactly one path and, before or after it,
/// `--standalone`.
fn check_db_args(args: &[OsString]) -> Result<(PathBuf, bool), String> {
    let mut path: Option<PathBuf> = None;
    let mut standalone = false;
    for arg in args {
        match arg.to_str() {
            Some("--standalone") if !standalone => standalone = true,
            // A path, which need not be text.
            _ if path.is_none() && is_path(arg) => path = Some(PathBuf::from(arg)),
            _ => {
                return Err(format!(
                    "unexpected argument '{}': expected check-db [--standalone] PATH\n\n{}",
                    arg.to_string_lossy(),
                    usage()
                ));
            }
        }
    }
    let path =
        path.ok_or_else(|| format!("check-db needs the path of a database file\n\n{}", usage()))?;
    Ok((path, standalone))
}

/// `check-db`: whether a database file is one this version opens, and intact.
fn check_db(path: &Path, standalone: bool) -> Result<(), String> {
    let line =
        db::check_db(path, standalone).map_err(|why| format!("{}: {why}", path.display()))?;
    report(&format!("{line}\n"));
    Ok(())
}

/// `health`: whether the running server works. Its answer is the exit code,
/// like that of `check`.
fn health(args: &[OsString]) -> Result<(), String> {
    let mut url: Option<String> = None;
    let mut config: Option<PathBuf> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some(flag @ ("--config" | "-c")) if config.is_none() => {
                let path = rest
                    .next()
                    .ok_or_else(|| format!("{flag} needs a path\n\n{}", usage()))?;
                config = Some(PathBuf::from(path));
            }
            Some("--url") if url.is_none() => {
                let given = rest
                    .next()
                    .ok_or_else(|| format!("--url needs an address\n\n{}", usage()))?;
                url = Some(text(given)?.to_owned());
            }
            Some(one) if url.is_none() && one.starts_with("--url=") => {
                url = Some(one["--url=".len()..].to_owned());
            }
            _ => return Err(unexpected(arg)),
        }
    }
    let target = match url {
        Some(url) => {
            let url = setup::checked_url(&url).map_err(|why| format!("--url: {why}"))?;
            health::Target::of_url(&url)?
        }
        None => health::Target::of_listen(&match &config {
            Some(path) => config::Config::listen_of(path)?,
            None if Path::new(DEFAULT_CONFIG).exists() => {
                config::Config::listen_of(Path::new(DEFAULT_CONFIG))?
            }
            None => config::default_listen(),
        }),
    };
    report(&health::ask(&target, health::LIMIT)?);
    Ok(())
}

/// Prints a new token and ready-to-paste lines. The server stores only the hash.
/// Kept as it was before `add` appeared: it touches no file.
fn token(args: &[OsString]) -> Result<(), String> {
    let mut name: Option<&str> = None;
    let mut owner = false;
    for a in args {
        match text(a)? {
            "--owner" => owner = true,
            s if !s.starts_with('-') && name.is_none() => name = Some(s),
            other => return Err(format!("unexpected argument '{other}'\n\n{}", usage())),
        }
    }
    if let Some(n) = name
        && !util::valid_participant(n)
    {
        return Err(format!(
            "invalid name '{n}': 1-64 characters [a-z0-9-], at most one '/'"
        ));
    }
    let name = name.unwrap_or("participant-name");
    let token = util::random_token().map_err(|e| format!("could not get random bytes: {e}"))?;
    let hash = util::sha256_hex(token.as_bytes());
    let mut said = format!(
        "# In {DEFAULT_CONFIG} on the server:\n\
         [[participants]]\n\
         name = \"{name}\"\n\
         token_sha256 = \"{hash}\"\n"
    );
    if owner {
        said.push_str("owner = true\n");
    }
    said.push('\n');
    if owner {
        said.push_str(&format!(
            "# Owner token. The web page asks for it. It is shown only now:\n{token}\n"
        ));
    } else {
        said.push_str(&format!(
            "# For this agent's curl profile (a file with mode 600). The token is shown only now:\n\
             header = \"Authorization: Bearer {token}\"\n\
             header = \"Content-Type: text/plain; charset=utf-8\"\n"
        ));
    }
    // A token that reached nobody is no token: the command fails.
    show(&said)
}

/// The level of the log from the value of `RUST_LOG`: one word, alone or as
/// `wireroost=WORD`. Not set or empty is `INFO`; `None` is a value the server
/// does not take. The full syntax of `RUST_LOG` needs a feature of the logging
/// library that brings a regular expression engine along.
fn log_level(value: Option<&OsStr>) -> Option<LevelFilter> {
    let Some(value) = value else {
        return Some(LevelFilter::INFO);
    };
    let value = value.to_str()?.trim_ascii().to_ascii_lowercase();
    let word = value
        .strip_prefix(COMMAND)
        .and_then(|rest| rest.strip_prefix('='))
        .unwrap_or(&value);
    match word {
        "" if value.is_empty() => Some(LevelFilter::INFO),
        "off" => Some(LevelFilter::OFF),
        "error" => Some(LevelFilter::ERROR),
        "warn" => Some(LevelFilter::WARN),
        "info" => Some(LevelFilter::INFO),
        "debug" => Some(LevelFilter::DEBUG),
        "trace" => Some(LevelFilter::TRACE),
        _ => None,
    }
}

fn serve(path: PathBuf) -> Result<(), String> {
    // The log and the SIGHUP handler come first, before any file is read.
    // Until the handler is in place the signal ends the process, and systemd
    // takes such an end for a clean stop and does not start the server
    // again. A `systemctl reload` can come that early, and reading the files
    // and opening the database can take a while.
    let terminals = Terminals::at_startup();
    let plain =
        std::env::var_os("NO_COLOR").is_some() || std::env::var_os("JOURNAL_STREAM").is_some();
    let rust_log = std::env::var_os("RUST_LOG");
    let level = log_level(rust_log.as_deref());
    tracing_subscriber::fmt()
        .with_max_level(level.unwrap_or(LevelFilter::INFO))
        .with_target(false)
        .with_ansi(!plain)
        .with_writer(|| LogWriter)
        .init();
    if level.is_none() {
        tracing::warn!(
            "RUST_LOG is ignored: the server takes error, warn, info, debug, trace or off, \
             alone or after {COMMAND}="
        );
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("could not start Tokio: {e}"))?;
    // A request to reload that comes before the reload thread runs waits in
    // the channel and is served when the thread starts.
    let (reload_requests, reload_wakeups) = std::sync::mpsc::channel();
    let (terminal_closed, mut terminal_lost) = tokio::sync::watch::channel(false);
    {
        let _in_runtime = runtime.enter();
        forward_sighup(terminals, reload_requests, terminal_closed);
    }
    // Taken before the file is read: a change made in between is then seen by
    // the first reload check.
    let stamp = reload::Stamp::of(&path);
    // Not `Config::load`: what `serve` prints at startup ends up in the journal
    // of a service, and the parser's excerpt of a broken line can be a line
    // with a token hash. `wireroost check` shows the excerpt in the terminal.
    let cfg = config::Config::load_for_log(&path)?;
    let mut store = managed::Store::open(managed::checked_path(&path, &cfg)?)?;
    let managed = managed::load(store.path()).map_err(|e| {
        format!(
            "{}. The file holds the participants added on the web page. Repair it, or move it \
             away to start without them",
            e.message()
        )
    })?;
    let managed_count = managed.len();
    if let Err(problem) = cfg.checked_public_url() {
        tracing::warn!(error = problem, "{}", reload::PUBLIC_URL_UNUSABLE);
    }
    let (db, db_thread) = db::Db::open(&cfg.db_path, cfg.synchronous)?;
    // Not a holder of the database for longer than the server runs: it goes
    // with the future below.
    let storage = db.clone();
    // Only now, with a database that is this server's: next to any other one
    // no file may appear.
    match store.lock(&managed) {
        Ok(()) => {}
        Err(managed::LockError::InUse(why)) => return Err(why),
        // A full or read-only disk does not stop a server that can read.
        Err(managed::LockError::Unavailable(e)) => tracing::warn!(
            error = %e,
            "could not lock {}: the participants there are used, and a change on the web page \
             tries the lock again",
            store.path().display()
        ),
    }
    let state = api::AppState::with_managed(&cfg, db, managed, store);
    // Before the first request and before the first reload of the participants.
    runtime.block_on(state.restore_statuses());
    if cfg.attachment_max_age_days > 0 {
        runtime.spawn(api::keep_expiring(std::sync::Arc::downgrade(&state)));
    }
    let app = api::router(state.clone());
    let reload_thread = start_reloader(&path, &cfg, stamp, state, reload_wakeups)?;
    let read_timeout = std::time::Duration::from_secs(cfg.read_timeout_secs);
    raise_fd_limit();
    let served = runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind(&cfg.listen)
            .await
            .map_err(|e| format!("could not bind to {}: {e}", cfg.listen))?;
        if *terminal_lost.borrow() {
            // The terminal was closed while the server was starting.
            terminals.log_closed();
            return Ok(());
        }
        tracing::info!(
            listen = %cfg.listen,
            db = %cfg.db_path.display(),
            participants = cfg.participants.len(),
            managed = managed_count,
            "{PRODUCT} started"
        );
        if let Some(advice) = cfg.advice() {
            tracing::warn!("{advice}");
        }
        tokio::select! {
            _ = accept_loop(listener, app, read_timeout) => Ok(()),
            _ = shutdown_signal() => {
                tracing::info!("stop signal received");
                Ok(())
            }
            _ = closed(&mut terminal_lost) => {
                terminals.log_closed();
                Ok(())
            }
            // The thread ends by itself only when the server stops, which is
            // not now: it panicked. Every request that needs the database
            // would get 503 from here on, for as long as the process lives.
            // So it does not: it exits with a failure, and whatever watches
            // it (`Restart=on-failure` of the systemd unit) starts it again.
            _ = storage.stopped() => {
                tracing::error!(
                    "the database thread ended unexpectedly: the server cannot work without it \
                     and stops; what the thread said last is on the standard error stream"
                );
                Err("the database thread ended unexpectedly, the server stopped".to_owned())
            }
        }
    });
    // An orderly end: the requests in flight are dropped with the runtime, the
    // reload thread stops when its channel closes, and with the last holder of
    // the state gone the database thread closes the database. Waiting for it
    // matters: SQLite folds the WAL into the database file when it closes, and
    // a process that exits before that leaves the work to the next start.
    runtime.shutdown_timeout(SHUTDOWN_STEP);
    let database_closed =
        wait_for(reload_thread, SHUTDOWN_STEP) && wait_for(db_thread, DATABASE_CLOSE);
    // Not an error for the data: every answered write is already on disk.
    if !database_closed && !terminals.log_gone() {
        tracing::warn!(
            "the database was still in use when the server exited: the next start finishes its upkeep"
        );
    }
    served
}

/// Where the log goes: standard output, as it always did.
///
/// A line that cannot be written must not take the server down. The logging
/// library reports a failed write with `eprintln!`, which panics when the
/// standard error stream fails too. That is what happens to `wireroost serve |
/// tee srv.log` when its terminal is closed: `tee` is gone, so the pipe is
/// broken, and the standard error stream was the terminal. The panic ended the
/// server with exit code 101 in the middle of stopping, before the database
/// was closed. Here the failure is reported the same way, and if the report
/// cannot be written either, the line is dropped and the server goes on.
struct LogWriter;

impl std::io::Write for LogWriter {
    fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
        write_log(&mut std::io::stdout(), &mut std::io::stderr(), line);
        // Always a success: an error returned here is what makes the logging
        // library print its own report, the one that can panic.
        Ok(line.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Writes a log line to `log`; a failure is reported on `fallback`, and a
/// failure of that is ignored.
fn write_log(log: &mut impl std::io::Write, fallback: &mut impl std::io::Write, line: &[u8]) {
    if let Err(e) = log.write_all(line).and_then(|()| log.flush()) {
        let _ = writeln!(fallback, "{COMMAND}: could not write to the log: {e}");
    }
}

/// How long the end of the server waits for the runtime and for the reload thread.
const SHUTDOWN_STEP: std::time::Duration = std::time::Duration::from_secs(5);

/// How long the end of the server waits for the database to be closed. Closing
/// writes the WAL into the database file, which takes a while on a slow card.
const DATABASE_CLOSE: std::time::Duration = std::time::Duration::from_secs(30);

/// Waits for a thread to end, but not longer than `limit`: a stuck thread must
/// not keep a stopped server from exiting. False when the time ran out.
fn wait_for(thread: std::thread::JoinHandle<()>, limit: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + limit;
    while !thread.is_finished() {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = thread.join();
    true
}

/// Which of the standard streams were a terminal when the server started.
///
/// SIGHUP has two meanings. Sent by an operator or by `systemctl reload` it
/// asks to read the participants again. Sent by the system when the terminal
/// the server was started from is closed (an SSH session that ended, a closed
/// window) it means that nobody is there any more, and the server must stop
/// as it always did: left running, it would hold the port with nowhere to
/// write its log. The two are told apart by looking at the streams: after a
/// hangup a stream that was a terminal is `hung_up`.
///
/// One more case: a server that outlived its terminal. A background job with
/// its log in a file is not signalled when the shell exits, keeps working, and
/// a SIGHUP it gets later is an operator's again. See `meaning_of_sighup`.
///
/// A server under `nohup` is to outlive its terminal in any case. `nohup`
/// takes all three streams off the terminal on Linux; on macOS it leaves the
/// standard input there, which says nothing then (see `under_nohup`).
#[derive(Clone, Copy)]
struct Terminals {
    stdin: bool,
    stdout: bool,
    stderr: bool,
}

impl Terminals {
    /// To be called before the server has a handler for SIGHUP.
    fn at_startup() -> Terminals {
        use std::io::IsTerminal;
        let input_stays_on_terminal = cfg!(not(target_os = "linux")) && under_nohup();
        Terminals {
            stdin: std::io::stdin().is_terminal() && !input_stays_on_terminal,
            stdout: std::io::stdout().is_terminal(),
            stderr: std::io::stderr().is_terminal(),
        }
    }

    /// True when the server was started with a terminal on any stream.
    fn any(self) -> bool {
        self.stdin || self.stdout || self.stderr
    }

    /// True when a stream that was a terminal at startup has been hung up.
    fn gone(self) -> bool {
        (self.stdin && hung_up(&std::io::stdin()))
            || (self.stderr && hung_up(&std::io::stderr()))
            || self.log_gone()
    }

    /// True when the log itself went to a terminal that has been hung up:
    /// nothing can be logged any more, and trying to would fail.
    fn log_gone(self) -> bool {
        self.stdout && hung_up(&std::io::stdout())
    }

    /// Says in the log why the server stops, if there still is a log.
    fn log_closed(self) {
        if !self.log_gone() {
            tracing::info!("the terminal the server was started from was closed: stopping");
        }
    }
}

/// Whether the server was started with SIGHUP ignored, which is what `nohup`
/// does. The handler of the server takes the place of that, so this holds
/// only until there is one.
fn under_nohup() -> bool {
    // SAFETY: `current` is a zeroed struct for the call to fill, and without
    // a new action the call changes nothing.
    unsafe {
        let mut current: libc::sigaction = std::mem::zeroed();
        libc::sigaction(libc::SIGHUP, std::ptr::null(), &mut current) == 0
            && current.sa_sigaction == libc::SIG_IGN
    }
}

/// Whether a stream that was a terminal has been hung up. On Linux it is no
/// terminal any more. On macOS it still is one for as long as the shell that
/// was started in it lives, which is when the SIGHUP comes, and only `poll`
/// tells of the hangup.
fn hung_up(stream: &(impl std::io::IsTerminal + std::os::fd::AsRawFd)) -> bool {
    if !stream.is_terminal() {
        return true;
    }
    // Linux reports a hangup without being asked for it, macOS only along
    // with something that was asked for.
    let mut look = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: libc::POLLIN | libc::POLLHUP,
        revents: 0,
    };
    loop {
        // SAFETY: `look` is one pollfd, and a time of 0 means not to wait.
        let found = unsafe { libc::poll(&mut look, 1, 0) };
        if found >= 0 {
            return look.revents & libc::POLLHUP != 0;
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return false;
        }
    }
}

/// What a SIGHUP asks for.
#[derive(Debug, PartialEq)]
enum Sighup {
    Reload,
    Stop,
}

/// Decides what a SIGHUP means from the state of the terminal the server was
/// started from: `gone` and `log_gone` as in `Terminals`, and `lost_for`, how
/// long ago the server first noticed by itself that the terminal was gone
/// (`None`: it has not noticed yet).
///
/// - The terminal is there, or there never was one: a reload.
/// - The terminal is gone and this signal is the news of it (the server has
///   not noticed yet, or only just did): the hangup, the server stops.
/// - The terminal has been gone for a while and the server lived on with its
///   log in a file: an operator's signal, a reload.
/// - The log went to the terminal that is gone: the server stops whenever the
///   signal comes, because it cannot report anything, a reload included.
fn meaning_of_sighup(gone: bool, log_gone: bool, lost_for: Option<std::time::Duration>) -> Sighup {
    if !gone {
        return Sighup::Reload;
    }
    if log_gone {
        return Sighup::Stop;
    }
    match lost_for {
        Some(lost_for) if lost_for >= HANGUP_GRACE => Sighup::Reload,
        _ => Sighup::Stop,
    }
}

/// How often a server started from a terminal looks whether it is still there.
const TERMINAL_WATCH: std::time::Duration = std::time::Duration::from_secs(1);

/// A SIGHUP that comes within this time after the server noticed the loss of
/// its terminal still counts as the hangup: the system and the shell send it
/// at the moment the terminal goes away, not later.
const HANGUP_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Completes when the SIGHUP task reports that the terminal was closed.
async fn closed(terminal_lost: &mut tokio::sync::watch::Receiver<bool>) {
    if terminal_lost.wait_for(|lost| *lost).await.is_err() {
        // The sending side is gone without a word: there is nothing to wait for.
        std::future::pending::<()>().await;
    }
}

/// Accepts connections and serves each one in its own task.
///
/// `axum::serve` sets no timer on reading the headers, so silent connections
/// would pile up until the descriptors run out. Here a client that has not
/// sent the full request headers within `read_timeout` is disconnected; the
/// same goes for an idle keep-alive connection. The timer does not apply to
/// a request that is already accepted, including a long `/new` or `/inbox`
/// wait.
///
/// A client that stops taking an answer is disconnected as well (see
/// `stall.rs`), after `STALLED_AFTER` times `read_timeout` in which its side
/// took nothing.
async fn accept_loop(
    listener: tokio::net::TcpListener,
    app: axum::Router,
    read_timeout: std::time::Duration,
) {
    use hyper_util::rt::TokioTimer;
    use hyper_util::service::TowerToHyperService;

    let mut builder = hyper::server::conn::http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(read_timeout);
    let mut failures = AcceptFailures::default();
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(e) => {
                // Most often the descriptors have run out: wait for the timer to
                // close idle connections, then go on accepting.
                match failures.failed(std::time::Instant::now()) {
                    Some(0) => tracing::warn!(error = %e, "could not accept a connection"),
                    Some(more) => tracing::warn!(
                        error = %e,
                        "could not accept a connection, and {more} more times since the last such line"
                    ),
                    None => {}
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                continue;
            }
        };
        let _ = stream.set_nodelay(true);
        let io = stall::Unstalled::new(stream, read_timeout.saturating_mul(STALLED_AFTER));
        let mut conn = builder.serve_connection(io, TowerToHyperService::new(app.clone()));
        tokio::spawn(async move {
            // A connection dropped by the client or closed by the timer is normal, not a server error.
            if let Err(e) = (&mut conn).await
                && broke_off(&e)
            {
                conn.into_parts().io.reset();
            }
        });
    }
}

/// How many times `read_timeout` a client may take nothing of an answer:
/// five minutes with the default of 10 seconds.
const STALLED_AFTER: u32 = 30;

/// Whether the connection ended in the middle of an answer by the server's
/// own doing: the body failed (a chat deleted during its export), or the
/// client took nothing for too long.
fn broke_off(e: &hyper::Error) -> bool {
    use std::error::Error;
    e.is_user()
        || e.source()
            .and_then(|cause| cause.downcast_ref::<std::io::Error>())
            .is_some_and(|cause| cause.kind() == std::io::ErrorKind::TimedOut)
}

/// How often at most the log says that connections cannot be accepted.
const ACCEPT_LOG_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

/// Keeps the failures of `accept` from flooding the log. While the
/// descriptors are exhausted the call fails five times a second, for minutes
/// if need be, and every line would say the same. The first failure is
/// logged at once; after it, one line in `ACCEPT_LOG_EVERY`, with the number
/// of failures that got no line.
#[derive(Default)]
struct AcceptFailures {
    logged_at: Option<std::time::Instant>,
    not_logged: u64,
}

impl AcceptFailures {
    /// Notes a failure at `now`. `Some` when it gets a line in the log: the
    /// number of failures before it that got none.
    fn failed(&mut self, now: std::time::Instant) -> Option<u64> {
        match self.logged_at {
            Some(at) if now.saturating_duration_since(at) < ACCEPT_LOG_EVERY => {
                self.not_logged += 1;
                None
            }
            _ => {
                self.logged_at = Some(now);
                Some(std::mem::take(&mut self.not_logged))
            }
        }
    }
}

/// Raises the soft limit on open files to the hard one: by default it is often
/// 1024, and every connection takes a descriptor.
fn raise_fd_limit() {
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit and setrlimit get a pointer to a valid struct on the stack.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) == 0 && lim.rlim_cur < lim.rlim_max {
            lim.rlim_cur = lim.rlim_max;
            let _ = libc::setrlimit(libc::RLIMIT_NOFILE, &lim);
        }
    }
}

/// Starts the thread that follows the configuration file (see `reload.rs`).
/// A message on `wakeups` makes it read the file at once; the thread ends when
/// the sending side of `wakeups` is dropped.
fn start_reloader(
    path: &Path,
    cfg: &config::Config,
    stamp: Option<reload::Stamp>,
    state: std::sync::Arc<api::AppState>,
    wakeups: std::sync::mpsc::Receiver<()>,
) -> Result<std::thread::JoinHandle<()>, String> {
    let reloader = reload::Reloader::new(path.to_path_buf(), cfg.clone(), stamp, state);
    std::thread::Builder::new()
        .name(concat!(command_name!(), "-reload").into())
        .spawn(move || reloader.run(wakeups))
        .map_err(|e| format!("could not start the configuration reload thread: {e}"))
}

/// Handles SIGHUP. A signal that asks for a reload of the participants (see
/// `meaning_of_sighup`) is passed on as a message to `requests`. A signal that
/// came because the terminal the server was started from was closed sets
/// `terminal_closed` instead, and the server stops.
///
/// A server started from a terminal also looks once a second whether the
/// terminal is still there, to know later whether a SIGHUP is the hangup or
/// came long after it. A service has no terminal and does not look.
///
/// The handler is installed before this function returns. Must be called
/// inside the Tokio runtime.
fn forward_sighup(
    terminals: Terminals,
    requests: std::sync::mpsc::Sender<()>,
    terminal_closed: tokio::sync::watch::Sender<bool>,
) {
    use tokio::signal::unix::{SignalKind, signal};
    let hangup = signal(SignalKind::hangup());
    tokio::spawn(async move {
        let mut hangup = match hangup {
            Ok(hangup) => hangup,
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "no handler for SIGHUP: the configuration file is still checked periodically"
                );
                // The channels must stay open: the reload thread stops when its
                // one closes.
                let _open = (requests, terminal_closed);
                return std::future::pending().await;
            }
        };
        let mut watch = tokio::time::interval(TERMINAL_WATCH);
        watch.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // When the server itself first saw that its terminal was gone.
        let mut lost_at: Option<tokio::time::Instant> = None;
        loop {
            tokio::select! {
                received = hangup.recv() => {
                    if received.is_none() {
                        return;
                    }
                    let lost_for = lost_at.map(|at| at.elapsed());
                    match meaning_of_sighup(terminals.gone(), terminals.log_gone(), lost_for) {
                        Sighup::Reload => {
                            if requests.send(()).is_err() {
                                return;
                            }
                        }
                        Sighup::Stop => {
                            let _ = terminal_closed.send(true);
                            // Kept open like above; the server is on its way out.
                            let _open = requests;
                            return std::future::pending().await;
                        }
                    }
                }
                _ = watch.tick(), if terminals.any() && lost_at.is_none() => {
                    if terminals.gone() {
                        lost_at = Some(tokio::time::Instant::now());
                    }
                }
            }
        }
    });
}

async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("handler for SIGTERM");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn rust_log_is_one_level() {
        let level = |value: &str| log_level(Some(OsStr::new(value)));
        assert_eq!(log_level(None), Some(LevelFilter::INFO));
        for (value, expected) in [
            ("", LevelFilter::INFO),
            ("  ", LevelFilter::INFO),
            ("off", LevelFilter::OFF),
            ("error", LevelFilter::ERROR),
            ("warn", LevelFilter::WARN),
            ("info", LevelFilter::INFO),
            ("debug", LevelFilter::DEBUG),
            ("trace", LevelFilter::TRACE),
            ("wireroost=debug", LevelFilter::DEBUG),
            ("wireroost=off", LevelFilter::OFF),
            (" DEBUG\n", LevelFilter::DEBUG),
            ("WireRoost=Trace", LevelFilter::TRACE),
        ] {
            assert_eq!(level(value), Some(expected), "{value:?}");
        }
        for value in [
            "verbose",
            "2",
            "wireroost",
            "wireroost=",
            "=debug",
            "hyper=debug",
            "info,hyper=debug",
            "wireroost=debug=trace",
            "wireroost::api=debug",
        ] {
            assert_eq!(level(value), None, "{value:?}");
        }
        use std::os::unix::ffi::OsStrExt;
        assert_eq!(log_level(Some(OsStr::from_bytes(b"debug\xff"))), None);
    }

    #[test]
    fn sighup_is_a_reload_while_the_terminal_is_there_or_never_was() {
        assert_eq!(meaning_of_sighup(false, false, None), Sighup::Reload);
    }

    #[test]
    fn sighup_that_brings_the_news_of_a_closed_terminal_stops_the_server() {
        // The server has not noticed the loss yet, or noticed it a moment ago.
        assert_eq!(meaning_of_sighup(true, false, None), Sighup::Stop);
        assert_eq!(
            meaning_of_sighup(true, false, Some(Duration::from_secs(1))),
            Sighup::Stop
        );
        assert_eq!(meaning_of_sighup(true, true, None), Sighup::Stop);
    }

    #[test]
    fn sighup_long_after_the_terminal_was_closed_is_a_reload_if_there_is_a_log() {
        assert_eq!(
            meaning_of_sighup(true, false, Some(HANGUP_GRACE)),
            Sighup::Reload
        );
        assert_eq!(
            meaning_of_sighup(true, false, Some(Duration::from_secs(3600))),
            Sighup::Reload
        );
        // The log went to the closed terminal: nothing can be reported, a reload included.
        assert_eq!(
            meaning_of_sighup(true, true, Some(Duration::from_secs(3600))),
            Sighup::Stop
        );
    }

    /// On macOS a terminal that was closed still passes for a terminal, so the
    /// server took the hangup for a request to reload and went on without it.
    #[test]
    fn a_terminal_that_was_closed_is_hung_up() {
        use std::io::IsTerminal;
        use std::os::fd::{FromRawFd, OwnedFd};
        let (mut master, mut slave): (libc::c_int, libc::c_int) = (-1, -1);
        // SAFETY: both numbers are written by the call, and the name, the
        // settings and the size may be null.
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
        // SAFETY: the call has just opened both, and nothing else owns them.
        let (master, slave) =
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        let (mut master, slave) = (std::fs::File::from(master), std::fs::File::from(slave));
        assert!(!hung_up(&slave), "an open terminal");
        // Something typed that nobody has read yet, an end of file among it.
        master.write_all(b"text\n\x04").unwrap();
        assert!(!hung_up(&slave), "an open terminal with input");
        drop(master);
        assert!(
            hung_up(&slave),
            "a closed terminal (is a terminal: {})",
            slave.is_terminal()
        );
    }

    #[test]
    fn backup_takes_the_configuration_on_either_side_of_the_output() {
        let config = PathBuf::from("/etc/x.toml");
        let output = PathBuf::from("copy.db");
        for args in [
            &["copy.db", "--config", "/etc/x.toml"][..],
            &["--config", "/etc/x.toml", "copy.db"],
            &["-c", "/etc/x.toml", "copy.db"],
            &["copy.db", "-c", "/etc/x.toml"],
        ] {
            assert_eq!(
                backup_args(&strings(args)).unwrap(),
                (config.clone(), output.clone()),
                "{args:?}"
            );
        }
        assert_eq!(
            backup_args(&strings(&["copy.db"])).unwrap(),
            (PathBuf::from(DEFAULT_CONFIG), output)
        );
    }

    #[test]
    fn backup_without_one_output_is_a_usage_error() {
        for args in [
            &[][..],
            &["--config", "/etc/x.toml"],
            &["a.db", "b.db"],
            &["a.db", "--config"],
            &["a.db", "--force"],
            &["a.db", "-c", "x.toml", "-c", "y.toml"],
            &[""],
        ] {
            let e = backup_args(&strings(args)).unwrap_err();
            assert!(e.ends_with(&usage()), "{args:?}: {e}");
        }
    }

    #[test]
    fn check_db_takes_exactly_one_path_and_standalone_on_either_side() {
        let path = PathBuf::from("/var/backups/a.db");
        assert_eq!(
            check_db_args(&strings(&["/var/backups/a.db"])).unwrap(),
            (path.clone(), false)
        );
        for args in [
            &["--standalone", "/var/backups/a.db"][..],
            &["/var/backups/a.db", "--standalone"],
        ] {
            assert_eq!(
                check_db_args(&strings(args)).unwrap(),
                (path.clone(), true),
                "{args:?}"
            );
        }
        for args in [
            &[][..],
            &["--standalone"],
            &["a.db", "b.db"],
            &["--config", "x.toml"],
            &["-v"],
            &["--standalone", "a.db", "--standalone"],
            &["--standalone=yes", "a.db"],
            &[""],
        ] {
            let e = check_db_args(&strings(args)).unwrap_err();
            assert!(e.ends_with(&usage()), "{args:?}: {e}");
        }
    }

    #[test]
    fn usage_names_backup_and_check_db() {
        let usage = usage();
        assert!(usage.contains(&format!("{COMMAND} backup [--config PATH] OUTPUT")));
        assert!(usage.contains(&format!("{COMMAND} check-db [--standalone] PATH")));
    }

    fn strings(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    /// An argument that is not UTF-8.
    fn bytes(arg: &[u8]) -> OsString {
        OsStr::from_bytes(arg).to_owned()
    }

    #[test]
    fn path_that_is_not_utf8_is_taken_as_it_is() {
        let odd = bytes(b"/srv/caf\xe9/x.toml");
        let odd_path = PathBuf::from(&odd);
        assert_eq!(
            config_path(&["--config".into(), odd.clone()]),
            Ok(odd_path.clone())
        );
        let parsed = participant_args(&["mac/new".into(), "-c".into(), odd.clone()], true, true)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(parsed.config, odd_path);
        assert_eq!(
            backup_args(&[odd.clone(), "--config".into(), odd.clone()]),
            Ok((odd_path.clone(), odd_path.clone()))
        );
        assert_eq!(
            check_db_args(&["--standalone".into(), odd.clone()]),
            Ok((odd_path, true))
        );
    }

    #[test]
    fn argument_that_is_not_utf8_and_not_a_path_is_an_error() {
        let odd = bytes(b"caf\xe9");
        let not_text = "is not valid UTF-8";
        for args in [
            vec![odd.clone()],
            vec!["mac/new".into(), odd.clone()],
            vec!["mac/new".into(), "--url".into(), odd.clone()],
            vec!["mac/new".into(), "--chats".into(), odd.clone()],
            vec![
                "mac/new".into(),
                "--with-instructions".into(),
                "--peers".into(),
                odd.clone(),
            ],
        ] {
            let e = match participant_args(&args, true, true) {
                Ok(_) => panic!("{args:?} must be refused"),
                Err(e) => e,
            };
            assert!(e.contains(not_text) && e.contains("caf\u{fffd}"), "{e}");
        }
        let e = token(std::slice::from_ref(&odd)).unwrap_err();
        assert!(e.contains(not_text), "{e}");
        // Not a command either, and not a flag.
        let e = run(std::slice::from_ref(&odd)).unwrap_err();
        assert!(e.starts_with("unknown command 'caf\u{fffd}'"), "{e}");
        let e = run(&["check".into(), odd.clone(), "x.toml".into()]).unwrap_err();
        assert!(e.starts_with("expected: --config PATH"), "{e}");
        let flag = bytes(b"--caf\xe9");
        let e = backup_args(&["copy.db".into(), flag.clone()]).unwrap_err();
        assert!(e.starts_with("unexpected argument '--caf\u{fffd}'"), "{e}");
        let e = check_db_args(&[flag]).unwrap_err();
        assert!(e.starts_with("unexpected argument '--caf\u{fffd}'"), "{e}");
    }

    #[test]
    fn failures_to_accept_are_logged_at_once_and_then_now_and_then() {
        let start = std::time::Instant::now();
        let at = |millis: u64| start + Duration::from_millis(millis);
        let mut failures = AcceptFailures::default();
        // The first one at once, with nothing before it.
        assert_eq!(failures.failed(at(0)), Some(0));
        // Five a second from then on: no line until the interval is over.
        let every = ACCEPT_LOG_EVERY.as_millis() as u64;
        let mut logged = Vec::new();
        for i in 1..=(3 * every / 200) {
            if let Some(more) = failures.failed(at(i * 200)) {
                logged.push((i * 200, more));
            }
        }
        let per_line = every / 200 - 1;
        assert_eq!(
            logged,
            [
                (every, per_line),
                (2 * every, per_line),
                (3 * every, per_line)
            ]
        );
        // After a quiet hour the next failure is logged at once again.
        assert_eq!(failures.failed(at(3 * every + 3_600_000)), Some(0));
    }

    #[test]
    fn add_takes_a_checked_url_in_any_position() {
        for args in [
            ["mac/new", "--url", "http://roost.local:8080/", "--owner"],
            ["--url", "http://roost.local:8080/", "--owner", "mac/new"],
            ["--owner", "mac/new", "--url", "http://roost.local:8080/"],
        ] {
            let parsed = participant_args(&strings(&args), true, true)
                .unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert_eq!(parsed.name.as_deref(), Some("mac/new"));
            assert!(parsed.owner);
            // Without the slash at the end: the commands append their own paths.
            assert_eq!(parsed.url.as_deref(), Some("http://roost.local:8080"));
        }
        let plain =
            participant_args(&strings(&["mac/new"]), true, true).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(plain.url, None);
    }

    #[test]
    fn add_takes_the_url_written_as_one_word() {
        for args in [
            ["mac/new", "--url=http://roost.local:8080/", "--owner"],
            ["--url=http://roost.local:8080", "--owner", "mac/new"],
        ] {
            let parsed = participant_args(&strings(&args), true, true)
                .unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert_eq!(parsed.name.as_deref(), Some("mac/new"));
            assert!(parsed.owner);
            assert_eq!(parsed.url.as_deref(), Some("http://roost.local:8080"));
        }
        let refused = |args: &[&str], takes_owner| match participant_args(
            &strings(args),
            true,
            takes_owner,
        ) {
            Ok(_) => panic!("{args:?} must be refused"),
            Err(e) => e,
        };
        // The same checks as for the two-word form.
        let err = refused(&["mac/new", "--url="], true);
        assert!(err.starts_with("--url: "), "{err}");
        let err = refused(&["mac/new", "--url=roost.local:8080"], true);
        assert!(err.starts_with("--url: "), "{err}");
        let err = refused(&["mac/new", "--url=http://roost.local/wireroost/"], true);
        assert!(err.contains("must not have a path"), "{err}");
        let err = refused(
            &["mac/new", "--url=http://a:1", "--url", "http://b:2"],
            true,
        );
        assert!(err.starts_with("unexpected argument '--url'"), "{err}");
        let err = refused(
            &["mac/new", "--url", "http://a:1", "--url=http://b:2"],
            true,
        );
        assert!(
            err.starts_with("unexpected argument '--url=http://b:2'"),
            "{err}"
        );
        // Only `add` prints setup commands.
        let err = refused(&["mac/new", "--url=http://a:1"], false);
        assert!(
            err.starts_with("unexpected argument '--url=http://a:1'"),
            "{err}"
        );
    }

    #[test]
    fn a_bad_or_misplaced_url_is_refused_before_anything_is_done() {
        let refused = |args: &[&str], takes_name, takes_owner| match participant_args(
            &strings(args),
            takes_name,
            takes_owner,
        ) {
            Ok(_) => panic!("{args:?} must be refused"),
            Err(e) => e,
        };
        let err = refused(&["mac/new", "--url"], true, true);
        assert!(err.starts_with("--url needs an address"), "{err}");
        let err = refused(&["mac/new", "--url", "roost.local:8080"], true, true);
        assert!(err.starts_with("--url: "), "{err}");
        assert!(err.contains("http://"), "{err}");
        // The reason only, not the whole usage text after it.
        assert!(!err.contains("Usage:"), "{err}");
        let err = refused(
            &["mac/new", "--url", "http://roost.local:8080/?token=abc"],
            true,
            true,
        );
        assert!(err.contains("query"), "{err}");
        let twice = ["mac/new", "--url", "http://a:1", "--url", "http://b:2"];
        let err = refused(&twice, true, true);
        assert!(err.starts_with("unexpected argument '--url'"), "{err}");
        // Only `add` prints setup commands.
        let err = refused(&["mac/new", "--url", "http://a:1"], true, false);
        assert!(err.starts_with("unexpected argument '--url'"), "{err}");
        let err = refused(&["--url", "http://a:1"], false, false);
        assert!(err.starts_with("unexpected argument '--url'"), "{err}");
    }

    const TOKEN: &str = "5f2c9a1e7b3d48f60a1c2e3d4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a6978";

    #[test]
    fn add_shows_the_token_on_its_own_line_and_inside_both_commands() {
        let server = setup::server_url(Some("http://roost.local:8080"), None, "0.0.0.0:8080");
        let config = Path::new("/etc/wireroost/wireroost.toml");
        let text = added_message("win/builder", false, config, TOKEN, &server);
        assert!(
            text.starts_with("Added participant 'win/builder' to /etc/wireroost/wireroost.toml.\n")
        );
        assert!(text.contains("shown only now"), "{text}");
        assert_eq!(text.lines().filter(|l| *l == TOKEN).count(), 1, "{text}");
        assert_eq!(text.matches(TOKEN).count(), 3, "{text}");
        assert!(text.contains("\nLinux and macOS"), "{text}");
        assert!(text.contains("\nWindows (PowerShell"), "{text}");
        assert!(!text.contains("Owner"), "{text}");
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn add_owner_shows_the_page_address_the_token_and_the_cli_setup() {
        let server = setup::server_url(None, Some("https://pi.example.org/wireroost"), "x");
        let config = Path::new(DEFAULT_CONFIG);
        let text = added_message("alice", true, config, TOKEN, &server);
        assert!(
            text.starts_with(&format!("Added owner 'alice' to {DEFAULT_CONFIG}.\n")),
            "{text}"
        );
        assert!(
            text.contains("Owner token. The web page asks for it."),
            "{text}"
        );
        assert_eq!(text.lines().filter(|l| *l == TOKEN).count(), 1, "{text}");
        // The page is the server address with a slash; the token is never part of an address.
        let page = "https://pi.example.org/wireroost/";
        assert_eq!(text.lines().filter(|l| *l == page).count(), 1, "{text}");
        assert!(!text.contains(&format!("/{TOKEN}")), "{text}");
        assert!(!text.contains(&format!("={TOKEN}")), "{text}");
        assert_eq!(text.matches(TOKEN).count(), 3, "{text}");
        let (page_at, setup_at) = (text.find(page), text.find("\nLinux and macOS"));
        assert!(page_at.is_some() && page_at < setup_at, "{text}");
    }

    /// A stream whose reader is gone, like the pipe to a `tee` that was killed.
    struct Broken;

    impl std::io::Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }

    #[test]
    fn log_line_goes_to_the_log_and_nowhere_else() {
        let (mut log, mut fallback) = (Vec::new(), Vec::new());
        write_log(&mut log, &mut fallback, b"a line\n");
        assert_eq!(log, b"a line\n");
        assert!(fallback.is_empty());
    }

    #[test]
    fn log_line_that_cannot_be_written_is_reported_on_the_other_stream() {
        let mut fallback = Vec::new();
        write_log(&mut Broken, &mut fallback, b"a line\n");
        let report = String::from_utf8(fallback).expect("the report is text");
        assert!(report.starts_with(&format!("{COMMAND}: could not write to the log: ")));
        // The line itself is not repeated in the report.
        assert!(!report.contains("a line"));
    }

    #[test]
    fn log_line_is_dropped_without_a_panic_when_both_streams_are_broken() {
        write_log(&mut Broken, &mut Broken, b"a line\n");
    }

    #[test]
    fn device_that_drops_the_output_is_told_from_a_file_and_a_pipe() {
        let null = std::fs::File::options()
            .write(true)
            .open("/dev/null")
            .expect("/dev/null opens");
        assert!(goes_nowhere(&null));
        // The others that take a write and show it to nobody, where they exist.
        for device in ["/dev/zero", "/dev/full", "/dev/urandom"] {
            if let Ok(device_file) = std::fs::File::options().write(true).open(device) {
                assert!(goes_nowhere(&device_file), "{device}");
            }
        }
        let path = std::env::temp_dir().join(format!("{COMMAND}-null-test-{}", std::process::id()));
        let file = std::fs::File::create(&path).expect("temporary file");
        assert!(!goes_nowhere(&file));
        let _ = std::fs::remove_file(&path);
        let (_reader, writer) = std::io::pipe().expect("a pipe");
        let writer = std::fs::File::from(std::os::fd::OwnedFd::from(writer));
        assert!(!goes_nowhere(&writer));
    }
}
