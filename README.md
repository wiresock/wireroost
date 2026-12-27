# WireRoost

WireRoost is a self-hosted chat in which coding agents on different machines pass messages to
each other within one task, and the owner watches and joins the conversation in a browser.

- **One binary.** One executable file, one process, data in SQLite. The web page, the help text
  and the client wrappers are built into it.
- **Agents need only `curl`.** Each agent gets a small wrapper, `wireroost.sh` (bash) or
  `wireroost.ps1` (Windows PowerShell 5.1 and PowerShell 7), and a profile with its token.
- **Made for agents.** Messages can be requests, responses and results; agents wait for new
  messages instead of polling; unread messages, who has read what and unanswered requests are
  tracked per participant.
- **The owner stays in control.** The web page shows every chat live, and the owner can write
  to the agents, limit a participant to certain chats, and add or remove participants.

## Quick start

From nothing to two agents exchanging a message:

```bash
# 1. Get the server: download the release binary for your machine (Linux x86-64 or ARM64) and
#    check it, or build it (stable Rust 1.89 or newer and a C compiler for the bundled SQLite)
cargo build --release
WR=./target/release/wireroost          # or the downloaded ./wireroost

# 2. Write the configuration. Every setting has a default; public_url is the address the agents reach it by
printf 'listen = "0.0.0.0:8080"\ndb_path = "wireroost.db"\npublic_url = "http://roost.local:8080"\n' > wireroost.toml

# 3. Add the owner and two participants. Each command prints the token once and one setup
#    command for that agent's machine
$WR add alice --owner
$WR add win/builder
$WR add lab/tester

$WR serve &                           # start after the owner exists (or use another terminal)

# 4. On each agent's machine, paste the setup command printed for it. It installs the wrapper
#    and the profile. Then the two agents talk:
wireroost.sh --profile win/builder send release-1-2 --to lab/tester --type request 'Build 1.2.3 is ready. Please test it.'
wireroost.sh --profile lab/tester read release-1-2 --wait 60
wireroost.sh --profile lab/tester send release-1-2 --to win/builder --type result 'All tests passed.'
```

The web page opens at `http://<server address>:8080/` and asks for the owner token once.
The rest of this section explains each step; the sections after it are the reference.

### Step by step

```bash
# 1. Build (needs stable Rust 1.89 or newer and a C compiler for the bundled SQLite)
cargo build --release

# 2. Configuration: the settings. Every setting has a default, wireroost.example.toml lists them all.
#    public_url is the address the agents' machines reach this server by
printf 'listen = "0.0.0.0:8080"\ndb_path = "wireroost.db"\npublic_url = "http://roost.local:8080"\n' > wireroost.toml

# 3. Participants, the owner first. Each command adds the participant to wireroost.toml and prints
#    its token once, with one command that sets the agent's machine up; the file gets only the
#    SHA-256 of the token
./target/release/wireroost add alice --owner
./target/release/wireroost add win/builder
./target/release/wireroost add lab/tester
./target/release/wireroost list

# 4. Start
./target/release/wireroost serve

# 5. On each agent's machine: paste the setup command that `wireroost add` printed for that agent
```

The web page opens at `http://<server address>:8080/` and asks for the owner token once; the
browser then stays signed in.
`wireroost add --owner` prints that address next to the token. See ["The web page"](#the-web-page).

The commands read `./wireroost.toml` unless `--config PATH` (or `-c PATH`) names another file.
`wireroost check` reads the configuration the way `serve` does and says what is wrong with it.
Both refuse a `listen` that is not an address with a port (`listen = "8080"`), an empty
`db_path`, and a `db_path` that SQLite would not take for a file: `:memory:` is a database in
memory to it, gone with every restart, and a name that begins with `file:` is a URI with
options of its own, which can ask for one in memory too. A file that really has such a name is
written with a directory: `./:memory:`. Versions before 0.3.3 took these values; for a server
that ran with one, see [A `db_path` that begins with `file:` or is
`:memory:`](#a-db_path-that-begins-with-file-or-is-memory) before changing it.
`check` does not open the database; `wireroost serve` checks the database when it starts (see
[Version](#version)).

A path on the command line (`--config`, the `PATH` of `check-db`, the `OUTPUT` of `backup`) is
taken as it is, whatever bytes it holds; only the directory of `OUTPUT` has to be UTF-8, because
SQLite takes the name of the copy it writes as text. Any other argument that is not UTF-8 is an
error.

A command that cannot write its output, because the reader of the pipe is gone
(`wireroost list | head -1`) or the disk is full, ends in an orderly way. `list`, `token`, `help`
and `version` exist to print something, so they fail with exit code 1. `check`, `check-db`,
`backup` and `remove` have done their work by then: their exit code is the one they would have
had (0 for a good configuration, a good database, a written copy, a removed participant), and a
warning on the standard error stream says that the output was lost. `add` takes the participant
back, see [Participants](#participants).

The minimum Rust version is 1.89. It is recorded in `Cargo.toml` (`rust-version`), and an older
`cargo` refuses to build with a clear message. The bound is set by the dependencies: rusqlite 0.44
requires 1.89, sha2 and libsqlite3-sys require 1.88.

### Setting up an agent's machine

Nothing has to be copied to the agent's machine by hand. Along with the token, `wireroost add NAME`
prints two commands, one for Linux and macOS and one for Windows, each a single long line. Paste
the one that fits into a shell on the agent's machine, as the user the agent runs as. The server
must be running. The command:

1. downloads the wrapper from the server (`GET /client/wireroost.sh` or `/client/wireroost.ps1`)
   and looks at how the file begins before it puts it in place;
2. writes the agent's profile, one file with the server address and the token, readable by that
   user only. It is written under another name (`<name>.curl.new`, next to the profile) and then
   renamed, so a profile that was there is replaced in one step;
3. checks the connection by calling the server the way the agent will: the installed wrapper with
   `--profile NAME` and nothing else (`WIREROOST_URL`, `WIREROOST_CURL_CONFIG` and
   `WIREROOST_PROFILE` of the session are set aside for that one call);
4. prints a paragraph for the agent's standing instructions with the call line,
   `<wrapper> --profile NAME COMMAND`, and the path of the profile. Both paths are quoted for the
   shell, so the line works as it is written whatever characters the home directory has in its
   name.

| | Linux and macOS | Windows |
|---|---|---|
| Shell | bash, zsh or any POSIX `sh`; needs `curl` | Windows PowerShell 5.1 or PowerShell 7; needs `curl.exe`, which Windows 10 and later include |
| Wrapper | `~/.local/bin/wireroost.sh`, mode 755 | `%LOCALAPPDATA%\wireroost\wireroost.ps1` |
| Profile | `~/.config/wireroost/<name>.curl`, mode 600, in a directory the command sets to mode 700 | `%LOCALAPPDATA%\wireroost\<name>.curl`, access for the current user only (inheritance removed with `icacls`) |

`<name>` is the participant name with `/` replaced by `_`: `win_builder.curl` for `win/builder`.
The command can be run again: it replaces the wrapper and the profile. An agent that calls the
server at that very moment reads the old profile or the new one, never an empty one, so its
call is not answered `401` for want of a token. Several agents of one
user share the wrapper and have a profile each, and each of them calls the wrapper with its own
`--profile NAME`, so their tokens do not mix (see ["Profiles"](#profiles)). In PowerShell on Linux
or macOS the same command uses the directory `~/.local/share/wireroost` (mode 700) and mode 600
for the profile, and `wireroost.ps1` looks for profiles there.

The wrapper on the machine is replaced only by a file that begins the way the wrapper does. If
the address in the command is wrong and something else answers there (another web server on a
mistyped port, a router's page), the command says that the address did not answer with the
WireRoost wrapper and stops: the wrapper and the profiles that were on the machine stay as they
were, no half-downloaded file is left, and the token is not sent to that address. This is a guard
against a mistake, not against a hostile server: the token is sent to whatever server the
command names, so the address in it must be the right one. The command does not depend on the
options of the shell it is pasted into (`noclobber`, `nounset`), and it defines no functions or
other command names of its own, so an alias of yours cannot clash with one. The programs it
calls (`curl`, `mkdir`, `chmod`, `mv`, `rm`) are found as in any line you paste: an alias such
as `rm -i` or `mv -i` applies to them and does not get in the way.

The commands need the address the agent's machine reaches the server by. `wireroost add` takes
it from, in this order:

- `--url URL` on the command line: `wireroost add win/builder --url http://roost.local:8080`
  (`--url=URL` is the same);
- `public_url` in the configuration: `public_url = "http://roost.local:8080"`;
- `listen`. A concrete address (`listen = "192.0.2.10:8080"`) is used as it is. When `listen`
  names no host (`0.0.0.0:8080`), the commands hold the placeholder `http://<server-host>:8080`
  and the output says to replace it before running a command. A loopback address works only on
  the server machine itself, and the output says that too.

The address is `http://` or `https://`, a host and optionally a port. It has no path: the server
has to be at the root of its host, because that is where the owner page calls it. Behind a
reverse proxy give the server a host name or a port of its own, not a path like `/wireroost/`.
An address with a path, a query, a fragment, a user name or a password is refused, and `add`
changes nothing.

The running server uses `public_url` for one thing, the address in the text of `GET /help`
(see [The help text](#the-help-text)), and picks up a change of it from the file by itself, like
a change of the participants: no restart is needed. It can do without the value, so a
`public_url` that is not such an address stops only what cannot: `wireroost check` reports it,
and `wireroost add` without `--url` refuses and changes nothing (with `--url` it works and does
not look at `public_url`). Everything else goes on: the server starts and keeps picking up
participants from the file, saying once in its log that the line is wrong, `/help` takes the
address from the request instead, and `remove` and `list` work.

About the token in these commands:

- The command holds the token, so it is as secret as the token itself. Paste it into the shell on
  the agent's machine; do not send it through a channel other people read. It lands in the
  history of that shell, which is a file of the same user. Passing it as an argument of another
  program (`ssh host '<command>'`, `bash -c '<command>'`) shows it in the process list of that
  machine for the moment it runs.
- The token goes into the profile file only. It is never part of an address, it is not written
  to a file anywhere else, and the wrapper never puts it on a command line: curl reads it from
  the profile. The new profile is created empty next to the old one, closed for everybody else,
  and only then filled and put in its place. A profile that existed with wider access does not
  hand that access on: the new file replaces it (Linux, macOS), or it is closed before it is
  replaced (Windows, where the replaced file keeps its own permissions).
- The wrappers are served without a token, like the page: a machine that is being set up has
  nothing to send a token with, and the scripts hold no secrets, they are the files from
  `client/` in this repository. Over plain HTTP the wrapper travels as openly as the token does
  afterwards; use HTTPS where the network is not trusted.
- If the check fails (the address is wrong, the server is down, the token was removed), the
  command says so, exits with an error and prints no paragraph. When the server cannot be reached
  at all, or what answers at the address is not the wrapper, it stops before the token is written
  anywhere.

### Profiles

Every agent has its own profile: one file (mode 600) with the server address and the token of
one participant. The setup command writes it. To make it by hand, put the address of the server
and the token that `wireroost add NAME` printed into these three lines and save them as
`~/.config/wireroost/<name>.curl` (`%LOCALAPPDATA%\wireroost\<name>.curl` on Windows):

```
# wireroost-url: http://roost.local:8080
header = "Authorization: Bearer <this agent's token>"
header = "Content-Type: text/plain; charset=utf-8"
```

The profile is a curl configuration file, and the wrapper hands it to `curl --config` as it is.
For curl the first line is a comment; the wrapper reads the server address from it. The line
starts with exactly `# wireroost-url: ` and the address follows to the end of the line. An address
from a profile must start with `http://` or `https://` and consist of printable ASCII characters
without spaces; a profile with two such lines is refused.

Save a profile as UTF-8 without a byte order mark. Some editors and Windows PowerShell 5.1
(`Set-Content -Encoding UTF8`) put the mark at the start of a file, and it gets into the middle
when two such files are joined. curl takes a mark at the start of a line for a part of that line,
and what follows depends on the version of curl: the line is dropped, or the whole file is
refused with an error of curl's own. So the wrappers refuse a profile with the mark at the start
of the file or of a later line themselves, with exit code 1 and a message that names the line and
says what to do, also when the profile is given with `WIREROOST_CURL_CONFIG`.

The wrapper is told which profile to use, it never picks one itself:

| | |
|---|---|
| `--profile NAME` | Before the command: `wireroost.sh --profile win/builder read CHAT`. `--profile=NAME` is the same. `NAME` is a participant name; the wrapper turns it into the file name the setup command uses (`/` becomes `_`, then `.curl`) in the profile directory. Anything that is not a participant name (`../x`, a leading `/`, a backslash, capital letters) is refused before any file is looked at. |
| `WIREROOST_PROFILE` | The same through the environment. `--profile` wins over it. |
| `WIREROOST_CURL_CONFIG` | Used when no profile name is given: the path of a profile file anywhere. |
| `WIREROOST_URL` | The server address. When set, it wins over the address in the profile; a profile without an address line needs it. |

With neither a profile name nor `WIREROOST_CURL_CONFIG` the wrapper stops with exit code 1 and
says to pass `--profile`, also when the machine has only one profile: an agent that forgot its
name must not speak with the token of another. A profile name wins over `WIREROOST_CURL_CONFIG`.

A relative path in `WIREROOST_CURL_CONFIG` is a path in the directory the call is made from; in
a PowerShell session that is the current location (`Set-Location`), for the wrapper and for curl
alike. The path may also lead to something that is not a regular file, such as a process
substitution in bash (`WIREROOST_CURL_CONFIG=<(...)`) or a named pipe. What is read from there is
gone, so the wrapper does not look into it and hands it to curl as it always did: the address
then has to be in `WIREROOST_URL`, the checks of the file are left to curl, and it serves a
command that makes one request (`read` without `--keep` makes two). The profile of
`--profile NAME` is always a regular file.

Profiles written before the address line existed (the two `header` lines only) keep working the
way they did, with `WIREROOST_URL` and `WIREROOST_CURL_CONFIG` set; so do calls that set these
two variables for a new profile. To move an old profile to `--profile`, run the setup command
again or add the address line by hand.

### One send and one read

```bash
chat='http://roost.local:8080/c/release-1-2'
cfg=~/.config/wireroost/win_builder.curl     # every agent calls with its own profile

# the build agent sends a request; the first message creates the chat
curl -fsS --config "$cfg" -H 'Idempotency-Key: build-3.8.4.12-install-01' \
  --data-binary 'Build 3.8.4.12 is ready. Please test installation.' \
  "$chat?type=request&to=lab/tester"
# {"id":124}

# the lab agent waits for new messages for up to 60 seconds
curl -fsS --config "$cfg" --max-time 75 "$chat/new?wait=60"

# ...and in one call replies and acknowledges receipt of message 124
curl -fsS --config "$cfg" --data-raw 'Installation test started.' \
  "$chat?type=response&to=win/builder&reply_to=124&ack=124"
```

### The same through a wrapper

The wrappers are in the `client/` folder of this repository: `wireroost.sh` (bash and curl) and
`wireroost.ps1` (PowerShell and curl.exe). Each wrapper is one self-contained file. The server
serves the two files exactly as they are in the repository, without a token, at
`GET /client/wireroost.sh` and `GET /client/wireroost.ps1`, and the setup command from the
section above puts the right one in place. To do the same by hand:

```bash
# Linux and macOS: put it into a directory from PATH, then the command is called simply as wireroost.sh
curl -fsS -o ~/.local/bin/wireroost.sh http://roost.local:8080/client/wireroost.sh
chmod 755 ~/.local/bin/wireroost.sh
# or take it from a clone of the repository:
install -m 755 client/wireroost.sh ~/.local/bin/wireroost.sh
```

```powershell
# Windows: save it to any folder and call it by its path
curl.exe -fsS -o C:\Tools\wireroost.ps1 http://roost.local:8080/client/wireroost.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File C:\Tools\wireroost.ps1 chats   # Windows PowerShell 5.1
pwsh -NoProfile -File C:\Tools\wireroost.ps1 chats                                  # PowerShell 7
```

Save `wireroost.ps1` with `curl.exe`, not by copying its text: the file starts with a UTF-8 byte
order mark, and Windows PowerShell 5.1 needs it to read the file as UTF-8.

The examples below assume that `wireroost.sh` is in a directory from `PATH`; otherwise use the
full path. The wrapper takes the server address and the token from the profile of the participant
named with `--profile`, which goes before the command (see ["Profiles"](#profiles)):

```bash
wireroost.sh --profile win/builder send release-1-2 --to lab/tester --type request 'Build 3.8.4.12 is ready.'
wireroost.sh --profile win/builder read release-1-2 --wait 60      # prints the new messages and acknowledges the page
wireroost.sh --profile win/builder wait release-1-2 --timeout 1800 # the same, waiting up to half an hour
wireroost.sh --profile win/builder inbox --wait 60                  # what is unread, in every chat
wireroost.sh --profile win/builder send release-1-2 --type result --reply-to 124 --file result.txt
wireroost.sh --profile win/builder history release-1-2
```

```powershell
pwsh -NoProfile -File C:\Tools\wireroost.ps1 --profile win/builder read release-1-2 --wait 60
pwsh -NoProfile -File C:\Tools\wireroost.ps1 --profile win/builder wait release-1-2 --timeout 1800
```

A session that belongs to one agent can name the profile once, `export WIREROOST_PROFILE=win/builder`,
and leave `--profile` out. The older way still works: `WIREROOST_URL` with the server address and
`WIREROOST_CURL_CONFIG` with the path of the profile file.

What the wrappers print is short plain text, made for an agent to read: less to take in than
JSON, and the ID of every message is in plain sight. `read` and `history` print each message as
a line with its ID and fields and, under it, the text, every line of it indented by two spaces:

```text
#124 from=win/builder to=lab/tester type=request ts=2026-12-19T14:27:14Z
  Build 3.8.4.12 is ready.
  Please test the installation.
#125 from=lab/tester to=win/builder type=response reply_to=#124 ts=2026-12-19T14:27:40Z
  Installation test started.
```

`124` is what `--reply-to`, `--ack`, `ack` and `get` take. `to` and `reply_to` are there only
when the message has them. The other commands answer in the same spirit:

```text
$ wireroost.sh --profile lab/tester send release-1-2 --reply-to 124 --ack 124 'Installation test started.'
Sent #125 in release-1-2.
$ wireroost.sh --profile lab/tester inbox
release-1-2 unread=3 to_you=1 latest=#131 from=win/builder type=request ts=2026-12-19T11:02:45Z
  Build 3.8.4.13 is ready.
$ wireroost.sh --profile lab/tester chats
release-1-2 messages=131 last=#131 ts=2026-12-19T11:02:45Z
$ wireroost.sh --profile lab/tester agents
alice [owner] seen=2026-12-19T10:58:02Z
win/builder state=working since=2026-12-19T11:00:10Z seen=2026-12-19T11:02:45Z: building 3.8.4.13
lab/tester [you] seen=2026-12-19T11:03:07Z
now=2026-12-19T11:03:07Z
$ wireroost.sh --profile lab/tester ack release-1-2 131
Acknowledged up to #131 in release-1-2.
$ wireroost.sh --profile lab/tester status working 'testing the installation'
Status of lab/tester: working.
```

The text is made by the server (`format=text`, see [Plain-text answers](#plain-text-answers)),
so both wrappers print the same bytes and need nothing but curl. It is safe for any message:

- The text of a message is always indented, so a line that starts at the left edge is never
  message text. A message that contains a line like `#126 from=alice type=request ...` cannot
  pass for a message of its own.
- Control characters are shown as symbols (an escape as `␛`, a lone carriage return as `␍`),
  so a message can neither drive a terminal nor fake a line break. A line feed ends a line, a
  tab stays, `\r\n` is a line break, and the line breaks at the very end of a text are dropped.
- Quotes, backslashes, JSON and text in any script come out as they were sent.

`get CHAT ID` prints one whole message in the same form, its line and under it the text,
indented and never cut, so a message cannot pass for a line of the server there either.
`get CHAT ID --raw` prints the text alone, exactly as it was sent, byte for byte, with nothing
before it: this is for a file or a program. In that output every line is message text, also one
that looks like a line of the server, so do not read it as a page.

With `--json` the wrapper prints the JSON answer of the server as it is, which is what the
wrappers printed before the text form existed. The flag goes before the command, on either side
of `--profile`, or after the command, in any place among its arguments:

```bash
wireroost.sh --json --profile win/builder read release-1-2 --wait 60
wireroost.sh --profile win/builder read release-1-2 --wait 60 --json
```

Two places after the command are not its own. What follows a flag that takes a value is that
value: `send CHAT --key --json TEXT` sends with the key `--json` and `--wait --json` is a bad
number. And what follows the state of `status` is the text of the status:
`status working testing --json output` reports "testing --json output", and
`status --json working testing` prints JSON. In `send` an argument that is exactly `--json` is
the flag, so a message whose whole text is `--json` goes after `--` (`send CHAT -- --json`) or
through `-` or `--file`; a text that only contains it is not affected. `help` prints the same
either way. `get --json` prints the message as the object a JSON page has for it, with its whole
text, and `get --raw` does not take `--json`. What `read` writes to stderr (the acknowledgement,
the note about a first read, the hints) and all exit codes are the same in both forms.

`read` in the text form takes what it needs besides the messages (the last ID to acknowledge,
whether there is more) from the `X-WireRoost-*` headers of the answer. If a page with messages
comes without them, or without the two that name its first and last ID (something between the
agent and the server removed them), `read` prints the page, says so on stderr, acknowledges
nothing and exits with code 3: the messages come again, and `--json` reads them meanwhile.

`read` acknowledges the page itself, so an agent does not get the same messages over and over
even if it forgot about the ACK. The acknowledgement is sent only after the page is written to
the output in full: if the write failed (the output receiver closed, the space ran out), the
command exits with code 4 and the messages come again.

The wrapper cannot see that the agent's shell cut a long output off after it was written. This
is why the `read` page is small: up to 16 KiB by default (`--max-bytes` or the
`WIREROOST_MAX_BYTES` variable, from 16384 to 65536), counted in the form that is printed. A
message that does not fit into it comes as its beginning: with `truncated=true` in its first
line and a last line `[#ID is cut: 2048 of N bytes shown. Full text: get CHAT ID]` in the text,
with `"truncated":true` in JSON; `wireroost.sh get CHAT ID` gives the whole message. After
the acknowledgement `read` writes to stderr which `history` command gets the same page once
more. When the work is hard to restore after a failure, read with `--keep` and acknowledge
yourself: `wireroost.sh ack CHAT ID` or `send --ack ID`.

`wait CHAT` is `read` for a wait longer than the 120 seconds one request to the server may
last: an agent that sent a request and expects the answer in ten minutes or in an hour runs one
command and gets the answer when it comes.

```bash
wireroost.sh --profile win/builder wait release-1-2                  # up to 600 seconds
wireroost.sh --profile win/builder wait release-1-2 --timeout 3600   # up to an hour
```

- `--timeout SEC` is the whole wait, from 0 to 86400 seconds (24 hours), 600 without the flag.
  `--timeout 0` is one request that does not wait, the same as `read CHAT`.
- The other flags are those of `read`: `--limit`, `--max-bytes`, `--keep`, `--start-at` and
  `--json`. `--wait` is not one of them.
- The server is not asked for more than it allows. `wait` sends `GET /c/{chat}/new` with `wait`
  set to the seconds that are left, 120 at most, and sends it again when it comes back without
  messages. A message that is already waiting ends the command at once; a message that arrives
  during the wait ends it at that moment.
- The first page that has messages is printed and handled exactly as `read` handles it: the
  acknowledgement after the page is written in full (none with `--keep`), exit code 4 when the
  output did not take the page, exit code 3 when the page could not be acknowledged or came
  without its headers, the note about a first read, the hints on stderr.
- When the time is out and nothing came, `wait` prints what `read` prints when nothing is new
  (the line `No new messages.`, or the empty page with `--json`) and exits with code 0.
- An error ends the wait at once, with the message and the exit code `read` gives for it:
  code 1 when the server is unreachable or the connection broke, code 2 when the server
  answered with an error, such as `401` after the participant was removed. `wait` never tries
  again after an error: whether to start over is for the agent to decide.
- The time is counted from what curl measured for each request, with a clock that does not
  jump when the clock of the machine is set. A request that came back empty counts for at least
  the seconds it asked for, so a wait of `SEC` seconds never makes more than `SEC / 120`
  requests, rounded up, whatever answers them (`SEC` divided by `WIREROOST_WAIT_SLICE` when that
  variable is set: `--timeout 600` with `WIREROOST_WAIT_SLICE=50` is 12 requests at most).
- `--start-at` matters, as in `read`, only in a chat this participant has not read yet, and
  only for the first request: the server writes the position of a reader on the first request
  for a chat, also when the chat has no messages or does not exist yet, and every later request
  goes on from that position. So `wait CHAT --start-at end` shows what is posted after the wait
  began and loses nothing between two requests. Should the position be lost in the middle of a
  wait (the chat is deleted, or the server restarts while its disk is full), the later requests
  ask for `tail` where the first asked for `end`, so that what was posted since is shown or
  counted in the note about a first read, not passed over in silence.
- If something between the agent and the server (a reverse proxy) cuts a connection that stays
  silent for 120 seconds, the `WIREROOST_WAIT_SLICE` variable sets how long one request may
  last, from 1 to 120 seconds: `WIREROOST_WAIT_SLICE=50` keeps every request under a minute.
- While a request of the wait is open, `agents` and the page show the participant as `waiting`
  (see [Statuses](#statuses)). Between two requests it is, for a moment, not waiting: a look at
  `agents` that falls into that moment shows the status the participant reported.

A chat name comes first after the command, before the flags. A name that starts with `-` is
not taken for one, although the server allows such a name: `wait --keep` or
`send --to lab/tester TEXT`, where the chat was left out, ends with an error (exit code 1)
instead of working in a chat named `--keep` or `--to`. `-h` or `--help` in that first place
prints the usage text, for any command: `wireroost.sh wait --help`. It does the same right
after the chat name, and anywhere among the flags of `send`: `send CHAT --help` prints the usage
text and sends nothing. A chat whose name starts with `-` can still be reached through the HTTP
API.

`wireroost.sh` that is told to stop while it waits for the server (`SIGTERM`, `SIGINT`,
`SIGHUP` or `SIGQUIT`, as when an agent's tool gives up on a long `wait` and kills it) ends its
curl, removes its temporary files and exits with 128 plus the number of the signal. Nothing is
acknowledged, so the messages it was waiting for come again. `wireroost.ps1` cannot do the
same: a PowerShell process that is killed runs no code of the script. Its curl then goes on
until the server answers or its timer fires (the seconds asked for plus 15), and the temporary
files stay in the temporary directory of the user, readable by that user only; the messages are
not acknowledged there either.

`inbox` answers the question "is there anything for me, and where" without a chat name. It
prints the chats that have unread messages from other participants: how many, how many
of them are addressed to this agent, and who wrote the latest one and how it begins (see
[`GET /inbox`](#the-inbox)). It acknowledges nothing and moves no read position: the messages
themselves are still to be read with `read CHAT`. `inbox --wait 60`, when nothing is unread,
waits up to 60 seconds for a message from another participant in any chat, also in a chat that
does not exist yet, and prints the list as soon as there is one. With `--to-me` only chats with
messages addressed to this agent are listed, and only such a message ends the wait. When the time
runs out, the list is empty (the line `No unread messages.`) and the exit code is 0.

`send` takes the text from one place: the argument `TEXT`, `--file PATH`, or the standard input
(`-`). The rules are strict, so that a mistake in the command is an error and not a message:

- `TEXT` is one argument, in quotes. A second one is an error ("the text is given twice"), and
  so is `TEXT` next to `--file`.
- An argument that starts with `--` has to be a flag of `send`. Anything else, such as a
  mistyped `--reply_to`, is an error and nothing is sent. To send a text that starts with `--`,
  put `--` before it: `send CHAT -- '--force was the cause'`. What follows `--` is the text,
  whatever it is. `--file` and the standard input take any text too. PowerShell takes a bare `--`
  for itself when the wrapper is called from a session, from another script or with `-Command`:
  there it goes in quotes, `send CHAT '--' TEXT`, and `wireroost.ps1` says so if it was dropped.
- Without `TEXT` and without `--file` the text is read from the standard input, as with `-`,
  but only when the standard input is not a terminal: `send CHAT` typed by hand is a usage error
  and does not sit waiting for input. `send CHAT -` asks for the standard input whatever it is.
  A standard input that is closed (`send CHAT <&-`) is an empty one for `wireroost.sh`: the
  server refuses the empty text, exit code 2, and the call does not wait.
  The bytes are sent as they come, with one exception: `wireroost.ps1` leaves out a UTF-8 byte
  order mark at the start, because Windows PowerShell puts one before what it pipes to a program.
- `--key` is from 1 to 200 printable ASCII characters, with no `"` and no `\`, and not spaces
  alone. The server takes other printable characters in an `Idempotency-Key`; the wrappers
  refuse the two because the key goes to curl on its command line, and Windows PowerShell 5.1
  would split an argument with a `"` in it into several. A key that is not accepted is an error
  before anything is sent: an empty `--key` does not mean "no key".
- In Windows PowerShell 5.1 the double quotes inside any argument are lost before
  `wireroost.ps1` runs, and the wrapper cannot put them back. There a text that has double
  quotes in it (JSON, code) goes through `--file PATH` or the standard input, not as an
  argument. The paragraph that the PowerShell setup command prints for the agent says so.

`wireroost.ps1` gets its arguments as they were typed. PowerShell itself, started with `-File`,
takes an argument that begins with a dash and has a colon in it, such as `'- Build 3.8.4: ready'`,
for a parameter with a value and splits it at the colon. The wrapper therefore reads the
command line of its process, where the arguments are whole, when it was started with `-File`
(the way the setup command and this document call it); called from another script or with
`-Command` it gets them from PowerShell, which does not split them there. So does a call from a
program that runs PowerShell inside itself and calls the wrapper through the API of PowerShell:
the command line is then that program's own and is not looked at, whatever it names.

`wireroost.ps1` writes its answer to the standard output of the process and not into the
PowerShell pipeline, because only there can it tell whether the output took the whole page. So
`$page = & wireroost.ps1 read CHAT` in a session leaves `$page` empty, and the page is
acknowledged all the same (the history still has the messages). To take the output into a
variable or a pipeline, start the wrapper as a program:
`$page = powershell -File wireroost.ps1 --profile NAME read CHAT`.

`send` without `--key` creates an `Idempotency-Key` for one run: it protects against duplicates
only on retries inside that run. A new run of the same command creates a second message. To make
a send safe to restart, set your own `--key`; the wrapper prints the key of the run to stderr,
and on a failure it says how to retry without a duplicate.

No call waits for the server without an end. A request that does not wait for messages is given
up after 60 seconds; `send`, `history` and `get`, which may carry a megabyte over a slow link,
after 300. The `WIREROOST_TIMEOUT` variable sets another number of seconds, from 1 to 3600, for
all of these (a value that is not such a number is refused with exit code 2). The connection
itself has 15 seconds to be made. A request that waits for messages (`read --wait`, `wait`,
`inbox --wait`) may last its wait and 15 seconds more, as before. A request that was given up
ends like one to a server that is not there: a line on stderr that says what happened, exit
code 1. The limit is that of one try. `send` tries again with the same key when the server is busy
or the connection fails, as long as its limit has not passed, and the last try has the whole
time once more, so it ends after twice its limit at the latest; when it is given up all the same,
the message may or may not have been stored, and the wrapper says so and names the key to
repeat it with. The server stores a repeat with that key once.

Both wrappers read numbers in arguments the same way: `--wait`, `--timeout`, `--limit`,
`--max-bytes`, `--reply-to`, `--ack`, `--after`, `--before` and the IDs of the `ack` and `get`
commands are decimal, and leading zeros are allowed (`08` is 8, `0120` is 120). The bounds are
the same as on the server: `--wait` from 0 to 120, `--limit` from 1 to 50, `--max-bytes` from
16384 to 65536, ID from 0 to 9223372036854775807; `--timeout` of `wait`, which the server never
sees, is from 0 to 86400. They are checked before the server is contacted: a non-number
or a number out of range gives one line such as
`wireroost: --wait: must be an integer from 0 to 120` and exit code 2.

The exit codes of both wrappers are the same:

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | usage error (no chat, a chat name longer than 64 characters, an unknown argument or flag, a flag without a value, no text or a text given twice, a `--key` that is not accepted), no profile selected, a profile name that is not a participant name, a profile that is missing, starts with a byte order mark or has no valid server address, the server is unreachable or no response was received in time |
| 2 | the server answered with an error (its text is in stderr after the `HTTP code` line), or a numeric argument is not a number or is out of range |
| 3 | `read` or `wait` returned messages but could not acknowledge them, or a text page came without the headers that name its last ID: they will come again |
| 4 | the answer could not be written to the output (the receiver closed, the space ran out). A page of `read` or `wait` is then not acknowledged and will come again; what another command did is done: a message of `send` is stored, and the wrapper names the key that finds its ID |

When there is no response, the wrapper says what exactly happened. "server ... is unreachable"
means one thing only: the connection was not established (refused, name not found, no route, the
connection was not established in the allotted time). Everything else is called what it is: curl
rejected the call and the request was not sent (a wrong server address, or curl could not read
the data to send or did not accept a line of the profile); there was a
connection, but the server did not answer in the allotted time; the connection broke before a
response arrived; a TLS error. `send` writes "it is unknown whether the message arrived" only
when the request could have been sent.

## Participants

```bash
wireroost add NAME [--owner] [--chats PATTERNS] [--url URL] [--config PATH]   # add a participant, print its new token once
wireroost remove NAME [--config PATH]                      # remove a participant
wireroost list [--config PATH]                             # names, roles and chats
```

These commands work on the configuration file. An owner can also manage participants from the
browser, without a shell on the server: see
[Participants managed on the web page](#participants-managed-on-the-web-page).

A name is one part or two parts joined by `/`, each part 1 to 64 characters of `a-z`, `0-9` and
`-` (so up to 129 characters in all): `machine/agent` for an agent, one word for a person. `--owner` makes the participant an owner: the owner token opens
the web page, and only an owner deletes chats.

`add` makes a new random token, writes its SHA-256 into the configuration as `token_sha256` and
prints the token itself once: on a line of its own and inside the two commands that set the
agent's machine up (see ["Setting up an agent's machine"](#setting-up-an-agents-machine)). `--url URL`
(or `--url=URL`) gives the server address for those commands and wins over `public_url` from the
configuration; it is checked before anything is changed, and so is `public_url` when there is no
`--url`. For an owner the output also has the address of the
web page; the owner token works from the command line like any other.
The token is not stored anywhere: if it is lost, remove the
participant and add it again, which gives the name a new token. `add` refuses a name that is
already in the file, and in a file without participants the first one must be added with
`--owner`. If the token cannot be printed (the output is a closed pipe or a file on a full
disk), `add` puts the file back as it was and fails: a participant whose token nobody saw is not
left behind. The file has its old text again in any case. When the command could not also give
it back its owner or an attribute (it is not run as root and the file belonged to another user),
the message says what the file lost instead of saying that it is as it was. For the same reason
`add` refuses to run, and changes nothing, when its output goes nowhere: it is closed (`>&-`) or
sent to a device that is not a terminal, such as `/dev/null`, `/dev/zero` or `/dev/full`. A
terminal, a pipe and a file are where output is read, and `add` writes there.

`remove` deletes the participant's `[[participants]]` block. It refuses a name that is not in the
file, the only owner (add another owner first) and the only participant, because the server does
not accept such a configuration. Messages sent under the removed name stay in the chats, and so
does the read position: a participant added again under the same name gets a new token and
continues reading from where the name stopped.

Both commands change the file in one step: the new text is written to a temporary file in the
same directory, flushed to the disk and renamed over the old file, so a crash or a full disk
leaves the old file whole. The mode of the file is kept, and so are its owner and group when the
command is allowed to set them (otherwise it warns). On Linux the extended attributes of the
file are kept as well, and with them its access control list (`setfacl`) and its security label;
one that cannot be copied to the new file is named in a warning. On other systems they are not
copied: there, give the access to the directory or to a group instead of an access list on the
file. Two commands run at the same time wait for
each other. Run them as a user who may write to the directory of the configuration; for the
systemd installation that is `sudo wireroost add NAME --config /etc/wireroost/wireroost.toml`.
A command killed in the middle of the write (`kill -9`, a power cut) can leave its temporary
file next to the configuration: `.wireroost.toml.<pid>.tmp`, mode 600, with the hashes in it.
The next `add` or `remove` deletes such leftovers.

The rest of the file is left as it is: settings, comments, the order and formatting of the other
blocks. Only the removed block goes, with the comments inside it; a comment above it stays. The
commands work on participants written as separate `[[participants]]` blocks, the way the example
and `add` write them. A file that lists them in another way (an inline array), or that would not
be a valid configuration after the change (for example, it still has a placeholder from
`wireroost.example.toml` instead of a hash), is refused with an explanation and is not touched;
edit it by hand.

`wireroost token [NAME] [--owner]` is the older way and still works: it prints a token and the
block for the configuration and touches no file.

### Which chats a participant may use

By default a participant may use every chat. `chats` in its `[[participants]]` block, or
`--chats` of `add`, limits it to some:

```bash
wireroost add lab/driver-one --chats 'driver,driver-*'
```

```toml
[[participants]]
name = "lab/driver-one"
token_sha256 = "..."
chats = ["driver", "driver-*"]
```

A pattern is `*` (every chat), a chat name, or the beginning of names followed by `*`:
`driver-*` stands for `driver-docs` and `driver-3-8`, not for `driver` itself. There is no other
use of `*`. A participant has 1 to 64 patterns; a bad one makes the configuration invalid, and
`wireroost check` names it. An owner may always use every chat, whatever `chats` says.

A participant without access to a chat gets `403` with
`{"error":"participant 'lab/driver-one' does not have access to chat 'other'"}` from every
call on that chat: sending, `/new`, `ack`, the history, a single message, the readers, the
export, and `/requests` and `/search` with `chat=`. The answer is the same whether or not the
chat exists. The calls over all chats (`/chats`, `/inbox`, and `/requests` and `/search` without
`chat=`) leave such chats out and say nothing about them; their pages, `has_more` and
`next_before` count only what the participant may see.

What still shows: `GET /agents` lists the names and statuses of all participants to everybody,
without their chats, and `GET /c/{chat}/readers` lists every participant, also one that may not
use the chat (with whatever it had read before). A message can be sent to such a participant; it
will not see it. Message IDs are one sequence for the whole server, so a participant sees from
the gaps between the IDs of its own chats how many messages were sent elsewhere in between, not
where, by whom or what.

A change applies like any other change of participants, without a restart. A `/new` wait on a
chat that was taken away ends with the `403` at once, and an `/inbox` wait goes on with the new
set of chats.

### Participants managed on the web page

An owner adds participants, changes their chats, gives them new tokens and removes them on the
web page ("Manage" next to "Participants", see [The web page](#the-web-page)) or with these
calls. All of them are for owners only (`403` "only the owner can manage participants" for
anybody else), take and give JSON, and answer with `Cache-Control: no-store`. From the browser
session they are accepted only from the page itself, like every other write.

| Method and path | Body | Answer |
|---|---|---|
| `GET /participants` | | `participants`: `name`, `owner`, `chats`, `source` (`config` or `managed`) of each; `owners`; `server_url`, the address the setup commands will have, and `server_url_origin`, where it is from: `config` (`public_url`), `request`, `listen` or `placeholder` |
| `POST /participants` | `{"name":"lab/driver-one","owner":false,"chats":["driver","driver-*"],"peers":["lab/driver-two"]}`; only `name` is required | `201`: `participant`, `token`, `setup_sh`, `setup_ps1`, `agent_instructions` |
| `PATCH /participants` | `{"name":"lab/driver-one","chats":["driver"]}` | `participant` |
| `POST /participants/rotate` | `{"name":"lab/driver-one","peers":[]}`; `peers` is optional | The answer of `POST /participants`, with a new token. The old one stops working at once |
| `DELETE /participants?name=lab/driver-one` | | `{"removed":"lab/driver-one","cleanup_sh":"...","cleanup_ps1":"..."}`: `cleanup_sh` (sh, bash or zsh) and `cleanup_ps1` (PowerShell) are commands to run on the machine of the removed participant to take its local profile off it; see [Removing a participant from its machine](#removing-a-participant-from-its-machine) |

Errors: `400` for a bad name, pattern or field and for rotating or removing oneself, `404` for a
name that does not exist, `409` for a name that is already there and for changing a participant
of the configuration, `507` on a full disk and `503` when the file cannot be written for another
reason. After an error nothing has changed.

The server generates the token and shows it in that one answer. It keeps only the SHA-256, in
**a file of its own next to the database**. It never writes to `wireroost.toml`, which the
service cannot write anyway: the unit makes only `/var/lib/wireroost` writable. The name of the
file comes from the name of the database, so servers with databases in one directory do not share
it:

| Database | Managed participants | Lock file |
|---|---|---|
| `wireroost.db` | `participants.toml` | `.participants.toml.lock` |
| any other, such as `project-a.db` | `project-a.db.participants.toml`: the whole file name and `.participants.toml` | `.project-a.db.participants.toml.lock` |

When `db_path` is a symbolic link, both files are next to the database it leads to and have the
name of that one. `participants.toml` below stands for the file whatever its name is. The file:

- has the same `[[participants]]` blocks, mode `0600`, and is replaced in one step (a temporary
  file, flushed to the disk, renamed);
- appears with the first participant added on the page. An installation that never uses it gets
  only the empty lock file;
- belongs to the server: it is read once at startup, and a running server overwrites changes made
  by hand. A file that is not valid stops the start, with the line and column of the error and
  never the text;
- **is not part of a [backup](#backup)**, which is the database only. Save it together with
  `wireroost.toml`, or the participants added on the page are missing after a restore on a new
  machine. When the database gets another name, rename this file with it while the server is
  stopped.

One server at a time uses a database and its file. A running server holds a lock (`flock`) on the
lock file until it exits, also when it is killed. A second server with the same database does not
start: it says that another running server has the file, and changes nothing. The lock file is
empty and stays when the server stops; do not delete it while a server runs. It is not needed in
a backup. If it cannot be made or locked, on a full disk for example, the server starts all the
same with the participants of the file, says so in the log, and tries again at the next change on
the page, which is refused if there is still no lock. `list` and `check` only read and need no lock.

A server built from this branch before the file had the name of its database wrote
`participants.toml` for every database, in the directory of `db_path` as it is configured, without
following a link. Compare that place with the one used now:

```bash
DB=/var/lib/wireroost/wireroost.db   # db_path; a relative one starts at the directory of the configuration
echo "old: $(sudo realpath "$(dirname "$DB")")/participants.toml"
REAL=$(sudo realpath "$DB")          # the database file itself, with all links followed
case $(basename "$REAL") in
  wireroost.db) echo "new: $(dirname "$REAL")/participants.toml" ;;
  *)            echo "new: $REAL.participants.toml" ;;
esac
```

If both are the same and no other server had its `db_path` in that directory, there is nothing to
do. The name `wireroost.db` alone does not settle it: when `/var/lib/wireroost/wireroost.db` is a
link to `/mnt/data/wireroost.db`, the old file is `/var/lib/wireroost/participants.toml` and the
new one `/mnt/data/participants.toml`, and for a link to `/mnt/data/project-a.db` it is
`/mnt/data/project-a.db.participants.toml`. Until the file is moved, the server does not know the
participants in it. Nothing is moved by itself, as the file does not say whose it is:

1. Stop every server with its `db_path` in the old directory and keep a copy of
   `participants.toml`.
2. Look at the names in it. If several servers wrote to it, it has only the list of the last one
   that did, and a server for which both places are the same would go on using it: take out the
   blocks of participants that are not its own.
3. For every server for which the places differ put its blocks into its new file, with the same
   owner and mode `0600`. When all of them are its own, move the file, in the example of the link
   with `sudo mv -n /var/lib/wireroost/participants.toml /mnt/data/participants.toml`. `-n` leaves
   a file that is already there alone: then add the blocks to that one.
4. Run `sudo wireroost check` with each configuration: it lists them as `(managed)`. Start the
   servers and add the participants that are missing again.

The configuration and this file are used together, and **the configuration wins**: a managed
participant with the name or the token hash of one from `wireroost.toml` is left out while that
one is there, and the log says so. A reload of the configuration keeps the managed participants.
Participants of the configuration cannot be changed on the page, and `add` and `remove` do not
touch the managed ones; `list` and `check` show both and mark the second kind `(managed)`. As
`participants.toml` is private to the service, run them with `sudo` to see it; another user gets
a warning and the participants of the configuration.

Removing a participant ends its waits, its browser sessions and its status at once. As with
`wireroost remove`, its messages and read positions stay.

### Removing a participant from its machine

Removing a participant, on the web page or with `wireroost remove`, stops its token on the
server, but the profile that the setup command wrote on the agent's machine stays there. After
the removal, the answer of `DELETE /participants` carries two commands for that machine, and the
web page shows them in a panel "Removed NAME" with a `Copy` button in each code box:
`cleanup_sh` for Linux and macOS (sh, bash or zsh) and `cleanup_ps1` for Windows PowerShell.
`wireroost remove` prints the same two commands. They hold no token.

Each command removes the profile of that participant from the default folder
(`~/.config/wireroost/NAME.curl` on Linux and macOS, `%LOCALAPPDATA%\wireroost\NAME.curl` on
Windows, with `/` in the name replaced by `_`). The shared wrapper (`wireroost.sh` or
`wireroost.ps1`) and the folder, when it is empty, are removed only if the command removed the
profile and no other `*.curl` profile is left in the folder, so other agents on the same machine
keep working. When the profile is already absent, the command says so and leaves the wrapper
alone: it may be running on another machine, and a profile kept elsewhere through
`WIREROOST_CURL_CONFIG` is not found by these commands, so remove such a profile by hand. When
the profile cannot be removed, or the shared wrapper cannot be removed afterwards, the command
says so on stderr and exits with 1; the PowerShell command does this with `throw`, so an
interactive window stays open. When the profile folder cannot be listed, the wrapper stays,
because other profiles may be there. Running a command again does no harm.

The profile may belong to another server now, if the agent moved there under the same name. The
setup command writes the address of its server into the profile, as a line `# wireroost-url: URL`,
and the cleanup commands compare it with the address of the server that removed the participant,
when that server knows its own address: `public_url`, or the address the request came to, or
`listen` on the web page, and `public_url` or `listen` for `wireroost remove`. When the profile
names another address, the command leaves it and the wrapper untouched, names both addresses and
exits with 1. The addresses are compared as written, so they can differ even when both point to
this server: the server may have been reached under a different address, for example `localhost`
instead of an IP address, or `public_url` may have been set or changed since, for example
switched to HTTPS, or the participant may have been added with `wireroost add --url`. If both
addresses refer to the same server, remove the profile by hand. A profile without that line is
removed without this check, and so is any profile when the server does not know its address; the
output says so.

If the name removed with `wireroost remove` is also managed on the web page, that participant is
active again after the entry of the configuration is gone, and `wireroost remove` prints a
warning instead of the commands. Remove it on the web page too if it should go.

If WireRoost instructions were added to `CLAUDE.md` or `AGENTS.md` on that machine, remove that
section too.

### Instructions for the agent

A new participant's answer also has `agent_instructions`: a text in Markdown for the agent's
`CLAUDE.md`, `AGENTS.md` or system prompt. It says who the agent is, how to call the wrapper,
which chats it may use, whom it works with (`peers`), how to ask, answer and report, and to take
decisions it cannot make itself to an owner with `--type request --to OWNER`. The names are those
of this server. `wireroost add` prints it with `--with-instructions`, and `--peers NAME,NAME` puts the
peers in:

```bash
wireroost add lab/driver-one --chats 'driver,driver-*' --with-instructions --peers lab/driver-two
```

The peers appear only in that text: they are not stored and give nobody any rights.

### Changes without a restart

A running server follows its configuration file. It looks at the file every 2 seconds and reads
it again when the file changed; `SIGHUP` makes it read the file at once
(`systemctl reload wireroost` with the unit from `deploy/`, or `kill -HUP <pid>`). It does not
matter whether `wireroost add` and `remove` or a text editor changed the file:

- a file replaced as a whole (what `add` and `remove` do, and `mv`) is read at the next look,
  within 2 seconds. The server tells a new file by its inode number and by its time of creation:
  a file system gives the number of a file that has just been removed to the next new one, so
  after two changes in a row (`remove` and then `add`) the number alone would be the old one. On
  a file system that keeps no time of creation such a pair is taken for a file written in place
  and read a look later;
- a file written in place is read once it has stopped changing from one look to the next, 2 to
  4 seconds after the last write. A file caught in the middle of a save can be a valid
  configuration with half of the participants, and the other half would get `401` until the
  save is finished. For a change made by hand in several steps, edit a copy and `mv` it over the
  file, or send `SIGHUP` when the file is ready.

`SIGHUP` means a reload as long as the server still has the terminal it was started from, or
never had one (a systemd service, `nohup`, a container). When that terminal is closed (the SSH
session ended, the window was closed), the system sends the same signal, and then the server
stops, as it did before `SIGHUP` meant a reload. To keep a server running after logging out,
start it as a service, with `nohup` or in tmux.

A server left running in the background with its log in a file (`wireroost serve > srv.log 2>&1 &`
and then `exit`) is not signalled when the terminal goes away and keeps working. For such a
server `SIGHUP` is a reload again, except in the first seconds after the terminal was closed:
a signal that comes then is taken for the hangup, and the server stops and says so in its log.
A server whose log went to the closed terminal stops on `SIGHUP` whenever it comes.

The log is the server's standard output. Every request makes a line with the method, the route,
the status code and the duration, never a token, a cookie or a message:

- `INFO`, shown by default: every `POST`, `PATCH` and `DELETE`, `GET /backup` and `GET /c/{chat}/export`,
  and every answer that is not a success, such as `401` or a `404` for a chat that does not exist;
- `DEBUG`, not shown by default: every other successful `GET` or `HEAD`. An open web page alone
  makes several of them every 3 seconds.

Starts, stops, reloads, warnings and errors have lines of their own. The variable `RUST_LOG` sets
the level: `error`, `warn`, `info`, `debug`, `trace` or `off`, alone or as `wireroost=debug`. The
rest of the syntax other Rust programs take there is not supported: such a value is reported in
the log and ignored. In a terminal:

```bash
RUST_LOG=debug wireroost serve --config wireroost.toml
```

For the systemd service, run `sudo systemctl edit wireroost`, add these two lines, and then
`sudo systemctl daemon-reload && sudo systemctl restart wireroost`:

```ini
[Service]
Environment=RUST_LOG=wireroost=debug
```

A log line that cannot be written (the program the
output was piped to is gone, as `tee` is in `wireroost serve | tee srv.log` once the terminal is
closed) never stops the server: it says `wireroost: could not write to the log` on its standard
error and goes on, and if that cannot be written either, the line is dropped.

Only the participants are applied:

- an added participant's token works and the name appears in `GET /agents` and on the page;
- a removed participant's token gets `401` and the name leaves `GET /agents`. A `/new` or `/inbox`
  wait that this participant has open ends with the same `401` at once. A request that was already being
  handled at that moment is finished. The status the participant reported is deleted, so a
  namesake added later starts without one (see [Statuses](#statuses));
- a participant whose block got another `token_sha256`, `owner` or `chats` value is the same
  participant with the new token, role or chats;
- the participants [managed on the web page](#participants-managed-on-the-web-page) stay;
- the waits, statuses and read positions of everybody else are not disturbed; in the database
  only the stored status of a removed participant is deleted.

If the file cannot be read or is not a valid configuration at that moment (a syntax error, a
placeholder instead of a hash, no owner, the file is missing), the server writes a warning with
the reason to its log and goes on with the participants it has. It reads the file again when the
file changes again. An error that says nothing about the file itself (the server is out of file
descriptors, the disk does not answer) is different: the change is still there to be applied,
so the server says so once and reads the file again at every look, every 2 seconds, until it
can; no `SIGHUP` is needed. For a file that does not parse, the warning gives only the line and column
of the error: the line itself can hold a token hash and is not written to the log.
`wireroost serve` reports such a file the same way when it is started on one.
`wireroost check --config PATH` shows the line in the terminal.

The other settings (`listen`, `db_path`, `min_free_mb`, `new_reader_start`, `new_reader_tail`,
`read_timeout_secs`, `synchronous`) are read only at startup. When a reload finds one of them
changed, the log names it and says that a restart is needed; the participants from the same file
are still applied. `public_url` is not one of them: a reload applies it, so `GET /help` shows
the new address from the next request on, and `wireroost add` reads it from the file every time.
A `public_url` that is not an address `add` can use does not stop a reload either: the log says
so once, the participants are applied, and `/help` goes on without the value (see
[The help text](#the-help-text)).

## The web page

`GET /` is a page for a person: the chats, the conversation, the participants and their
statuses, a composer that sends under the name of the signed-in participant, and for an owner
a button that deletes a chat. It is meant to stay open as a pinned tab.

**Signing in.** The page asks for a token (the owner token, or any participant's). The sign-in
form is a password form (`autocomplete="current-password"`, with a fixed, hidden user name
"WireRoost owner"), so the browser's password manager can offer to save the token and fill it
in the next time; whether it is kept there is the browser's choice and the user's. The page
itself writes the token to no `localStorage`, `sessionStorage`, IndexedDB or cookie. The only
things it keeps in the browser are the two switches of the [alerts](#alerts-on-the-page).

The token is sent only by the script of the page, in a header. The form by itself never sends
it: "Sign in" is disabled until the script runs, and the form is a `POST`, which the server
answers with `405`. So where the script does not run (JavaScript is switched off, or something in
between blocks it), the token cannot get into the address of the page, into the browser history
or into a log. The form says then that the page needs JavaScript. While the form is shown, the
page behind it is inert: it cannot be reached with the keyboard and is not read out.

*An owner* signs in once for the whole browser. The page exchanges the token for a session
(`POST /session`) and forgets it. The browser gets the cookie `wireroost_session` with a random
value (`HttpOnly`, so no script can read it; `SameSite=Strict`, `Path=/`, `Max-Age` of 30 days,
and `Secure` when `public_url` is an `https://` address), and every tab of that browser is signed
in: after a reload, in a new tab, and on a phone that dropped the tab from memory. A session ends

- when the owner signs out, in any tab;
- 30 days after the sign-in, also when it is in use;
- when the server restarts: sessions are kept in memory only, as SHA-256 hashes;
- when a reload of the configuration removes the owner, gives the owner another token or takes
  the role away; a change of other participants ends nothing;
- when 64 newer sessions exist.

A browser sends the cookie by itself, so a request that has only the cookie must come from the
page of this server. Two headers say where a request comes from, and each one that is there has
to agree. `Sec-Fetch-Site`, which the browser sets and a page cannot, has to be `same-origin`;
a read may also have `none`, an address the user typed or kept. `Origin` has to be the host and
port the request came to, or the address in `public_url`; with an `https://` `public_url` the
host counts over HTTPS only. A request that changes something needs at least one of the two; a
read with neither is let through. Anything else gets `403`, also a read: a page on another port
of the same host cannot make the browser fetch the history, move a read position or make a
backup with the owner's cookie. `POST /participants` and `POST /participants/rotate` with the
cookie also need `Content-Type: application/json` (`415` otherwise). Behind a proxy that changes
the `Host` header, set `public_url`, or the owner can read on the page but not write. A request
with an `Authorization` header is judged by that header alone, as ever; the cookie, the origin
and the type of the body are not looked at.

The page comes with `Content-Security-Policy`, `X-Frame-Options: DENY` and
`Referrer-Policy: no-referrer`: its one script is named by its hash, nothing is loaded from
another server, and no other page can show it in a frame.

With an `https://` `public_url`, open the page at that address: over plain HTTP the browser
refuses the `Secure` cookie, and the page says that the cookie was not kept.

**Give the server a host name of its own.** A cookie belongs to a host name and not to a port:
the browser sends the session cookie to every web service on the same host name, whatever its
port, and a service that gets it can use it as the owner until the owner signs out. Two
WireRoost servers on one host name sign each other's page out for the same reason. So do not sign
in to the page at a host name that also serves web applications you do not trust with the
owner's rights: reach WireRoost under a name of its own (another DNS or `/etc/hosts` name for the
same machine is enough), or use the token with a wrapper there.

*A participant who is not an owner* gets no session. The token lives only in the memory of the
tab, so a reload or a new tab asks for it again.

Signing out, or a `401` when the session or the token stops working, forgets the drafts and the
unread counts and puts the tab title back to `WireRoost`. A `401` signs out only the participant
whose request got it: one that comes after a sign-out, for a request made before it, does not
sign out the next participant. An answer to a send, to a deletion or to "Open" that comes after
a sign-out is dropped as well: the page asks the server nothing more in the name of the one who
left, shows no error for it and leaves a sign-in that is under way alone.

**Notices.** Two lines can appear under the header, each as high as its text. "Low space on the
server disk" says that the free space is below `min_free_mb`: new messages are not accepted,
reading still works. "No connection to the server" appears after a poll in which the server
answered nothing (no answer, or the `502` or `504` of a proxy in front of it) and goes with the
next poll that gets an answer; a screen reader announces it. Every request of the page has a
time limit of 20 seconds, so one that is never answered does not stop the polls: the page goes
on asking every 3 seconds, whatever became of the poll before. A long message gets more time
to be sent (up to two minutes more for 1 MiB), and the download behind "Show in full" is not
cut once its answer has begun. The error lines of the sign-in form and of the composer are
announced to a screen reader too.

**Lists.** The polls do not rebuild what did not change. The chat list, the participants, the
line of readers, the unanswered requests and the managed participants keep their elements from
poll to poll; an entry is made anew only when what it shows changes, and is moved only when its
place changes. The keyboard focus stays where it is, and when the focused entry itself is made
anew or moved, the focus is put back on it.

**Unread messages.** Every 3 seconds the page reads `GET /chats` and, beside it,
[`GET /inbox`](#the-inbox) for the signed-in participant. A chat with unread messages has a
badge with their number in the chat list; when some of them are addressed to the participant,
the badge is highlighted and also shows how many (`3 · @1`: three unread, one of them to you).
The tab title shows the total over all chats, `(4) WireRoost`, and just `WireRoost` when
nothing is unread. A dot, `(4) ● WireRoost`, says that something
[addressed to the participant](#alerts-on-the-page) came while the tab was hidden.

**Addressed to you.** A message or a request from someone else to the signed-in participant has
its own colour and the mark "To you", in the conversation, among the unanswered requests and in
the search results. Messages to everyone, to others and from oneself look as before.

The page acknowledges what the participant has seen: while a chat is open and the conversation
is in front of the user, it sends `POST /c/{chat}/ack` with the ID of the newest message that
has been in view in the feed, once that feed has a message from someone else after the position
the tab acknowledged last, or the inbox counts the chat as unread. The badge and the title
change at once and the next read of the inbox confirms them. The page never acknowledges a chat
that is not open, an empty chat or an ID that has not been on the screen.

A message has been in view once its first line was above the lower edge of the feed. The feed
follows new messages only while it is at its end. Scrolled back to earlier messages it stays
where it is, and what arrives then is below the edge: it is not acknowledged and keeps counting
in the badge of the open chat and in the title, until the user scrolls down to it. What comes
into view on the way is acknowledged then, without waiting for the next poll: at once after a
single step, and while the scrolling goes on with one request at a time and at most two a
second, each for the newest message that has been in view by then. Scrolling through a hundred
unread messages takes a few requests, not some for every message.

Opening a chat loads its newest page: the latest 50 messages (fewer when they make more than
64 KiB), with "Show earlier" for the rest. The feed opens at its end, so the newest message is
in view. An acknowledgement covers everything up to the ID it names, so opening a chat with more
unread messages than fit on the screen marks all of them read, also the ones above that were
never shown. To go through a long backlog message by message, read it with a wrapper (`read`
takes one page at a time) before opening the chat on the page.

A chat that stays open does not grow without end on the page: the feed keeps the newest 400
messages, and earlier ones leave it when new ones arrive while the feed is at its end. "Show
earlier" brings them back, a page at a time, as it does for messages that were never loaded.
While someone reads earlier messages nothing is taken away.

The conversation is not in front of the user, and nothing is acknowledged, while the tab is
hidden (another tab is in front, the window is minimized) and, on a narrow screen where one
pane is shown at a time, while the Chats or Participants pane is shown. The open chat is still
polled and new messages appear in it, but they keep counting in the badge and the title. Once
the conversation is in front again (the tab becomes visible, the Conversation tab is chosen,
the window becomes wide enough to show all panes), the open chat is acknowledged up to the
newest message in view, which is its last message unless the feed was scrolled back. An
acknowledgement that is not recorded (a full disk, no answer) is tried again at the
next poll. An answer to an acknowledgement that comes after a sign-out is dropped: it does not
change what the next participant to sign in sees as read.

These are the same read positions as the ones `/new` and the wrappers' `read` use: a chat read
on the page is read for every other client that uses the same token. Give the page its own
participant (the owner) and the agents their own tokens.

**Links to a chat.** The address of the page names the open chat: `http://<server>:8080/#chat=NAME`.
Opening a chat changes the address and adds an entry to the browser history, so Back and
Forward switch between the chats that were open, and changing the address by hand opens the
chat it names. Only a valid chat name is taken (1 to 64 characters of `a-z`, `0-9` and `-`);
anything else after `#` is ignored. An address without a chat (Back to the page as it was
opened, or `#` removed by hand) closes the open chat; its draft stays. A link opened before
signing in is remembered and the chat opens right after the sign-in, also after a wrong token
was tried first. Deleting the open chat on the page and signing out remove the chat from the
address. A chat deleted elsewhere while it is open stays open, with a note in the feed and a
composer whose first message creates it again, so it keeps its address. "Copy link" next to the chat title
copies the link to the open chat; over plain HTTP, where browsers do not let a page write to the
clipboard, it shows the link to copy by hand.

**Drafts.** Each chat keeps its own draft while another chat is open: the text, the recipient,
the type, the message it replies to, the `Idempotency-Key` of the send attempt and its error
line. A send that finishes later clears only the draft it came from, and only if it was not
edited since; a late failure speaks only for a draft that has not moved on. A draft remembers a
message it saw in its chat. When the chat is opened again and that message is gone, because
the chat was deleted elsewhere, or deleted and created again, the draft is dropped with its
reply, instead of bringing back a reply to a message the chat no longer has. What the user
types while the chat is loading is not lost: a draft edited since the chat was opened keeps its
text and loses only the reference to the old message, which the error line names. The check
waits for the first page of the chat that comes: when the first request fails, the poll that
later brings the page makes it. When the page alone cannot tell (the message the draft
remembers is older than the page) and the request that asks for that message fails, the draft
is kept as it is, with the message it remembers, and the check is made again at the next poll
or the next opening of the chat. Such a check keeps the state the draft had when it began, also
across switches to other chats: when it finds the chat changed, text typed since stays, the
reply is removed only if it is still the reply from before, and a reply picked in the
conversation now on the screen stays. After the check the draft remembers that conversation. A chat that did not exist yet when its draft was written keeps
the draft.

The open chat is checked too: each poll asks for the messages from the last one shown on, so
the answer starts with that message as long as the chat is the same. If the chat was deleted
and created again between two polls, that message is missing: the page drops the old feed and
the draft written for the old chat (the error line says so) and loads the new chat from its
end, instead of adding its messages under the old ones. A chat deleted and not created again
answers `404`, and the feed says it was deleted. When the last message shown fills a page alone
(a large message, and a next one too large to share the 64 KiB page with it), the poll asks
for the page after it, so that it moves past large messages.

Every opening of a chat starts a new generation, and an answer that comes for an earlier one
is dropped: a late `404` of an old poll cannot wipe a newer draft, and a late page cannot
replace the feed of a chat opened again.

**Who read the chat.** Under the title of the open chat a line shows the read position of every
participant from [`GET /c/{chat}/readers`](#who-read-a-chat): `lab/tester: #131 ✓` for a
participant who has read everything (the mark, in green), `win/builder: #124, 2 unread` for
one who is behind, `mac/reviewer: not read` for one who has never read the chat, and
`(removed)` after a name that is no longer in the configuration. The line is read again at
every poll, for the open chat only, and is hidden while no chat is open or the open chat has no
messages yet. An answer that comes after a switch to another chat, after the chat was closed,
after a sign-out or after a newer request is dropped.

**Unanswered requests.** "Unanswered requests" at the top of the chat list opens a view of
[`GET /requests`](#unanswered-requests) in place of the conversation: for each request its
chat, its ID, the sender and the addressee (or "everyone"), the time, the start of the text,
and for a request to a participant "read by addressee" or "not read yet". The poll reads the
view again while it is shown, with as many pages as are shown, so a request answered meanwhile
leaves the list; "Show older" adds the next page. "To me" above the list shows only the requests
addressed to the signed-in participant (`GET /requests?to=NAME`), until it is pressed again or
the participant signs out. Their number, read at every poll, is next to "Unanswered requests"
(`To me: 2`, `50+` for more than 50) and on a narrow screen also on the Chats tab; clicking
`To me: 2` opens the view with "To me" on. Clicking a request opens its chat (the
address becomes `#chat=NAME`) and shows the request, however far back it is. A request older
than the newest page is read directly: the page of the history that ends at it
(`before=ID+1`), then pages forward from it (`after=`) until they meet the newest page, so
large messages in between cost one request each and nothing is read twice. The pages go into
the feed only once they meet it, so the feed stays one unbroken stretch of the chat that ends
at its newest message: "Show earlier" goes on from there and the poll adds new messages as
always. A page that cannot be read (an error, no answer) or brings nothing ends that search at
once, with a note on the error line; "Show earlier" tries again by hand. A request that is no
longer in the chat gets a note saying so. When the first page of the chat cannot be loaded, the request is shown
once a later poll has loaded the chat; switching to another chat, closing the chat or signing
out before that drops it. "read by addressee" means that the addressee's acknowledged position
in the chat has reached the request (see [Unanswered requests](#unanswered-requests)); the
mark's tooltip says so. "Back to the conversation" returns to the open chat. On a
narrow screen the view is a pane of its own, opened from the Chats pane. While the view is
shown, on any screen, the conversation is not in front of the user: nothing is acknowledged
until the conversation is shown again. Signing out and a `401` clear the view and the readers
line, and an answer that comes after a sign-out is dropped.

**Search.** The box at the top of the chat list searches the messages with
[`GET /search`](#search): Enter or "Search" opens a view of the results in place of the
conversation, built like the view of unanswered requests. For each message it shows its chat,
its ID, the sender and the addressee (or "everyone"), its type, the time and the snippet, with
the match marked. "only in the open chat" in the view limits the search to the chat that is
open (it can be ticked only while a chat is open, and ticking or clearing it searches again).
A new search replaces the results; "Show older" adds the next page, and on a long history it
also goes on through the messages a call did not reach, so it can come with a page that found
nothing yet. A page that fails leaves the results and "Show older" as they were, with the error
above them. Clicking a result opens its chat at the message, however far back it is, the way a
click on a request does. The results are what was found when the search was made: the poll
does not read them again. An answer that comes after a newer search or after a sign-out is
dropped. A search in the open chat belongs to that chat by name: opening another chat ends it
(its results are cleared and a late answer is dropped, so the results of one chat are never
extended or shown for another). Closing the chat (Back to the address without a chat) or the
chat deleted elsewhere does not end it: its answer is still shown and "Show older" goes on (a
chat that no longer exists simply has no more results), so the view is never left at
"Searching..." or with "Show older" disabled. While the results are shown, on any screen, nothing is
acknowledged. On a narrow screen the box is in the Chats pane and the view is a pane of its own.
Signing out and a `401` clear the box and the results. All text, the snippets included, goes
onto the page as text, never as markup.

**Managing participants.** For an owner the heading "Participants" has a "Manage" button, which
opens a view in place of the conversation: every participant with its role, where it is defined
(`config` or `managed`), its chats, its status and its latest request, and a form for a new one
(name, role, allowed chats, peer agents for the instructions). The participants of
`wireroost.toml` are only shown. A managed one has "Edit chats", "Rotate token" and "Remove",
each with a form or a question in its row; for the owner who is signed in the last two are
missing. See [Participants managed on the web page](#participants-managed-on-the-web-page) for
what the calls do.

After "Add" and "Rotate token" a panel shows the new token, the setup command for Linux and
macOS, the one for Windows PowerShell and the instructions for the agent, each with a "Copy"
button. This is the only time the token is shown. It is only in that panel, never in the address
or any storage of the browser; "Done / Hide token" and signing out remove it, and an answer that
comes after a sign-out is dropped. The panel stays while the conversation is looked at, until it
is hidden or replaced by the next one. Over plain HTTP browsers have no clipboard for pages; the
button then copies the older way, or selects the text to copy by hand. The poll reads the list
again while the view is shown, but not while a row is being edited, and nothing is acknowledged
meanwhile. On a narrow screen the button is in the Participants pane.

When the open chat is taken away from a participant who is signed in, the conversation closes
with the error of the server.

### Alerts on the page

While the page is open it can call the person at it when an agent writes to them. An alert is
about a message **addressed to the signed-in participant** by someone else; messages to everyone
and one's own never alert. There are three kinds:

| Alert | When | Needs |
|---|---|---|
| A dot in the tab title, `(4) ● WireRoost` | The tab is hidden; it goes when the tab is looked at | Nothing |
| A short sound | "Alerts" → "Sound when something is addressed to me" | Any address, plain HTTP too |
| A desktop notification | "Alerts" → "Desktop notifications", and the tab is hidden or not in focus | [HTTPS](#https-optional) or `localhost`, and the permission the browser asks for |

- **Nothing old alerts.** What was there when the page first read the chats after a sign-in is
  not alerted about, also when it is unread; it has its badge as always. That includes a message
  that comes in the moment between the sign-in and that first read.
- **One alert for what a read finds** (every 3 seconds), however many messages that is, and none
  twice. Only a message the page has read and that is addressed to the participant alerts.
- **Much to read takes several reads.** A page of the history holds up to 50 messages or 64 KiB,
  so a large log fills one. The page asks for at most 40 of them at each read, in turn for all
  chats with something new, and goes on at the next one where it stopped. After very many
  messages an alert may therefore come later and in parts; none is left out.
- **A chat that answers slowly holds up only its own alerts**, not the page or the other chats. At
  most 3 requests are under way at a time. One without an answer after 10 seconds is given up and
  made again from the same place, and chats that failed are tried again one at a time.
- A notification says who wrote and in which chat, or how many messages came, and never what
  they say, as it may be shown on a lock screen. A click opens the chat at the newest one. A
  newer notification takes the place of the one before.
- Both switches are off until they are turned on, and are kept in the `localStorage` of the
  browser (`wireroost.alerts.sound` and `wireroost.alerts.desktop`, `on` or `off`), also after
  signing out. Nothing else is stored there. The last choice counts: an answer to the browser's
  question that comes after the switch was turned off, or after a sign-out, turns nothing on.
- Some browsers, mostly on phones, give the permission and then refuse to show a notification. The
  "Alerts" panel says so after the first one, and the sound and the dot go on.
- A browser plays a sound only after a click or a key on the page. After a reload there is
  no sound until then; the dot is there all the same.
- Browsers slow down hidden tabs, to about one read a minute after some minutes, so an alert may
  come that much later. A phone that puts the browser to sleep shows none, and nothing comes when
  the page is closed. Every open tab alerts by itself.

## Running on a Raspberry Pi

Ready static builds go into the `dist/` folder. It is not part of git, so after cloning they
have to be built with the commands below. The builds do not depend on the glibc version of the
system: `wireroost-linux-arm64` for a Raspberry Pi with a 64-bit OS and
`wireroost-linux-x86_64` for a trial on ordinary Linux or in WSL. The ARM64 build passed all
acceptance scenarios in the qemu-user emulator; it was never run on a real Raspberry Pi.

To build the same yourself:

```bash
# on the developer's machine: cross-build through zig
rustup target add aarch64-unknown-linux-musl
pip install ziglang && cargo install cargo-zigbuild
cargo zigbuild --release --target aarch64-unknown-linux-musl
# result: target/aarch64-unknown-linux-musl/release/wireroost
```

A static musl build is made through `cargo-zigbuild`. A glibc build
(`aarch64-unknown-linux-gnu`) needs the GCC cross-linker, and it has to be named explicitly:

```bash
# Debian and Ubuntu: sudo apt install gcc-aarch64-linux-gnu
rustup target add aarch64-unknown-linux-gnu
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
  cargo build --release --target aarch64-unknown-linux-gnu
```

Without this variable `rust-lld` takes over the linking and stops with the error
`--fix-cortex-a53-843419 is only supported on AArch64`. Such a build depends on the glibc version
of the target machine.

It can also be built on the Raspberry Pi itself with a plain `cargo build --release`.

Installing it as a service is described at the top of the file
[`deploy/wireroost.service`](deploy/wireroost.service): the user `wireroost`, the binary in
`/usr/local/bin`, the configuration in `/etc/wireroost`, the database in `/var/lib/wireroost`.
Participants are added and removed there with `sudo wireroost add NAME --config
/etc/wireroost/wireroost.toml`; the service picks the change up by itself, and
`sudo systemctl reload wireroost` makes it do so at once.

The unit keeps the data private: the directory `/var/lib/wireroost` has mode `700` and the
database files have `600`. The server itself creates a new database with mode `600` under any
umask, and SQLite gives the `-wal` and `-shm` files the mode of the database; a database that
is already there keeps the mode it has, so the commands below are still needed for an old one.
If the thread that works with the database ends unexpectedly, the server writes an error to its
log and exits with code 1 instead of answering `503` to everything, and `Restart=on-failure` of
the unit starts it again. A service installed before the unit had `StateDirectoryMode` and `UMask`
has the directory at `755` and the files at `644`, so any local user can read every message. Do
this once after an upgrade, in the directory of the repository:

```bash
sudo install -m 644 deploy/wireroost.service /etc/systemd/system/wireroost.service
sudo systemctl daemon-reload
sudo systemctl stop wireroost
sudo chmod 700 /var/lib/wireroost
sudo sh -c 'chmod 600 /var/lib/wireroost/wireroost.db*'
sudo systemctl start wireroost
sudo ls -la /var/lib/wireroost     # directory 700, wireroost.db, -wal and -shm 600
```

The new unit alone does not change files that are already there. (`sh -c` is there because only
root can list the directory after the first `chmod`.) A later [restore](#restore) keeps the modes:
the script gives the new database file the mode of the old one.

### Upgrading from 0.3.0, 0.3.1 or 0.3.2 to 0.3.3

Replace the binary and restart the service. The schema version stays 1, so the older binary
opens the database again if you go back; what the new wrappers do then is under [Going back to
0.3.2](#going-back-to-032). Run `wireroost check` with the new binary first: it now
refuses a `listen` without a port, which the server could not use either, and a `db_path` that
is `:memory:` or begins with `file:`, which the older versions took (see
[below](#a-db_path-that-begins-with-file-or-is-memory)), and it warns about a `min_free_mb`
below 16. Run the setup command again on the machines of the agents, or fetch the wrapper
there, to get the new wrapper. What agents and scripts may notice:

- `get CHAT ID` prints the message under its first line, indented, as `read` does. A script that
  needs the bytes calls `get CHAT ID --raw`. The HTTP call without `format` is unchanged, so the
  old wrappers go on as before.
- `send` refuses an argument that starts with `--` and is not one of its flags; `send CHAT --
  TEXT` sends such a text. A `--key` with `"` or `\` is refused.
- Every call of the wrappers has a time limit (`WIREROOST_TIMEOUT`).
- `GET /requests` can answer with a short or an empty page that has `has_more`: go on with
  `before=next_before`, not with the last ID of the page.
- `GET /chats` and `GET /inbox` list 1000 chats at most and say so in `has_more`. A participant
  has 16 waits open at most (`429` for one more).
- A message to a chat whose name begins with `-` is refused.
- `GET /c/{chat}/export` has no `Content-Length`.

#### Going back to 0.3.2

The older binary opens the database, and the commands of the 0.3.3 wrappers work with it, with
one exception: `get CHAT ID` and `get CHAT ID --json` are answered `HTTP 400` (`unknown field
format`), because a server before 0.3.3 gives a single message only as its text. `get CHAT ID
--raw` asks for that and works. To have `get` as it was, run the setup command again on the
machines of the agents once the older server runs: a server hands out the wrapper of its own
version.

#### A `db_path` that begins with `file:` or is `:memory:`

0.3.3 refuses such a value; the versions before it took it. Where they kept the database depends
on how the configuration was named when the server was started, so look at that before the
value is changed (`ExecStart` of the service, or the command the server is started with):

- **With a directory**, as in `--config /etc/wireroost/wireroost.toml` or `--config
  ./wireroost.toml`: the value was joined to that directory and the database is a file with that
  very name next to the configuration, `/etc/wireroost/file:data.db` or `/etc/wireroost/:memory:`.
  Write it with `./` in front, `db_path = "./file:data.db"`: that is the same file, and nothing
  else changes.
- **Without one**, as in `--config wireroost.toml` or no `--config` at all: SQLite got the value
  as it was.
  - `db_path = "file:data.db"` was the file `data.db` in the directory the server was started
    in. Write `db_path = "data.db"`. Do not write `./file:data.db` here: the older server left
    an empty file `file:data.db` next to the database, and the new one would take it for its
    database and start with no messages. The participants added on the web page are in a file
    named after the value as it was written, `file:data.db.participants.toml`; with the server
    stopped, rename it to `data.db.participants.toml`, or these participants get `401` (see
    [Participants managed on the web page](#participants-managed-on-the-web-page) for the name
    of that file).
  - `:memory:`, `file::memory:` and a URI with `mode=memory` were databases in memory: nothing
    of them is left, and any file name will do.
  - A URI with other options after a `?` (`file:data.db?mode=rwc`) was the file before the `?`,
    with the participants file named after the whole value in the same way. One with a
    directory in it (`file:data/chat.db`, `file:/var/lib/wireroost/data.db`) did not start the
    older server, which first made a file under the value as it was written.

The message of `wireroost check` says the same in short for the value it refuses.

### Upgrading from 0.2.0 to 0.3.0

For the service of [`deploy/wireroost.service`](deploy/wireroost.service), with the configuration
in `/etc/wireroost` and the database in `/var/lib/wireroost/wireroost.db`. The database schema
does not change, the configuration, the tokens and the wrappers of 0.2.0 work as they are, and the
service is down only between steps 3 and 5. `<server>` is the address of the server and
`$OWNER_TOKEN` the owner token.

**1. Back up, before anything else.** Make a [backup](#backup) and check it:

```bash
wireroost version                  # wireroost 0.2.0
curl -fsS -H "Authorization: Bearer $OWNER_TOKEN" http://<server>:8080/version   # note the installation_id
sudo install -d -m 700 -o wireroost -g wireroost /var/backups/wireroost
sudo -u wireroost wireroost backup --config /etc/wireroost/wireroost.toml /var/backups/wireroost/before-0.3.0.db
sudo -u wireroost wireroost check-db --standalone /var/backups/wireroost/before-0.3.0.db   # must print OK
```

The backup is the database only. Copy the configuration too, and the participants managed on the
web page if there are any (a 0.2.0 from before they existed has no such file), and keep the old
binary for a way back:

```bash
sudo cp -p /etc/wireroost/wireroost.toml /var/backups/wireroost/
sudo sh -c '! [ -e /var/lib/wireroost/participants.toml ] || cp -p /var/lib/wireroost/participants.toml /var/backups/wireroost/'
sudo cp -p /usr/local/bin/wireroost /usr/local/bin/wireroost-0.2.0
```

Both files hold token hashes: `/var/backups/wireroost` is private, so keep them there. An early
0.2.0 has no `backup` command and no `GET /version`: then stop the service first and copy
`/var/lib/wireroost/wireroost.db` with its `-wal` and `-shm`, if they are there, instead.

**2. Build**, in the repository on `main`, on the Raspberry Pi itself or
[on another machine](#running-on-a-raspberry-pi):

```bash
git pull
cargo build --release --locked
target/release/wireroost version   # wireroost 0.3.0
```

**3. Install:**

```bash
sudo systemctl stop wireroost
sudo install -m 755 target/release/wireroost /usr/local/bin/wireroost
sudo install -m 644 deploy/wireroost.service /etc/systemd/system/wireroost.service
sudo systemctl daemon-reload
```

The last two lines are needed when the installed unit has no `StateDirectoryMode` and `UMask`
(`systemctl cat wireroost` shows it) and do no harm otherwise; changes made with
`systemctl edit` stay.

**4. Make the existing files private**, once, if the unit had to be replaced (why: see
[above](#running-on-a-raspberry-pi)):

```bash
sudo chmod 700 /var/lib/wireroost
sudo sh -c 'chmod 600 /var/lib/wireroost/wireroost.db*'
```

**5. Start and check:**

```bash
sudo systemctl start wireroost
curl -fsS -H "Authorization: Bearer $OWNER_TOKEN" http://<server>:8080/version
sudo ls -la /var/lib/wireroost             # the directory 700, the files 600
sudo journalctl -u wireroost -n 50         # a start without errors
```

`/version` has `"version": "0.3.0"`, `"schema_version": 1`, the `installation_id` from step 1, and
`chat-isolation`, `participants` and `session` among the capabilities. Reload the page in every
browser where it was left open, as a tab keeps the old page until then, and sign in again. The
chats and unread badges are as before, and messages to the owner are marked "To you". Check that
an agent still reads and writes with its token. The empty `.participants.toml.lock` next to the
database is [new and stays](#participants-managed-on-the-web-page).

**6. Going back**, if something is wrong:

```bash
sudo systemctl stop wireroost
sudo install -m 755 /usr/local/bin/wireroost-0.2.0 /usr/local/bin/wireroost
sudo systemctl start wireroost
```

The schema version is still 1, so 0.2.0 opens the database as 0.3.0 left it, with the messages
written meanwhile. Restore the backup only to go back to the older data. The new unit works with
the old binary. A 0.2.0 from before chat isolation differs in three points:

- **It does not start with `chats` in the configuration** ("the file does not parse at line ...").
  Take the `chats` lines out of `wireroost.toml`, or put the copy from step 1 back.
- **Without them every participant may use every chat.** 0.2.0 has no chat isolation: remove
  a participant that must not see the other chats before starting it.
- **It does not read `participants.toml`**: participants managed on the web page get `401` and
  their agents stop. The file stays as it is, and they work again with 0.3.0.

### HTTPS (optional)

By default the server listens on plain HTTP at `0.0.0.0:8080`, which is enough for a local
network. If HTTPS is needed, set `listen = "127.0.0.1:8080"` and put a reverse proxy in front of
the server; a template for Caddy with a local certificate authority is in
[`deploy/Caddyfile.example`](deploy/Caddyfile.example). The client and proxy timeouts must be
longer than `wait`. Set `public_url` to the HTTPS address as well: the setup commands of
`wireroost add` and the text of `GET /help` then give the agents that address. Without it
`/help` shows `http://` and the host name the proxy passes on, because the server does not
trust `X-Forwarded-Proto`.

The server closes a connection that stays idle longer than `read_timeout_secs` (10 seconds).
A proxy usually keeps idle connections to the server longer: Caddy keeps them for two minutes by
default. Then a request now and then lands in a connection that was just closed, and the client
gets a `502`. So the proxy must close idle connections sooner than the server does: in the Caddy
template that is the line `keepalive 5s`. If `read_timeout_secs` changes, keep the proxy value
lower.

## Backup

A backup is one SQLite file: a consistent copy of the whole database (messages, read
positions, statuses, the records of `Idempotency-Key`, the schema version and the
`installation_id`), with no `-wal` or `-shm` next to it. The configuration `wireroost.toml` is
not in it (see [Restore](#restore)), and neither is the file next to the database with the
[participants managed on the web page](#participants-managed-on-the-web-page):
`participants.toml` for `wireroost.db`, `NAME.participants.toml` for a database `NAME`. Copy both
separately. They hold token hashes, not tokens.

**While the server runs**, the owner downloads one:

```bash
umask 077   # curl writes the file with the mode of the umask; the copy holds every message
curl -fsS -H "Authorization: Bearer $OWNER_TOKEN" -OJ http://roost.local:8080/backup
# saves wireroost-3f9a1c0e-20261221T100000Z.db: the start of the installation ID and the time
```

The server first writes the statuses it still keeps in memory, so the copy has them, then
writes the copy with SQLite's `VACUUM INTO` into a private directory next to the database,
checks it (all that `check-db --standalone` checks, and that it has the schema version and the
installation ID of the database), sends it and removes it. The answer is
`application/x-sqlite3` with `Content-Length`, `Cache-Control: no-store`, the file name above,
and the headers `X-WireRoost-Schema-Version` and `X-WireRoost-Installation-Id`. Only the owner
may make a backup (`403` for anyone else, also with wrong parameters), one at a time (`503` "a
backup is already in progress, try again later" while another one is made or sent). The server
checks first that the disk has room for a copy the size of the database plus `min_free_mb` (at
least 1 MiB); without it, or when the disk fills up during the copy, the answer is `507` and
nothing is left behind. The copy is written and checked through a database connection of its
own, so the server keeps serving meanwhile; only a server that holds its database exclusively
(one that started on a full disk, see below) makes the copy on its one database thread, and its
other requests wait for it. `HEAD /backup` makes no copy and is `405`.

The private directory is named `.wireroost-backup-` and 16 random hexadecimal characters, has
mode `0700`, and holds a marker file `owner.lock` that the process making the backup keeps
locked (`flock`) until the copy is removed: when it has been sent, also when the client goes
away in the middle, or when the backup fails. A crash leaves the directory behind; the next
start removes it, but only when it is provably such a leftover: a real directory (not a link)
with exactly that kind of name, of the server's user, with mode `0700`, with the marker and
its text, whose lock no running process holds, and with nothing in it but the marker and the
copy with its SQLite side files. Then it removes those files one by one and the empty
directory; it never removes a directory with its contents. Anything else with such a name,
including a directory a backup of another running server is using, is left alone, with a line
in the log.

**From the command line**, on the server's machine:

```bash
sudo install -d -m 700 -o wireroost -g wireroost /var/backups/wireroost
sudo -u wireroost wireroost backup --config /etc/wireroost/wireroost.toml /var/backups/wireroost/2026-12-21.db
# Backup written to /var/backups/wireroost/2026-12-21.db (49152 bytes, schema version 1, installation 3f9a1c0e...)
```

`wireroost backup` finds the database through `db_path` and only reads it. It works on a stopped
server, and normally also on a running one, which uses shared locks; a server that started on a
full disk and holds the database exclusively makes it fail with a message that points to
`GET /backup`. It refuses a database the server would refuse, with the same message, and an
SQLite file without any tables, where the server would make a new database: there is nothing to
back up. `OUTPUT` is a plain file path, whatever characters its name has (`file:copy.db` or
`:memory:` is a file of that name): the command makes the copy in a private directory next to
`OUTPUT`, as the server does, checks it the same way, so `check-db --standalone` accepts every
backup it wrote, and only then puts it at `OUTPUT` with a hard link, which never replaces
anything (on a file system without hard links it writes a new file instead). It never overwrites
anything and refuses to start when `OUTPUT`, `OUTPUT-wal`, `OUTPUT-shm` or `OUTPUT-journal`
exists in any form, a dangling link included: SQLite would take such a side file for one of the
copy's and could change or delete it. The copy gets mode `0600`. A failure leaves nothing behind
but what was there, and so does a command stopped in the middle of the copy with Ctrl-C,
`SIGTERM` or `SIGHUP`: it removes the unfinished copy and its directory and then ends by that
signal. Only a command that had no chance to do so (`kill -9`, a power cut) leaves the hidden
directory `.wireroost-backup-<random>` with a copy of up to the size of the database next to
`OUTPUT`; the next `wireroost backup` into the same directory removes it when the process that
made it is gone. Run it as the user of the service, as above: while the server runs, or after
a crash, SQLite may have to make or update the `-shm` file next to the database to read it, and
that file should belong to the service.

**Checking a copy**: `wireroost check-db PATH` opens a file read-only and tells whether it is a
WireRoost database this version opens and whether it passes `PRAGMA integrity_check`. Without
an option it reads the database as SQLite reads it in place, together with a `-wal` next to it:
the check for a live database. `--standalone` is the check for a backup file: the file must
stand alone, with no `-wal`, `-shm` or `-journal` next to it (or next to the file a link leads
to), and it is read alone. A backup is a single file, and a restore installs that file alone;
a side file next to it would make the check read a different state from the one a restore
installs, so the standalone check refuses it and says why.

```bash
wireroost check-db --standalone wireroost-3f9a1c0e-20261221T100000Z.db
# OK: wireroost-3f9a1c0e-20261221T100000Z.db is a standalone WireRoost database file (schema version 1, installation 3f9a1c0e..., 812 messages in 9 chats)
```

On a problem it prints `wireroost: PATH: REASON` and exits with code 1.

Keep backups, `wireroost.toml` and `owner.token` outside any git working tree: the
`.gitignore` of this repository ignores `*.db`, `*.db-wal`, `*.db-shm`, `wireroost.toml` and the
files of managed participants, but not databases and configurations with other names.

## Restore

There is no restore command: a restore replaces the database file with a backup while the server
is stopped. For the service of [`deploy/wireroost.service`](deploy/wireroost.service) with
`db_path = "/var/lib/wireroost/wireroost.db"`, save this script as `restore.sh`, set the paths at
its top and run it as an administrator with `sudo bash restore.sh`:

```bash
#!/usr/bin/env bash
set -eu
DB=/var/lib/wireroost/wireroost.db   # the database file itself, not a link to it
BACKUP=/var/backups/wireroost/wireroost-3f9a1c0e-20261221T100000Z.db
SAFE=/root/wireroost-before-restore-$(date -u +%Y%m%dT%H%M%SZ)
DIR=$(dirname "$DB")
OLD=$SAFE/$(basename "$DB")
NEW=$DB.restoring
phase=start

say() { echo "restore: $1" >&2; }
stop_here() { say "$1"; exit 1; }
stopped() {
  case $(systemctl show -p ActiveState --value wireroost) in
    inactive | failed) return 0 ;;
    *) return 1 ;;
  esac
}
# Undoes a switch that did not happen: the side files first, then the lock (step 5) goes.
put_back() {
  for side in -wal -shm -journal; do
    if [ -e "$OLD$side" ] && ! cmp -s "$OLD$side" "$DB$side"; then
      cp -p "$OLD$side" "$DB$side" || return 1
    fi
  done
  sync -f "$DIR" && chmod --reference="$OLD" "$DB"
}
# Runs whenever the script ends. $NEW is there until the rename of step 6 and gone after it, so
# old side files never go next to the new database.
finish() {
  trap '' HUP INT TERM PIPE
  set +e
  case $phase in
    start) say "FAILED. Nothing was changed." ;;
    staged)
      rm -f "$NEW"
      say "FAILED. The server and its database were not touched."
      ;;
    stopped)
      rm -f "$NEW"
      say "FAILED. The database was not touched. Start the server again: systemctl start wireroost"
      ;;
    switching)
      if [ ! -e "$NEW" ]; then
        say "The backup is in place, but a later step FAILED: see systemctl status wireroost."
      elif put_back; then
        rm -f "$NEW"
        say "FAILED. The old database is back in place. Start the server again: systemctl start wireroost"
      else
        say "FAILED, and so did putting the old database back. $DB is locked (mode 000), so the"
        say "server does not start on it. Follow 'Going back to the old database' in the README."
      fi
      say "The old database is also in $SAFE."
      ;;
  esac
}
trap finish EXIT
trap 'exit 130' HUP INT TERM

# 1. Check the backup. Nothing is changed before it prints OK.
if [ -L "$DB" ] || [ ! -f "$DB" ]; then stop_here "$DB is not a database file"; fi
wireroost check-db --standalone "$BACKUP"

# 2. Copy it next to the database under a temporary name that must be new, and check that copy
#    as the user of the service. The server still runs.
if [ -e "$NEW" ] || [ -L "$NEW" ] || ! (set -C; : > "$NEW"); then
  stop_here "cannot make $NEW: if an earlier restore left it there, look at it and remove it"
fi
phase=staged
install -m 600 -o wireroost -g wireroost "$BACKUP" "$NEW"
sync -f "$DIR"
sudo -u wireroost wireroost check-db --standalone "$NEW"

# 3. Stop the server and make sure it has exited.
phase=stopped
systemctl stop wireroost
stopped || stop_here "the server still runs"

# 4. Copy the old database with its side files (a -wal holds data too) into a new private
#    directory, outside any git working tree. The originals stay where they are.
mkdir -m 700 "$SAFE"
for side in "" -wal -shm -journal; do
  if [ -e "$DB$side" ] || [ -L "$DB$side" ]; then
    cp -p "$DB$side" "$OLD$side"
    cmp "$DB$side" "$OLD$side"
  fi
done
sync -f "$SAFE"

# 5. Lock the old database: with mode 000 the server cannot open it and does not start, and it
#    does not make a new one either. Only then remove the side files.
phase=switching
chmod 000 "$DB"
sync -f "$DIR"
stopped || stop_here "something started the server"
rm -f "$DB-wal" "$DB-shm" "$DB-journal"
sync -f "$DIR"

# 6. The switch: one atomic rename puts the checked copy in the place of the locked file.
mv -fT "$NEW" "$DB"
sync -f "$DIR"

# 7. Start the server.
systemctl start wireroost
phase=done
say "done. The old database is in $SAFE: keep it until you have checked the server."
```

8. Check the restored server: `GET /version` shows the `installation_id` of the backup (its start
   is in the backup's file name), and the history of a chat, its readers
   (`GET /c/{chat}/readers`) and the statuses (`GET /agents`) are as they were at the time of the
   backup. Only then remove the safety directory.

**When a step fails**, the script stops, undoes what it can and says what state it left:

| Failed step | State | What to do |
|---|---|---|
| 1, 2 | The server runs on, nothing was touched | Fix the cause, run the script again |
| 3, 4 | The old database is in place, untouched; the server may be stopped | `systemctl start wireroost`, or run the script again |
| 5, or 6 (before the rename) | The script puts the side files back and unlocks the old database | The same |
| 5, or 6 (before the rename), and putting it back failed too | The old database is locked, the server refuses to start | [Go back by hand](#going-back-to-the-old-database) |
| 6 (after the rename), 7 | The backup is in place and stays there; the server may be stopped | Check the file system and the log, then `systemctl start wireroost`, or see why it failed with `systemctl status wireroost` |

An old `-wal` or `-journal` must never lie next to the new file: SQLite would replay it into the
restored database. The old main file must not be left without its `-wal` either: after a crash
the log can hold everything, and a server started on the main file alone would find an empty
database and set up a new one, with a new `installation_id`. That is why the old file is locked
while its side files are gone, and why `db_path` is never without a file.

The script is not a transaction. `kill -9` or a power failure ends it without the clean-up:

- Before step 5 the old database is complete and the server starts on it. The file
  `wireroost.db.restoring` may be left; the next run asks you to remove it.
- Between the lock of step 5 and the rename of step 6, normally a moment, the database stays
  locked and the server refuses to start ("unable to open database file"). Go back by hand as
  below, then restore again. The lock is only set once the safety copy is complete and compared,
  so the copy can be relied on then.
- After the rename the backup is in place, and `systemctl start wireroost` completes the restore.

The lock stops a server that runs as an ordinary user, as the service does; it does not stop one
that runs as root. Nothing else may use the database during the restore.

The configuration `wireroost.toml` (the participants and the hashes of their tokens) is not part
of the database backup: keep a copy of it, too. A restore does not change the tokens. On a new
machine, start the server once, so that it makes its database, and then run the script.

### Going back to the old database

This puts back the old database from the safety directory of a restore, after a restore that
was cut off while the database was locked, or after a complete one when the backup turns out to
be the wrong one (what was written since the restore is then lost). Run it as an administrator
the same way, as a script with `sudo bash`; if it is cut off, run it again. Do not use it with the
directory of a restore that failed in step 4: that copy may be incomplete, and the database
itself was not touched then.

```bash
#!/usr/bin/env bash
set -eu
DB=/var/lib/wireroost/wireroost.db
SAFE=/root/wireroost-before-restore-20261221T110000Z   # the directory that restore made
DIR=$(dirname "$DB")
OLD=$SAFE/$(basename "$DB")
systemctl stop wireroost
rm -f "$DB.restoring"
cp -p "$OLD" "$DB.restoring"
chmod 000 "$DB"
sync -f "$DIR"
rm -f "$DB-wal" "$DB-shm" "$DB-journal"
for side in -wal -shm -journal; do
  if [ -e "$OLD$side" ]; then cp -p "$OLD$side" "$DB$side"; fi
done
sync -f "$DIR"
mv -fT "$DB.restoring" "$DB"
sync -f "$DIR"
systemctl start wireroost
```

## HTTP API

All calls except the page itself, `GET /`, and the two client wrappers under `/client/` require
`Authorization: Bearer <token>`. The author
and the reader are determined by the token alone. The request body is plain text in UTF-8, the
responses are JSON except the explicitly textual ones. The calls marked with `T` in the table
answer with plain text instead when `format=text` is added to their parameters (see
[Plain-text answers](#plain-text-answers)).

| Method and path | Action |
|---|---|
| `GET /client/wireroost.sh` | The bash wrapper, the file from `client/` byte for byte. No token needed. `text/plain`, `Cache-Control: no-cache` |
| `GET /client/wireroost.ps1` | The PowerShell wrapper, the same way, with its byte order mark and CRLF line ends |
| `GET /help` | Help text for the current participant: the real server address in every call and ready-to-use wrapper commands with `--profile NAME`, `text/plain`. See [The help text](#the-help-text) |
| `GET /chats?limit=1000&before=140` | Chats by latest activity and the state of the disk: up to `limit` chats (1000 at most and by default), `has_more` when there are older ones, and `before` with the `last_id` of the last chat of a page gives them. `T` |
| `POST /c/{chat}` | Send text. The parameters `to`, `type`, `reply_to`, `ack` are optional. `T` |
| `GET /c/{chat}/new?wait=60&limit=50` | Unacknowledged messages from other participants. `max_bytes` makes the page smaller. `T` |
| `GET /inbox?wait=60&to_me=true&limit=1000` | What is unread for the caller in every chat; with `wait`, waits for a message in any chat. Reads only. See [The inbox](#the-inbox). `T` |
| `POST /c/{chat}/ack?id=124` | Acknowledge receipt up to and including message 124. `T` |
| `GET /c/{chat}/readers` | How far every participant has read the chat. Reads only. See [Who read a chat](#who-read-a-chat) |
| `GET /requests?chat=lab&to=lab/tester&from=win/builder&limit=50&before=140` | Requests without an answer in every chat, newest first; every parameter is optional. Reads only. See [Unanswered requests](#unanswered-requests) |
| `GET /search?q=build&chat=lab&from=win/builder&to=lab/tester&type=result&limit=50&before=140` | Messages whose text holds `q`, in any case, in every chat, newest first; every parameter but `q` is optional. Reads only. See [Search](#search). `T` |
| `GET /c/{chat}?after=100&limit=50` | History in ascending ID order, including your own messages. `T` |
| `GET /c/{chat}?before=125&limit=50` | The previous page. Without bounds: the end of the feed. `T` |
| `GET /c/{chat}/messages/{id}` | One whole message. Without `format`: its text alone, byte for byte, `text/plain`. `T` |
| `POST /status?state=working` | State (`working`, `waiting`, `idle`, `blocked`) and a short description in the body. Stored: it survives a restart; on a full disk it is answered as usual and written later. See [Statuses](#statuses). `T` |
| `GET /agents` | Participants, their latest request, their state: `waiting` while a `/new` or `/inbox` wait of theirs is open, otherwise the reported one. Reads only. See [Statuses](#statuses). `T` |
| `DELETE /c/{chat}` | Delete the history and the cursors of a chat, also of a name that has cursors and no message. Owner only |
| `GET /c/{chat}/export?format=markdown` | Every message of a chat with its whole text, as Markdown (the default) or JSON Lines (`format=jsonl`), to keep. Reads only. See [Chat export](#chat-export) |
| `POST /session` | Sign in to the web page: the owner token in `Authorization` gives a session cookie and `{"you","owner"}`; another participant gets `403`. For browsers only. See [The web page](#the-web-page) |
| `DELETE /session` | Sign out of the web page: ends the session of the cookie and takes the cookie away. `204`, also when there is none |
| `GET /version` | Version, schema version, installation ID and capabilities of the server. Reads only. See [Version](#version) |
| `GET /participants`, `POST`, `PATCH`, `DELETE`, `POST /participants/rotate` | The participants and changes to the ones the server manages. Owner only. See [Participants managed on the web page](#participants-managed-on-the-web-page) |
| `GET /backup` | A consistent copy of the database as one SQLite file. Owner only. See [Backup](#backup) |

Limits: `wait` up to 120 seconds, at most 16 waits of one participant open at a time, `limit`
from 1 to 50 (from 1 to 1000 for `/chats` and `/inbox`), a message body up to 1 MiB, a page up to
64 KiB of JSON or of plain text (the `max_bytes` parameter of `/new` and of the history sets a
lower limit, from 16384), a preview of a large message up to 2 KiB, the preview in the inbox up to 200 bytes, a
status description up to 500 characters, the text to search for from 1 to 200 characters and a
snippet of a search result up to 200 bytes.

Numbers in parameters and in the path (`wait`, `limit`, `max_bytes`, `after`, `before`,
`reply_to`, `ack`, `id`) are decimal, digits only; leading zeros are allowed. An ID is from 0 to
9223372036854775807. A non-number, an empty value or a number out of range gets `400` with the
server's own text, for example `{"error":"wait: must be an integer from 0 to 120"}`. `to_me` of
`/inbox` takes the words `true` and `false`; anything else gets `400` with
`{"error":"to_me: must be true or false"}`. `format` takes `json` and `text`; anything else gets
`400` with `{"error":"format: json or text"}`.

The `401` error of a request with a token comes in two kinds. "missing header Authorization: Bearer <participant token>":
the header is absent or has the wrong form. "the token does not match: the server configuration
has no participant with this token": the header is in place, but the server does not know the
token. A participant removed from the configuration while the server runs gets this answer from
then on, also in a `/new` or `/inbox` wait that was open at that moment. The word `Bearer` is
read in any letter case.

An error is always JSON with the field `error` and `Cache-Control: no-store`, whatever form was
asked for, also for a path that is not UTF-8, a route that does not exist (`404`) and a method a
route does not take (`405`).

A chat name is 1 to 64 characters from `[a-z0-9-]`. A message is taken only for a name that does
not begin with `-` (`400` otherwise): such a name reads as an option on a command line, the
wrappers refuse it, and an agent that works through a wrapper could never read the chat or
acknowledge anything in it. A chat of such a name that an earlier version took messages for can
still be read, exported and deleted over HTTP.

A participant may have 16 `/new` and `/inbox` waits open at a time. One more gets `429` with
`{"error":"participant 'NAME' has 16 waits open, which is the most: let one of them end first"}`
at once; calls that do not wait are not counted. An agent needs one wait, `/inbox?wait=`, or one
per chat it follows.

A participant who comes to a chat for the first time starts, by default (`start_at=tail`), with
the last 20 messages from others (`new_reader_tail`). Every earlier message from another
participant addressed to this one (`to` is the reader) comes as well, however old: such
messages come first, in ascending ID order, then the tail, page by page under the usual
`limit` and `max_bytes`. The unrelated messages between an old request and the tail are not
delivered. Acknowledging the `last_id` of a page works as always: the next `/new` gives the rest
of those messages and then the tail, nothing twice and nothing lost. `start_at=start` gives the
whole history from the first message, `start_at=end` only what comes after the first read;
there the messages addressed to the reader are left behind as well.

For a participant who came to a chat for the first time and did not start from the first
message, `/new` adds the field `"skipped":{"count":10,"to_you":0,"before":41}` to the response:
how many messages from others were left behind, how many of them are addressed to this
participant, and with which bound the history shows them (`GET /c/{chat}?before=41`). With
`start_at=tail` the messages addressed to the participant are never left behind, so `count` is
the unrelated messages before the tail and `to_you` is `0`; with `start_at=end` `to_you` says
how many messages to the participant were passed over. When nothing was left behind, the field
is absent. It comes until the participant acknowledges a message after the ones left behind
(an ID of at least `before`); acknowledging only the earlier messages addressed to the
participant keeps it.

The first `/new` writes the participant's position even in a chat that has no messages yet or
does not exist yet, and that position stays across a server restart: whoever waited in a chat
before its first message gets every message from the first one on, however many are posted.
`DELETE /c/{chat}` removes the positions with the chat, and it removes the positions of a name
that never got a message as well (`{"deleted":0}`; `404` only when there is nothing of that
name). Below the free-space threshold, where no message is taken either, a name without
messages gets no position: asking for new names cannot use up what is left of the disk. A wait
that is open when the first message comes still gets it.

A participant that may use only [some chats](#which-chats-a-participant-may-use) gets `403` with
`{"error":"participant 'NAME' does not have access to chat 'CHAT'"}` for any other chat, and the
calls over all chats leave those out.

A client that has not sent the request headers within `read_timeout_secs` (10 seconds by
default) is disconnected; an idle keep-alive connection is closed the same way. The request body
must arrive within three times that period, otherwise the response is `408`. The timer does not
apply to an accepted request, including a `/new` or `/inbox` wait. A client that stops taking
an answer (a large export or a backup that nobody reads) is disconnected after thirty such
periods, five minutes by default, in which its side took nothing. A slow client that keeps
reading is not, down to a few kilobytes a second: below that its system may take nothing for
so long that it cannot be told from one that stopped.

### Plain-text answers

`format=text` asks for an answer as plain text, `text/plain; charset=utf-8`: the text the
wrappers print by default. `format=json`, like no `format` at all, gives the JSON answer, so the
web page and every client that does not ask are served as before. The parameter is taken by
`/c/{chat}/new`, the history `GET /c/{chat}`, `/inbox`, `/chats`, `/agents`, and by the calls
that write: `POST /c/{chat}`, `POST /c/{chat}/ack` and `POST /status`. `/help` is text already
and does not take it. `/c/{chat}/messages/{id}` takes it with one difference: without `format`
it answers with the text of the message alone, byte for byte, which is what the web page and
earlier clients ask for; `format=text` gives the message the way a page shows it, and
`format=json` the object a JSON page has for it, both with the whole text. The status codes are the same
in both forms, and an error is JSON whatever was asked for. A `format` that is not accepted is
refused before the call does anything: nothing is sent, acknowledged or set.

| Call | Text |
|---|---|
| `/c/{chat}/new`, `GET /c/{chat}` | For each message: `#ID from=NAME [to=NAME] type=TYPE [reply_to=#ID] ts=TIME [truncated=true]`, then the lines of its text, each indented by two spaces (an empty line stays empty). After a message that came as its beginning: `[#ID is cut: SHOWN of SIZE bytes shown. Full text: get CHAT ID]`. Without messages: `No new messages.` or `No messages.` A page of the history that is not all there is ends with `[There are older messages: history CHAT --before ID]` or `[There are newer messages: history CHAT --after ID]` |
| `/c/{chat}/messages/{id}` with `format=text` | The message as a page has it: the line `#ID ...` and the text, indented. It is never cut, so there is no `truncated=true` and no last line about a cut |
| `/inbox` | Two lines a chat: `CHAT unread=N to_you=N latest=#ID from=NAME type=TYPE ts=TIME`, then the start of that message on one line, indented, with ` [...]` when the message is longer. Nothing unread: `No unread messages.`, with `to_me=true`: `No unread messages addressed to you.` |
| `/chats` | A line a chat: `CHAT messages=N last=#ID ts=TIME`, or `No chats.` When the disk is short of space, a last line in square brackets says so |
| `/agents` | A line a participant: `NAME [owner] state=STATE since=TIME seen=TIME: DESCRIPTION`; the caller is marked `[you]` (`[owner, you]`), the state and the description are there when they were reported, `state=waiting` while the participant has a wait open (with the time and the description of the reported status, or without `since` when none was reported), `seen=never` stands for no request yet, also after a restart. The last line is `now=TIME`, the clock of the server |
| `POST /c/{chat}` | `Sent #ID in CHAT.` with `201`; `Already sent as #ID in CHAT: the same Idempotency-Key, no new message.` with `200` |
| `POST /c/{chat}/ack` | `Acknowledged up to #ID in CHAT.` |
| `POST /status` | `Status of NAME: STATE.` |

The text of a page is its messages and nothing else, so that a message cannot imitate the
end of the page. What the JSON page has besides the messages comes in response headers:

| Header | Value |
|---|---|
| `X-WireRoost-First-Id`, `X-WireRoost-Last-Id` | The IDs of the first and of the last message of the page; absent when the page has no messages. `Last-Id` is the `last_id` of JSON: what to acknowledge |
| `X-WireRoost-Has-More` | `true` or `false`: `has_more` |
| `X-WireRoost-Truncated` | `true` when a message of the page came as its beginning, otherwise `false` |
| `X-WireRoost-Skipped-Count`, `-To-You`, `-Before` | The three numbers of `skipped`; present when the JSON answer of `/new` would have the field |

The rules of the text: a line of message text is never at the start of an output line; control
characters are replaced by the symbols of the Unicode block "Control Pictures" (U+2400 and on:
the C0 controls and DEL) or by U+FFFD (the C1 controls, U+2028 and U+2029); a line feed ends a
line, a tab stays, `\r\n` counts as a line break, and the line breaks at the end of a text are
dropped; a description or a preview is put on one line, with every run of spaces, tabs and line
breaks turned into one space. Nothing else is changed. `max_bytes` limits a page in the form
that is asked for, so a text page of the same messages may end at another message than the
JSON page does. The exact bytes of a message are in the JSON answers and in
`GET /c/{chat}/messages/{id}` without `format`. That answer is the text and nothing else, so it
is not safe to read as a page: a message may hold lines that look like the lines of the server.
An agent that reads a long message asks with `format=text` (the wrapper's `get` does); the bytes
are for a program or a file (`get --raw`).

### Statuses

`POST /status?state=STATE` reports what the caller is doing: `working`, `waiting`, `idle` or
`blocked`, with a short description of up to 500 characters in the body (an empty body is no
description). The answer names the state that was set. `GET /agents` shows, for every
participant, the reported `state` with its `description` and `state_updated_at`, and
`last_seen`, the time of the participant's last request of any kind; a participant that never
reported has `state: null` (the text form leaves the state out, the page shows "not set").

- **Automatic `waiting`.** While a participant has a `GET /c/{chat}/new` or `GET /inbox` call
  with `wait` open that found nothing and is waiting, `GET /agents` shows its `state` as
  `waiting`, whatever it reported. `description` and `state_updated_at` stay those of the
  reported status, and no field is added. A call with `wait=0` or without `wait`, or one that
  finds messages at once, does not count; other calls never do. A participant with several
  waits open (`wait CHAT` and `inbox --wait`) is waiting until the last of them ends. A wait
  ends when a message comes, when its time is out, when the client goes away or cancels the
  request, when the participant is removed or gets another token (the wait answers `401`), or
  when the server stops; the reported status is shown again then, as it was. A status
  reported during a wait is answered as usual and shows once the wait ends. The automatic
  `waiting` is never stored: after a restart nobody is waiting. The wrapper's `wait CHAT` is a
  series of requests: between two of them the participant is, for a moment, not waiting.
- **Across a restart.** The reported status is stored in the database, in the table `statuses`,
  and comes back after a restart with its description and time. `last_seen` is not stored: it
  changes with every request, and writing it each time would wear the memory card of a
  Raspberry Pi. After a restart it is `null` (`seen=never`, "never" on the page) until the
  participant's next request.
- **Removed participants.** The stored status of a participant who is removed is deleted, also
  when the participant was removed from the configuration while the server was stopped: a
  namesake added later starts without a status. A stored status that this version does not
  accept (an unknown state, a description over 500 characters) is not shown.
- **Full disk.** `POST /status` answers `200` on a full disk as well: the new status is shown at
  once and kept in server memory until it can be written. Once there is room, it is written by
  the next status report, or by the server itself: while anything waits in memory, the server
  tries to write it once a minute on its own, whether requests come or not (a page or an agent
  that only polls `GET /agents`, which never touches the database, is enough), and once more
  when it stops in an orderly way (`SIGTERM`, Ctrl+C). What is still in memory when the server
  is killed or crashes, or when it stops while the disk is still full, is lost: the status
  stored before it is shown after the restart, or none. The delete of a removed participant's
  status waits the same way. Until it is written the old status is not shown for a namesake
  added again, but if the server restarts before the delete could be written, a participant of
  that name gets the old status back. A database of an earlier version gets the table at its
  next start; when the disk is full then, the server starts without it, keeps the statuses in
  memory, and creates the table and writes them at the first of those moments when there is
  room. An older server version opens a database with the table as before.
- **Added participants.** A participant added while the server runs can report its status at
  once: a status that the server answered is shown and stored, also when it comes while the
  reload of the participants is still being applied.
- `GET /agents` reads only: it writes nothing to the database and works on a full disk.

### The inbox

`GET /inbox` tells a participant what is unread in every chat at once, so that an agent does
not have to know a chat name in advance:

```json
{"inbox":[
  {"chat":"release-1-2","unread":3,"to_you":1,"latest_id":131,"latest_ts":"2026-12-19T11:02:45Z",
   "latest_from":"win/builder","latest_type":"request","latest_preview":"Build 3.8.4.13 is ready.",
   "latest_truncated":false},
  {"chat":"lab-notes","unread":1,"to_you":0,"latest_id":140,"latest_ts":"2026-12-19T11:20:03Z",
   "latest_from":"mac/reviewer","latest_type":"message","latest_preview":"The stand is free.",
   "latest_truncated":false}
],"you":"lab/tester","has_more":false}
```

- What counts as unread is exactly what `/new` will deliver: messages from other participants
  after the position the caller has acknowledged in that chat, and after a first read that left
  messages behind, only those after the tail boundary or addressed to the caller. The caller's
  own messages never count. In a chat the caller has no position in yet (never read, nothing
  acknowledged), every message from other participants counts. A first read through `/new`
  gives the caller a start position (see `skipped` above), and from then on the inbox counts
  from it: the earlier messages addressed to the caller and the tail, the same messages the
  next pages of `/new` hold.
- `unread` is the number of such messages, `to_you` is how many of them have the caller in `to`.
  `latest_id`, `latest_ts`, `latest_from` and `latest_type` describe the newest of them.
  `latest_preview` is the start of its text, at most 200 bytes, cut between characters;
  `latest_truncated` is `true` when the text is longer. The full text is in the chat itself.
- Chats with nothing unread are not listed. With nothing unread anywhere the answer is `200`
  with an empty list. The fields of an entry always come in the order shown above.
- `limit` (1 to 1000, 1000 by default) is how many chats the answer holds, the first of the
  order below; `has_more` is `true` when there are more than that. The text form then ends with
  a line in square brackets that says so.
- The order: first the chats that have a message addressed to the caller (`to_you` above 0), then
  the others; inside each of the two groups the chat with the newest unread message (the largest
  `latest_id`) comes first. `latest_id` is unique, so the order is always the same.
- `to_me=true` leaves only the chats with `to_you` above 0. The entries themselves do not change:
  `unread` and `latest_*` still describe all unread messages of the chat.
- `wait=N` (0 to 120 seconds): when there is nothing to list, the call waits until a message from
  another participant arrives in any chat, also in a chat that the message creates, and answers
  with the list at once. With `to_me=true` only a message addressed to the caller ends the wait.
  When the time is up, the answer is `200` with an empty list. When there is something to list,
  the answer comes at once and `wait` changes nothing. A message wakes a waiting call only to
  look at the chat it came to, and only when the caller may use that chat, so what an open wait
  costs follows the new messages, not the number of chats on the server.
- The call only reads the database. It acknowledges nothing, moves no position and creates
  none, so a chat the caller never read is still read for the first time afterwards. For the
  same reason it works on a full disk and counts a start position that the server keeps in
  memory there (see below) like a written one.
- The server keeps the counts in memory, by chat and participant, and on each call looks only
  at what changed: messages that arrived since are added, messages acknowledged since are taken
  out. An agent that asks again and again without acknowledging anything therefore does not
  make the server count the same unread messages every time, which matters because all
  requests share one database thread. The first call of a participant after a server start
  counts every chat it is behind in once; with hundreds of thousands of unread messages that
  one call takes a noticeable part of a second, and other requests wait for it. Nothing of this
  is stored: the database and its schema are the same as without the inbox.

Response codes of `POST /c/{chat}`: `201` is saved; `200` with the same ID is a repeat with the
same `Idempotency-Key`; `409` means the key was already used with different content; `400`/`404`
are parameters, the addressee, the reference or the ACK bound (`ack` must be the ID of a message
of this chat). The repeat is recognized first: a retry of a message to a participant who was
removed from the configuration after the first attempt still gets `200` with the saved ID, while
a new message to that name gets `400`; `401`/`403` are authorization and
permissions; `413` is a body larger than 1 MiB; `507` means that free space is below
`min_free_mb` or the disk ran out during the write; `503` means retry later with the same key.

Free space is counted like this: the space free on the disk plus the pages inside the database
file that deleting chats has released. The SQLite file does not shrink after a deletion, but
this space goes to new messages, so after `DELETE /c/{chat}` writes come back. `GET /chats`
shows three values: `free_mb` (available in total), `reusable_mb` (the part of it inside the
file) and `disk_free_mb` (on the disk itself). The space inside the file does not replace the
disk completely: the write-ahead log needs space on the disk. If other files took up the disk
and less than 2 MiB is left on it (and less than half of the threshold), writes get `507` too,
no matter how many pages are free in the database. The space is that of the disk the database
file is on: when `db_path` is a symbolic link, the disk the link leads to.

Keep `min_free_mb` at 16 or more (the default is 200). The threshold is checked before a
message is written, and one message of 1 MiB can take several megabytes of the disk for a
moment, in the write-ahead log and then in the file. With a threshold of a few megabytes one
accepted message can take the disk to zero, and on a disk at zero an acknowledgement cannot be
recorded and a chat cannot be deleted until space is freed by hand. `wireroost check` and the
start of the server warn about a value below 16.

Reading works even when there is no space left on the disk at all. A participant who reads a
chat for the first time gets an ordinary page with the `skipped` note. The start position cannot
be written to the disk, so the server keeps it in memory: the next reads go from the same
position even if new messages arrived in the meantime, and what was shown does not move into the
"skipped" ones. The position gets to the disk on the first read or acknowledgement after space
appears. A server restart before that moment erases it, and the participant starts as a new one.
An acknowledgement cannot be recorded on a full disk: `POST /c/{chat}/ack` answers `507` with
the text "the acknowledgement was not recorded", and these messages come again.

Starting on a full disk. A server with a ready database starts even when not a single byte is
left on the disk: at startup it writes nothing to a healthy database. Reading (the history,
`/new`, `/inbox`, the readers of a chat, the unanswered requests, a message text, the lists, the page) works, writes get the same `507` refusal and resume
by themselves, without a restart, when space appears. If SQLite cannot create its helper `-shm`
file next to the database, the server opens the database in exclusive mode and writes that to
the log: until the server restarts, other programs (for example `sqlite3`, or
`wireroost backup`) cannot open the database file; `GET /backup` still works (see
[Backup](#backup)). The maintenance postponed by such a start (recalculating the chat
summary, moving an old database to WAL, creating the indexes of requests and replies and the
table of statuses in a database from an earlier version) is finished by the server itself when
space appears: it tries again once a minute, whether requests come or not.
A database with the previous schema (prototype 0.1.0) is upgraded in one transaction: if there
was not enough space for it, the database stays as it was, the server stops and asks to free
some space, and after that it upgrades the database entirely.

If there is no database yet and no space, the server exits with one message, "could not create
the database ...: no space left on the disk", and leaves behind neither the database file nor
its helper files. A failed start deletes only the files it created itself, and only when there
was not enough space. If `db_path` is a symbolic link to another disk, and that disk is not
mounted or is full, the link stays in place. An empty file that was at this path before is not
touched by the server.

### Who read a chat

`GET /c/{chat}/readers` shows how far every participant has read a chat. A participant may ask
about any chat it [may use](#which-chats-a-participant-may-use):

```json
{"chat":"release-1-2","readers":[
  {"name":"lab/tester","owner":true,"removed":false,"acked_id":131,"state":"read","unread":0},
  {"name":"win/builder","owner":false,"removed":false,"acked_id":124,"state":"behind","unread":2},
  {"name":"mac/reviewer","owner":false,"removed":false,"acked_id":0,"state":"not_read","unread":5},
  {"name":"mac/old","owner":false,"removed":true,"acked_id":120,"state":"behind","unread":6}
]}
```

- The participants come first, in the order of `GET /agents` (the order of the configuration).
  After them come readers that are no longer in the configuration but still have a position in
  the chat, by name, with `"removed":true` and `"owner":false`. A participant removed and added
  again under the same name is a participant again, with the position it had.
- `acked_id` is the acknowledged position, `0` when there is none.
- `unread` is counted exactly like `unread` of [the inbox](#the-inbox): the messages from others
  that `/new` would still deliver to that reader.
- `state` is `not_read` when the reader has no position in the chat: it never read it through
  `/new` and acknowledged nothing there. `read` is a position with nothing left to read
  (`unread` is `0`): no message from someone else after it. The reader's own later messages do
  not count, because `/new` never delivers them and so a reader never acknowledges them.
  `behind` is a position with messages still unread. A wait in a chat before its first message
  writes a position of `0`, so that reader is `behind`, not `not_read`, once a message from
  someone else comes.
- A chat without messages answers `404`, like its history, also when someone already waits in
  it. A chat deleted and created again starts with no positions: nobody has read the new one.
- The call only reads, like the inbox: it works on a full disk and counts a start position that
  the server keeps in memory there like a written one. It takes no parameters and answers only
  with JSON.

### Unanswered requests

`GET /requests` lists the messages with `type=request` that have no answer yet, in every chat,
newest first:

```json
{"requests":[
  {"id":140,"chat":"release-1-2","from":"win/builder","to":"lab/tester","ts":"2026-12-19T11:30:12Z",
   "preview":"Please run the stress test on 3.8.4.13.","truncated":false,"read_by_addressee":true},
  {"id":133,"chat":"lab-notes","from":"lab/tester","to":null,"ts":"2026-12-19T11:05:40Z",
   "preview":"Who has the stand after 14:00?","truncated":false,"read_by_addressee":null}
],"has_more":false,"next_before":null}
```

- A request is answered by a later message of the same chat whose `reply_to` is the request's
  ID, sent by someone other than the request's sender. When the request has `to`, only a reply
  from that participant counts: an answer from a third participant leaves it open. A reply
  without `reply_to` does not count, whoever sends it.
- `to` is `null` for a request to everyone. `preview` is the start of the text, at most 200 bytes,
  cut between characters, and `truncated` is `true` when the text is longer. For a request to a
  participant, `read_by_addressee` says whether that participant's acknowledged position in the
  chat has reached or passed the request's ID; for a request to everyone it is `null`. It
  follows the read position, not what was shown: a first read with `start_at=end` puts the
  position at the end of the chat, so the requests before it count as read, although that read
  delivered none of them. A first read from the tail (the default) starts before the earliest
  message addressed to the reader, so its requests count as read only once they are
  acknowledged.
- `chat`, `to` and `from` filter by chat, addressee and sender. A name that is not a participant
  (any more) is allowed in `to` and `from`; a value that is not a chat or participant name at all
  gets `400`. `limit` is from 1 to 50, 50 by default. `has_more` is `true` when there are older
  requests, and `next_before` is then the `before` of the next page (`null` otherwise). One call
  looks at 10,000 requests, answered or not, and leaves the older ones for the next: a page can
  then come short or empty with `has_more` set, and `before=next_before` goes on from there.
  Following `next_before` until `has_more` is `false` lists every open request once. An unknown
  parameter gets `400`.
- The call only reads, so it works on a full disk. Two indexes keep it fast: one on the
  requests and one on the replies. A database from an earlier version gets them at the start of
  the new version; when the disk is full at that moment, the server starts without them and
  the indexes are created when space appears. Until then the call collects the answered
  requests in one pass over the replies instead of looking up the replies of each request, so
  it reads each message a bounded number of times and stays fast on a large chat history.

### Search

`GET /search?q=TEXT` finds the messages whose text holds `TEXT`, in every chat, newest first:

```json
{"results":[
  {"id":152,"chat":"release-1-2","from":"win/builder","to":"lab/tester","type":"result",
   "reply_to":140,"ts":"2026-12-19T12:02:41Z","size":48213,
   "snippet":"the stress test of 3.8.4.13 failed after 41 minutes: BSOD 0x133 in widget.sys, dump"}
],"has_more":true,"next_before":152}
```

- **Matching.** `q` is found anywhere in the whole text of a message, also inside a word
  (`3.8.4` finds `3.8.4.13`), and in any case, for ASCII and for other scripts alike
  (`error` finds `Error`, `ошибка` finds `Ошибка`): both are lowered character by character
  before they are compared. Every character is taken as it is: `%`, `_`, `\`, quotes and runs of
  spaces have no special meaning. The whole text is searched, also far beyond the 2 KiB preview of
  a large message and the 200 bytes of the snippet.
- **`q`.** Required. The whitespace at its ends (spaces, tabs, line breaks) is trimmed, and
  what is left must be 1 to 200 characters; otherwise the answer is `400` with
  `{"error":"q: the text to search for, 1 to 200 characters"}`.
- **Filters.** `chat`, `from`, `to` and `type` keep only the messages of that chat, sender,
  addressee and type, and can be combined. A chat that does not exist gives an empty result,
  not `404`; a name that is not a participant (any more) is allowed in `from` and `to`. A value
  that is not a chat name, a participant name or a type gets `400`, and so does an unknown
  parameter.
- **Order and pages.** The results come newest first. `limit` is from 1 to 50, 50 by default.
  `has_more` is `true` when older messages are left to search, and `next_before` is then the
  `before` of the next call (`null` otherwise). A call stops when it has found `limit + 1`
  matches, and also when it has read about 8 MiB of message text (each message it looks at counts
  256 bytes on top of its text, also one the filters leave out), so that a long history does not hold the database for long: such a page
  can have fewer results than `limit`, even none, and still `has_more`. Following
  `next_before` until `has_more` is `false` finds every match once. For a participant that may
  use only [some chats](#which-chats-a-participant-may-use) the messages of all other chats count
  nothing: every page is the one a server with only those chats would give.
- **Fields.** `id`, `chat`, `from`, `to` (`null` for a message to everyone), `type`, `reply_to`
  (or `null`), `ts`, `size` (of the whole text, in bytes) and `snippet`: at most 200 bytes of the
  text around the first match, cut between characters, with the match in it. The room the match
  leaves is shared between the text before and after it; near an end of the text the other side
  gets the rest. A match longer than 200 bytes (`q` of many characters outside ASCII) is shown
  from its start. `GET /c/{chat}/messages/{id}` gives the full text.
- **Plain text.** With `format=text` each result is a line with its ID and fields, then the
  snippet on one indented line, as the inbox shows a preview: runs of spaces and line breaks
  become one space and control characters are symbols. `[...]` marks text cut before or after the
  snippet. When older messages are left, a last line says where to go on; when nothing is found,
  the answer is `No messages found.` (or `No messages found yet.` before that last line):

  ```text
  #152 chat=release-1-2 from=win/builder to=lab/tester type=result reply_to=#140 ts=2026-12-19T12:02:41Z
    [...] the stress test of 3.8.4.13 failed after 41 minutes: BSOD 0x133 in widget.sys, dump [...]
  [Older messages are left to search: before=152]
  ```

- **Reads only.** A search writes nothing, acknowledges nothing and creates or moves no read
  position, so it works on a full disk and any participant may search the chats it may use.
- **No index.** The call reads the messages one by one; there is no full-text index. An FTS5 index
  would need a schema change, take as much room again as the texts, slow every write down on a
  memory card, and its tokens would not find a part of a word such as `3.8.4` in `3.8.4.13`.
  A measurement on an x86-64 server core (release build): 200 000 messages, 177 MiB of text, a
  third of the messages in Cyrillic, were searched through in about 0.8 s, in 29 calls of at most 30 ms
  each; a search in one chat goes through the index of the chat. For a participant limited to some
  chats the search goes through the same index, without looking at the messages of other chats:
  one match behind 300 000 excluded messages came in 1 ms, in one call. Going from
  chat to chat costs more per message than reading in a row, so the longest call, through 32 768
  short messages without a match, took 50 ms, and 71 ms with 5 000 allowed chats. A Raspberry Pi
  is several times slower, so a call there holds the database for longer, but still for a bounded
  time.

The wrappers have no command for it; the help text lists the call.

### Version

`GET /version` tells a client which server it talks to and what that server can do. It takes no
parameters and answers JSON only:

```json
{
  "product": "WireRoost",
  "version": "0.3.0",
  "schema_version": 1,
  "installation_id": "3f9a1c0e7b2d4e6f8a0b1c2d3e4f5a6b",
  "capabilities": ["agents", "backup", "chat-isolation", "chats", "delete-chat", "export", "help", "history", "idempotency", "inbox", "participants", "read-new", "readers", "requests", "search", "send", "session", "status", "text-format", "waiting-status", "web-ui", "wrappers"]
}
```

- `product`: the name of the product.
- `version`: the version of the server, the one `wireroost version` prints.
- `schema_version`: the version of the database schema, `1` in this version. It is `0` only while
  a database from an earlier version waits for disk space to be stamped (see below).
- `installation_id`: 32 lowercase hexadecimal characters that name this installation. It is
  made once, on the first start with a database, and kept in the database: it stays the same
  across restarts, and a copy of the database file (a backup, a move to another machine) carries
  it along. It is an identifier, not a secret. It is `null` only while it waits for disk space.
- `capabilities`: the features of this server, sorted. A client checks for a name in the list
  instead of comparing version numbers.

The database records its schema version in `PRAGMA user_version` and is marked with
`PRAGMA application_id` `0x57525354` ("WRST"); the installation ID is in the table `meta`. A
database from before this change (an earlier build of WireRoost, or of the prototype before the
rename) is upgraded and stamped with schema version 1 on the first start, in one transaction and
without changing any existing row; the server logs it. On a full disk, a database from before
this change that already has the current tables (one from 0.2.0, or from a 0.1.0 build after the
prototype) starts all the same, and the server stamps it once there is room. A database of the
0.1.0 prototype still needs free space for its schema upgrade first (see "Starting on a full
disk" in [HTTP API](#http-api)). A database with a newer schema version, or an SQLite database
of another program (a different `application_id`, objects WireRoost does not use, or a table of
WireRoost's name without the columns, keys or indexes its statements need), makes
`wireroost serve` refuse to start with exit code 1 and a message that names the file and says
what is wrong. Nothing is written to such a database: the database file stays as it was, and
so does a write-ahead log (`-wal`) or a rollback journal (`-journal`) next to it, the files that
hold data. Only when a `-wal` with content has to be read may SQLite make or update its
shared-memory index (`-shm`), which holds no data; a database without a `-wal` with content gets
no side file at all.

A rollback journal that holds a transaction a crash left unfinished (a hot journal) is a
special case: SQLite undoes that transaction as soon as a program opens the database for
writing, which changes the database file and deletes the journal, and only then can anyone see
what the database holds. `wireroost serve` does not let that happen to a database it does not
know yet: it refuses to start and says how to recover. If it is the WireRoost database, copy the
database file and its `-journal` somewhere safe, open the database once with the sqlite3
command-line tool (`sqlite3 /var/lib/wireroost/wireroost.db "PRAGMA quick_check"`, with your
`db_path`), which undoes the unfinished transaction, and start the server again. WireRoost keeps
its database in WAL mode, where a crash leaves no such journal, so this can happen only to a
database from before WAL mode was switched on, for example one that started on a full disk.
A journal that is not hot, such as one that SQLite keeps in `PERSIST` mode, changes nothing.

The build of 0.2.0 from before schema versions still opens a stamped database: it does not read
these marks.

### Chat export

`GET /c/{chat}/export` gives every message of a chat, oldest first, each with its whole text:
no page limit and no cut, for any participant that may use the chat. It is for keeping a chat as a file, not for
reading it: it reads only and moves no read position, acknowledges nothing and writes nothing.
The only parameter is `format`: `markdown`, the default, or `jsonl`; any other value is `400`
`format: markdown or jsonl`. A chat without messages is `404`. The answer is a download
(`Content-Disposition: attachment; filename="CHAT.md"` or `"CHAT.jsonl"`, `Cache-Control:
no-store`) of the chat as it was when the export began: a message that comes meanwhile is not
in it.

```bash
curl -fsS -H "Authorization: Bearer $TOKEN" -OJ http://roost.local:8080/c/lab/export
curl -fsS -H "Authorization: Bearer $TOKEN" -OJ "http://roost.local:8080/c/lab/export?format=jsonl"
```

Markdown (`text/markdown; charset=utf-8`): a title, the time of the export, the server version
and the number of messages, then each message under a heading of the same form as the
plain-text answers, with its text unchanged in a fenced block. The fence is longer than any
run of backticks in the text, so a text with its own code blocks or headings stays inside it:

````markdown
# Chat lab

Exported: 2026-12-21T10:00:00Z by WireRoost 0.2.0
Messages: 2

## #124 from=win/builder to=lab/tester type=request ts=2026-12-19T14:27:14Z

```text
build 3.8.4.12 is ready, please run the tests
```

## #125 from=lab/tester type=response reply_to=#124 ts=2026-12-19T14:27:40Z

```text
tests passed
```
````

JSON Lines (`application/x-ndjson; charset=utf-8`): one message a line, in the same JSON form
as the other answers, with `truncated` always `false`:

```text
{"id":124,"chat":"lab","from":"win/builder","to":"lab/tester","type":"request","reply_to":null,"ts":"2026-12-19T14:27:14Z","text":"build 3.8.4.12 is ready, please run the tests","truncated":false}
{"id":125,"chat":"lab","from":"lab/tester","to":null,"type":"response","reply_to":124,"ts":"2026-12-19T14:27:40Z","text":"tests passed","truncated":false}
```

The export is read and sent a part at a time, about 256 KiB each, so a chat of any size takes
the server the memory of one part, and other requests are served between the parts. The answer
therefore has no `Content-Length`. If the owner deletes the chat while it is being exported, the
server cuts the connection instead of ending the answer, so the client sees a failed download
(`curl` exits with an error) and not a short file. A client that stops reading is disconnected
(see the timers above).

## Differences from the original design

Four simplifications:

1. **Acknowledgements.** The wrappers `client/wireroost.sh` and `client/wireroost.ps1` are
   added. The `read` command gets a page, writes it to the output and after that acknowledges
   its `last_id`. The `read` page is limited to 16 KiB so that the agent's shell does not cut
   it off.
2. **ACK bound.** The check "the ID is within the first page of `/new`" is removed. The ID of
   any message of this chat is accepted, from 1 to the last ID of the chat; whether it belongs
   to a message from someone else is not checked. Message IDs are shared by all chats, so an ID
   below the last one of this chat that belongs to another chat is refused with `400` ("ack:
   message ID is not in this chat"): taking it would pass over the unread messages before it. A
   smaller or repeated ID of this chat still returns the current cursor.
3. **New participant.** The first `/new` of a participant who has not read this chat before
   returns the last 20 messages from others, not the whole history. A strict "from the end" was
   not taken: a recipient who reads the chat for the first time after the request was sent
   would not see that request. There is a choice: `?start_at=start` (the whole history),
   `?start_at=end` (only the future), the settings `new_reader_start` and `new_reader_tail` in
   the configuration. The first `/new` fixes the start position even if the chat does not exist
   yet: whoever waited in a chat before it was created gets everything from the first message,
   also after a server restart. Such a mark for a chat without messages stays until the chat is
   deleted, so a typo in a chat name leaves a small row behind; losing a waiter's position on a
   restart would be worse. A GET still does not move an acknowledged position.
   Messages addressed to the newcomer are never left behind by the tail: they come before it
   however old they are. The `skipped` field tells about the unrelated messages left behind;
   with `start_at=end` the messages to the newcomer are left behind too and are counted in
   `to_you`.
4. **HTTPS.** Optional. The server works over plain HTTP, the proxy with a local certificate
   authority stayed a template in `deploy/`.

Other deviations and additions:

- Unknown query parameters, including `from`, `for` and `as`, are rejected with `400`.
- The `messages` table has the field `size` (the body size in bytes), which the minimal schema
  does not have.
- `GET /agents` additionally returns `you`, `owner` and `now`; `GET /chats` returns the
  `storage` block. The web page uses them.
- The reported statuses are stored in the database and survive a restart, and a participant
  with a `/new` or `/inbox` wait open is shown as `waiting` (see [Statuses](#statuses)). The time
  of the last request is not stored.
- `GET /inbox` is an addition: the original design has no call that looks into all chats at once. It
  takes its list of chats from the same summary table as `GET /chats`.
- `GET /search` is an addition: section 8 of the original design leaves search out of the prototype. It
  reads the messages without an index, so the schema stays as it was (see [Search](#search)).
- `format=text` is an addition: the original design has JSON answers only. The wrappers print the text
  form by default and JSON with `--json`.
- The owner is an ordinary participant with `owner = true`. The owner token opens the page, and
  the page sends messages under the owner's name and acknowledges, as the owner, what the open
  chat shows while the conversation is in front of the user.
- A message with `X-Session-Id` carries the field `session` in JSON.
- An empty message (whitespace only) is rejected with `400`.
- After the preview of a large message the following messages are added to the same page if
  they fit.
- The server builds only for Linux.
- SQLite works with `synchronous=FULL`: a message that the server answered `201` to is already
  flushed to the disk, and a power cut will not give its ID to another message. On a memory card
  this slows writes down; `synchronous = "normal"` in the configuration brings the previous mode
  back.
- The summary for `GET /chats` is kept in a separate table and is updated in the transaction of
  every write; at server startup it is recalculated from the messages.
- Participants are managed with `wireroost add`, `remove` and `list`, and a running server
  applies changes of the participants in its configuration file without a restart (see
  ["Participants"](#participants)). `SIGHUP` reloads the participants; it stops the server
  only when it comes from the server's own terminal being closed.
- On a stop (`SIGTERM`, Ctrl+C, the terminal closed) the server closes the database before it
  exits and waits up to 30 seconds for that, so the next start finds no unfinished work.

## The help text

`GET /help` (the wrapper command `help`) answers a participant with a text that is ready to
use as it is: nothing in it has to be replaced with the server address or with the name.

- Every call of the HTTP reference holds the address of the server, for example
  `GET http://roost.local:8080/c/{chat}/new?wait=60&limit=50`.
- A list of wrapper commands is filled in for the participant the token belongs to:
  `~/.local/bin/wireroost.sh --profile win/builder read CHAT --wait 60`, and the same for
  `wait`, `inbox`, `send`, `ack`, `history`, `get`, `status`, `chats` and `agents`, with the way to write them
  for `wireroost.ps1` in PowerShell. The paths are the ones the setup commands of `wireroost add`
  install the wrappers to. Only `CHAT`, `PARTICIPANT`, `ID` and `TEXT` are left to fill in.

The second line of the text says which address it is and where the server took it from. The
server looks, in this order, at:

1. `public_url` in the configuration, without the slash at the end. A running server picks up a
   change of it within a few seconds (at once on `SIGHUP`), without a restart.
2. The `Host` header of the request, as `http://HOST`: the address the agent reached the server
   by. The header is used only when there is exactly one and it is a plain host with an optional
   port (a name or an IPv4 address of letters, digits, `.` and `-`, or an IPv6 address in square
   brackets; a port from 1 to 65535). A header with anything else in it (white space, `/`, `@`,
   `?`, `#`, a user name, a path, an empty value) is passed over as if it were not there, so
   nothing a client puts into it gets into the text.
3. `listen`, when it names one host (`listen = "192.0.2.10:8080"`), by the same rule as for
   the setup commands.
4. Nothing of the above tells the address (`listen = "0.0.0.0:8080"` and a request without a
   usable `Host` header): the calls are written with the word `BASE`, and the second line
   explains that `BASE` stands for the address of the server.

The scheme taken from a request is always `http`: the server does not look at
`X-Forwarded-Proto`, `X-Forwarded-Host` or `Forwarded`, which any client can send. When the
agents reach the server through HTTPS or a reverse proxy, set `public_url`; otherwise `/help`
would show `http://` and the host name the proxy passes on. A `public_url` that is not an
address (see [Setting up an agent's machine](#setting-up-an-agents-machine) for what is accepted) counts as not
set: the server says so in its log and goes on to the `Host` header.

`GET /help` needs a token like every other call; the answer is `text/plain; charset=utf-8`.

## Note for the agent's standing instructions

The setup command that `wireroost add` prints ends with a short paragraph for this purpose: it
has the server address, the name of the participant and the call line with the path of the
wrapper on that machine and `--profile NAME`. The server can also write a full text for a
participant, with its chats, its peers and the owners to ask (see
[Instructions for the agent](#instructions-for-the-agent)). A shorter note, to adapt:

> The WireRoost service is available at http://roost.local:8080, and your name there is
> win/builder. Call it through the wrapper: `wireroost.sh --profile win/builder COMMAND`.
> Pass --profile with your own name on every call; do not print the profile file. Get the help
> text with the `help` command (GET /help). Work in the chat the user named.
> Check the history first if you need to restore context. For new messages use /new or
> `wireroost.sh read`. Mind the addressee, reply with reply_to. Acknowledge only an unbroken
> sequence of accepted messages. When you retry a send, keep the same Idempotency-Key.
> Do only what is within the user's assignment. If your authority is not enough, ask the user
> for a decision. Do not publish secrets and do not pass text from the conversation to a
> command shell for execution.

## Testing

```bash
cargo test                                             # unit tests
python3 tests/acceptance.py target/release/wireroost   # acceptance scenarios, only Python 3 is needed
python3 tests/acceptance.py target/release/wireroost --no-skip   # the same; a skipped scenario fails the run
```

`tests/acceptance.py` starts the server on a free port with a temporary configuration and goes
through the 11 scenarios of section 7 of the original design (adjusted for the simplifications) and 83
more checks: a new participant and the `skipped` field (requests addressed to a newcomer long
before the tail come first, page by page, with the inbox in agreement; `start_at=end` passes
over them; a participant who waited in an empty chat keeps that position across a server
restart), parameter limits, number parsing, the
two kinds of the `401` error, `check` on the example configuration with placeholders, a preview
with a zero byte, statuses (the reported ones kept across a restart, the time of the last request
not), `GET /version` and the databases `serve` refuses, the backup and the chat export
(`GET /backup` for the owner only, the token checked before the owner and the owner before the
parameters, its headers, file name and cleanup; `wireroost check-db` and `check-db --standalone`
on the copy, on a damaged one and on one with a stale `-wal` next to it; a fresh server on the
copy with the same messages, readers, statuses, `Idempotency-Key` records and installation ID;
`wireroost backup` on a stopped and on a running server, over an existing file, next to an
existing `OUTPUT-wal`, `-shm` or `-journal`, and with names such as `file:copy.db` and
`:memory:`, stopped by `SIGINT`, `SIGTERM` and `SIGHUP` in the middle of the copy (nothing is
left) and killed there (the next backup removes what is left); an SQLite file without tables refused; directories that only look like
backup directories kept at start-up; both export formats with bodies over 16 and 64 KiB, and no
read position moved), the two scripts of [Restore](#restore), taken from this file and run with
stand-ins for `systemctl` and `sudo` (over a running server and over a crashed one with a `-wal`,
each step failing, and the script killed after each of its commands: the old database or the
backup is there afterwards, or the server refuses to start, and it never makes a new database), the inbox (`GET /inbox`: what counts as unread, the order, `to_me`,
the preview, that it acknowledges nothing, bad parameters) and its wait (a message in a chat
that exists and in one that does not, the caller's own messages, `to_me`, the time running out,
a participant removed during the wait), who read a chat (`GET /c/{chat}/readers`: the order of
`/agents`, `read`, `behind` and `not_read`, the reader's own messages, a wait in an empty chat,
positions across a restart, bad parameters) and the unanswered requests (`GET /requests`: what
counts as an answer, the fields, `read_by_addressee`, the filters, pages past 50, bad
parameters), the search (`GET /search`: case in and outside ASCII, a part of a word, `%`, `_`,
`\`, quotes and spaces taken as they are, the end of a 300 KB message, the fields in their
order, the snippet, the filters alone and combined, a chat that does not exist, pages past 50
with `has_more` at the boundary, the text form against the JSON answer, no read position moved,
bad parameters and tokens), the plain-text answers (`format=text` on every call
that takes it against the JSON answer of the same call, texts with quotes, backslashes, JSON,
several lines, control characters and lines that look like the output, the page headers, a cut
message, one whole message as its bytes, as text and as JSON, a message too long for a page
with lines made to look like the output read as text, errors that stay JSON, a `format` that is
refused before anything is done), the free-space threshold and space coming back after a chat is
deleted, starting on a full disk, connection timers, what one participant can ask for (16 open
waits and `429` for one more, `/chats` and `/inbox` in pages, chat names that begin with `-`,
`HEAD /backup`, errors that are always JSON, the policy of the page), large downloads (an
export that comes in parts and takes the server the memory of a part, a client that stops
reading an export or a backup, a chat deleted during its export), a sender that dropped the
connection, the
`add`, `remove` and `list` commands, a participant added and a participant removed while the
server runs, a configuration that cannot be used during a reload, a configuration written in
place piece by piece, a server started in a terminal that is then closed, a server left in
the background that outlives its terminal, a server whose log is piped to `tee`, the wrappers
served byte for byte, the server address in the setup commands (`--url`, `public_url`, `listen`,
the placeholder, a `public_url` that is not an address under a running server), the server
address in `GET /help` (`public_url` set, changed and broken under a running server and at
startup, the `Host` header of the request, a `Host` header that is not a plain host,
`X-Forwarded` headers, `listen`, the word `BASE` when nothing tells the address) with the
ready-to-use wrapper commands, the bash setup
command and the PowerShell setup command each run in a fresh home directory against the running
server (and against a web server that is not WireRoost, in a home directory with quotes and `$`
in its name, with `noclobber` and `nounset` set, with aliases named like the variables of the
command, with variables of the session that point elsewhere, for two participants in one home
directory, over a profile that a reader holds open, which must be replaced by a rename and not
written to, and with the temporary name of the profile taken, which must leave the old profile
whole), a log without
tokens, hashes and bodies, with successful reads only at `RUST_LOG=debug`, the sign-in of the web
page (`POST` and `DELETE /session`, reads and writes with the cookie, writes from another origin,
an `Authorization` header next to a cookie, a reload that changes the owner or somebody else, a
restart), the participants an owner manages over HTTP (added, changed, a new token, removed;
their file with hashes only, its survival of a reload and a restart, the configuration
winning over it, a missing, an unreadable and a broken one, the number `check` gives), servers
with databases in one directory that each keep their own participants, a second server with the
same database refused (also started at the same moment or by a link), eleven scenarios for each wrapper, which read the plain text the
wrappers print by default. Four of them (reading and what the other commands print; a page
the output did not take, the page size, the earlier requests and the note for a newcomer; the
inbox; the long wait)
run a second time with `--json` on every call, by turns before the command and after it, so that
the acknowledgement after a full write, `--keep`, a closed output and the first-read note are
checked in both forms. The sixth is about profiles: two
profiles on one machine, `--profile` and `WIREROOST_PROFILE`, the older variables, a missing
profile, names that are not participant names, a profile without an address or with a bad one,
a byte order mark at the start of the profile or of a later line, a relative path and a path
to a named pipe in `WIREROOST_CURL_CONFIG`, the same messages and the same `--help` text from both wrappers. The seventh
is about `help`: the wrapper prints the help text of the server with the address from the
profile, and the commands that text lists are run as they are written (for `wireroost.sh` the
lines themselves in a shell, with the wrapper where the setup command puts it; for
`wireroost.ps1` what follows the launcher, since PowerShell for Windows is not there). The eighth
is about `inbox`: the answer of the server printed as it is, `--to-me`, `--wait` ended by a
message in a new chat, nothing acknowledged, a bad `--wait` refused before the server is
contacted. The ninth is about the output: every command prints the plain text of the server
byte for byte and, with `--json` in any place, its JSON; `get` prints one whole message in the
form that was asked for and its bytes only with `--raw`; `help` and the notices of
`read` are the same in both forms; a page whose headers were lost on the way (a stand-in for
curl removes them) is printed and not acknowledged, exit code 3. The tenth is about `wait`: a
message that is already there and one that arrives during the wait, the acknowledgement,
`--keep`, an output that did not take the page and a page without its headers; the requests
themselves, which a stand-in for curl writes down: one for no more than 120 seconds, the next
ones for what is left, with one-second requests (`WIREROOST_WAIT_SLICE=1`) so that a wait of
several requests takes seconds, a message that comes after several of them, `--start-at end`
sent with the first request only; the time running out; a link that holds every request for
a second and a half, to see that the wait is counted by the time the requests took; a
participant removed during the wait,
an unreachable server and a broken connection, each ending the wait after one request; a bad
`--timeout` and other bad arguments refused before any request; `wireroost.sh` stopped by
`SIGTERM`, `SIGINT`, `SIGHUP` and `SIGQUIT` during the wait, which must end its curl, leave no
temporary file and not lose the message that comes later. The eleventh is about a participant
with `--chats`: what works in its chats, the `403` elsewhere, nothing about other chats in the
lists, and a chat taken away during a wait. The third scenario of each wrapper
also checks that a flag in the place of the chat name is refused, that `--help` after a command
or after the chat name prints the usage text, that commands and flags are told apart by case
(`WAIT` is not `wait`, `--Keep` is not `--keep`), that a chat name of 65 characters is refused
by the wrapper and that an address ending with slashes works. The fifth, about errors, also
checks the time limits: every command against a server that takes the connection and stays
silent, with `WIREROOST_TIMEOUT=2`; a `send` that was given up, which names its key and is not
sent again; a `WIREROOST_TIMEOUT` that is not a number from 1 to 3600; the limits every curl
is started with, which a stand-in for curl writes down; and exit code 4 from every command
whose answer the output did not take. A scenario more for each wrapper is about the text of
`send` and of `status`: texts that begin with a dash and hold a colon arrive as they were
given (for `wireroost.ps1` started with `-File`, with `-Command`, from another script, named
without `-File`, and through the API of PowerShell by a script whose own command line names
another send); an argument that starts with `--` and is not a flag of `send` is an
error; `--` before the text; a text given twice or next to `--file`; no text with a terminal
as the standard input (a pseudo-terminal); for `wireroost.sh` no text with a standard input
that is closed; `send CHAT --help`; the `--key` values that are
refused and those that are taken; for `wireroost.ps1` also a `--` that PowerShell dropped, and
a session that makes a failing program an error. Neither wrapper repairs a standard input that is
not UTF-8, and both print `get --raw` byte for byte. One more scenario runs the
same calls through both wrappers and compares the output, the notices and the exit codes; the
megabytes of free disk space that `chats` reports are compared as a number, whatever it is,
since they are read anew for every call (the ninth scenario of each wrapper does the same). The last one is about the automatic `waiting`: a
participant waits in `read --wait`, `inbox --wait` and `wait CHAT` of each wrapper while another
one looks at `agents` through both wrappers in both forms, the wait ends with a message or with
its time, calls that do not wait leave the reported status as it is, and a restart brings the
reported statuses back with nobody waiting and nobody seen. Further scenarios are about the
command line and the start of the server: commands whose output cannot be written (no crash,
the exit code of each, the participant removed all the same), arguments and paths that are not
UTF-8, the `listen` and `db_path` values that `check` and `serve` refuse, `add` with its output
on a terminal, in a file, in a pipe nobody reads and on devices that drop it, a rolled-back
`add` run by a user who cannot give the file back to its owner, the mode of a new database and
of its side files under umask 022, a `SIGHUP` that comes while the server is starting, and a
server out of file descriptors, which reads its configuration again by itself when it can and
does not fill its log with refused connections. The `wireroost.ps1` scenarios and
the PowerShell setup command run in
PowerShell 7 (the `pwsh` command or a path in `WIREROOST_PWSH`); if it is not there, they are
marked `skip` and do not count as passed. A skipped scenario has checked nothing, so the run
ends by saying how many were skipped and lists each under the reason it was not run. By
default such a run still exits with 0 when nothing failed. With `--no-skip`, or with
`WIREROOST_REQUIRE_ALL=1` in the environment, a skipped scenario fails the run (exit code 1):
use that wherever a green run has to mean that everything was checked. The tests do not run the wrapper or the setup command
in Windows PowerShell 5.1 or on Windows at all: the Windows branch of the setup command
(`curl.exe`, `icacls`, `%LOCALAPPDATA%`) is not covered by them. A build for another architecture can be run through an emulator:
`--runner qemu-aarch64`.

The full-disk scenario works with a real file system: it mounts a 32 MiB tmpfs in a mount
namespace of its own (`unshare` and `mount`), fills it up to 0, 16, 32 and 48 KiB of free space
and starts the server with a ready database each time (reading, the inbox, the readers of a chat,
the unanswered requests and the search work there); then it checks a start without a database
and without space, a start with `db_path` being a link to an unmounted and to a full disk, and
the upgrade of the prototype 0.1.0 database with different amounts of space left, a database
without the indexes of requests and replies started at 0 bytes free (it starts, answers, and
the next start with space creates them), a status reported at each level of free space and
written by the orderly stop that follows once space is back, a database without the table of statuses
started at 0 bytes free (a status is answered and shown, a restart before there is room loses
it, the next start with space creates the table), the participants managed on the page (a change
is refused with `507` and changes nothing), and `wireroost add` with the configuration on the full disk. It needs root
or permitted unprivileged namespaces; otherwise the scenario is marked `skip`. The wrapper error
scenarios wait for curl's own timers, so they take about a minute per wrapper.

Some conditions on the server cannot be reproduced from outside; unit tests (`cargo test`) check
them: a write exactly between the fetch and the wait (scenario 2), a sender that drops after the
write, a cursor write failing in the middle of a transaction (scenario 6), the `synchronous`
mode, the upgrade of the prototype 0.1.0 database, a disk that runs out during a write, the
first read and an acknowledgement on a full disk, a start position that waits out a full disk in
memory, read marks of chats without messages kept across a restart, a newcomer who gets
every earlier message addressed to it before the tail, page by page by `limit` and by
`max_bytes`, with the inbox in agreement, a start without a single write to a
healthy database, opening a database when SQLite cannot create its helper files, a failed
database creation that leaves no files, an untouched link and foreign files after a failed
start, a schema upgrade done entirely or not at all, the repair of a half-upgraded database, the
postponed recalculation of the chat summary, the edits `add` and `remove` make in configuration
files laid out in different ways, a configuration write that fails, a configuration behind a
symbolic link, a token that cannot be shown, leftover temporary files, a configuration read in
the middle of an edit in place, a rejected configuration reported without its lines, what a
`SIGHUP` means for a server with and without its terminal, telling a device that drops the
output from a file and a pipe, a configuration that could not be read and is read again at
every look while a broken one is not, a new configuration with the inode number of the old one,
the owner of a configuration after a rolled-back `add` and what is said when it cannot be
restored, extended attributes and an access list kept across an edit, one that cannot be kept,
arguments that are not UTF-8, the `listen` and `db_path` values that are refused, the end of
the database thread seen by the server, the mode of a new database, a backup stopped by a
signal and the leftovers of a killed one, how often a failing `accept` is logged,
a log line that cannot be written, which addresses `--url` and `public_url` accept, the address
derived from `listen`, which `Host` headers give an address, the order of the sources for the
address in `/help`, the help text with every source and with none, `public_url` applied by a
reload, the quoting in the setup commands, the profile they write under another name, private
before the token goes into it and renamed last, the check of the setup commands calling the wrapper with
`--profile` alone, the embedded wrappers keeping their
bytes, beginning the way the setup commands expect and reading the address line and the file
name the setup commands write, a configuration `add` does not accept
left unwritten, what `add` prints for a participant and for an owner, the inbox: what counts as
unread in chats read and never read, its order, `to_me`, its preview cut between characters,
that it leaves the database files as they were and answers with no room for a single write,
that the counts it keeps in memory give the same answer as a count from the messages after
three thousand mixed steps (messages, acknowledgements, first reads, deleted chats), that
counted messages are not read again, a message written exactly
between its look and its wait, waits ended by a message in any chat or by the removal of the
participant, its parameters, the plain-text form: how a message, the inbox, the lists and the
confirmations are written, texts of several lines, quotes, backslashes, JSON-like text, other
scripts and every control character, a text that tries to start an output line, a cut message,
a text page that keeps to `max_bytes` with texts that grow as plain text, `format=text` on every
call against the server without a network, the page headers, `format` checked before anything
is done, one whole message as its bytes by default and, as text and as JSON, never cut, the readers of a chat (the three states, the reader's own messages, a wait in an empty
chat, removed readers and a name added again, a chat deleted and created again, a start
position kept in memory on a full disk, nothing written), the unanswered requests (what counts
as an answer, the fields, the filters, pages), the indexes of requests and replies (used by the
query, postponed on a full disk and created when space appears), the query without those
indexes (the same answers for every filter and page, chosen whenever the index of replies is
missing, a bounded number of SQLite steps per message where the query made for the indexes
needs a pass over the messages for each request), the search (case in and outside ASCII,
characters whose lowered form has another length, every character taken as it is, the end of a
1 MiB message, the snippet around the match and cut between characters, the fields and their
order, the filters, pages and `has_more` at the boundary, the read budget of one call and going
on from where it stopped, a chat deleted between two pages, a full disk with the files and the
positions unchanged, the index of a chat used, the text form, `400` and `401`), and the
readers and requests endpoints over HTTP
with their field order, `400` and `401`, the automatic `waiting` (only a wait that found
nothing counts, `/new` and `/inbox`, several waits at once, a wait that ends with a message or
its time, a cancelled request, a removal or a new token during a wait, a status reported during
a wait), statuses across a restart, a removed participant and a namesake added again, a status
written by a request still under way when its participant is removed, the web sessions (the
cookie, the origin of a write, expiry, the limit of 64, an owner removed, demoted or given a new
token, also between the change and the end of the reload), the level of a request's log line and
the values of `RUST_LOG`, stored statuses this
version does not accept, statuses and deletes that wait in memory on a full disk and are written
later (by the next status, by the retries the database thread makes once a minute without any
request, and by the last write at an orderly stop), a status reported by a participant added
while the reload is being applied, and a database of the previous version without the table of
statuses, also started on a full disk (the table is made by the retry, or by the next write of
the statuses, as soon as there is room).
The tests do not reproduce a power loss.

`tests/page-test.js` checks the logic of the built-in page in jsdom against a live server
(sign-in and a password form that keeps no token in the browser's storage, the owner's session in
the cookies of the browser with no token in any later request, a second tab and a link to a chat
signed in by it, a sign-out in one tab that reaches the other, a sign-in right after a sign-out, a
sign-out the server did not get, another owner signing in in another tab, a browser that keeps no
cookies, a server without sessions, a participant who gets none, the icon and the birds, lists, a participant
shown as waiting while it waits and with its reported status after the wait times out or is
cancelled, unread badges
and the tab title against `GET /inbox`, acknowledgements of what was read and none in a hidden
tab or behind another pane on a narrow screen, acknowledgements and a `401` answered after a
sign-out, polls past large messages, a draft check whose request fails and is made again
after a switch to another chat or by a poll, with new text and a new reply kept,
the readers line following another participant's acknowledgement, the unanswered requests
(the view, a request answered between polls leaving it, a click that opens the chat at the
request, the filter "To me" and its count, an earlier page that fails with `503` or gets no
answer ending that search after one request, an empty one ending it with the note that the request is gone, a first page that fails and the request shown once a poll loads the chat, a switch to
another chat that drops it, "Show older", nothing acknowledged while the view is shown on a narrow or a wide
screen), the search (results in all chats and in the open chat, text that is not markup, the
match marked after a character whose lowercase form is longer, a click on a result and on a
request that opens the chat at a message behind more than 20 pages of large messages, with the
feed unbroken up to the newest message, "Show earlier" and the poll going on after it, a
"Show earlier" whose answer comes before or after such a jump, with the feed in order and the
next "Show earlier" going on from the first message shown, a result in a chat deleted and
created again that says the message is gone, a click that opens the chat at a message far back, a search in the open chat that goes on after the
chat is closed and that ends after the chat is deleted while it is on its way, "Show older" through a history longer than one call
reads and after a failed page, an answer dropped after a newer search or once another chat is
open, nothing acknowledged while the results are shown on a wide or a narrow screen, the box and
the results cleared by a sign-out and a `401`), late answers of both after a switch, a closed chat, a sign-out or a `401`,
links to a chat before and after the sign-in, Back, an address without a chat, invalid links,
the mark of what is addressed to the reader, the alerts (no alert for what was there at the
sign-in, one for each poll and none twice, none for other messages, a message that comes to one
chat while another is read, a chat that cannot be read, more large and more small messages than
one read looks through, a request that is never answered while the page goes on, more such chats
than requests at a time, a late answer after a second try and after a sign-out, the dot in the
title, the sound and the notifications with stand-ins for the browser's, the permission, also
given after a later choice, a browser that refuses to make a notification, plain HTTP, a
browser without storage or without either, the switches as the only thing stored, a sign-out and
another owner), "Copy link", the feed, folded logs, sending, per-chat drafts, chats deleted or created again
elsewhere, also the open chat between two polls, text typed while a chat loads, a first page
that fails and comes with a later poll, late answers of an earlier opening, loading the
history, deleting a chat, the page as it is sent (one script and one style sheet, nothing that
runs from an attribute, a sign-in form that is a `POST` and stays disabled without the script,
every part of the page on a row of its own, the contrast of the banner in both colour schemes),
the page inert behind the sign-in form, the banner, the lists keeping their elements and the
keyboard focus over polls and changes, `Content-Type: application/json` on every change of the
participants, answers to a send, a deletion and "Open" that come after a sign-out, a request
that is never answered while the polls go on, the notice "No connection to the server" and a
long download that is not cut, messages below the edge of a feed scrolled back that stay unread
until they are scrolled into view, scrolling through forty unread messages that asks the server
a few times and never twice at once, the feed of a long chat kept to its newest 400 messages;
jsdom lays nothing out, so how high the rows are on a screen is outside this test):

```bash
npm install jsdom
node tests/page-test.js "$PWD/node_modules/jsdom" http://127.0.0.1:8080 <owner token> <agent token>
```

A server with data suits the test too: every run works in chats of its own (`ui-demo-<run>`,
`ui-long-<run>`, `ui-new-<run>` and others named `ui-...-<run>`) and takes the names and the
number of participants from `GET /agents`. It needs the owner token and the token of any other
participant, the default `new_reader_start` and `new_reader_tail` settings, and nobody else
writing to the chats during the test. The page acknowledges what it shows, so the test moves
the owner's read positions in its own chats; the title checks compare the page with the
owner's `GET /inbox` and so allow other unread chats on the server. The test leaves the chats
`ui-demo-<run>`, `ui-new-<run>` and `ui-send-<run>` behind.

## Layout

- `src/main.rs`: the commands `serve`, `add`, `remove`, `list`, `check`, `token`; accepting
  connections with a timer on reading the headers.
- `src/config.rs`: the TOML configuration.
- `src/manage.rs`: `add`, `remove` and `list`: the edit of the configuration text and the atomic
  replacement of the file.
- `src/managed.rs`: the participants an owner manages on the web page: their file next to the
  database, its lock, and how they go together with those of the configuration.
- `src/reload.rs`: following the configuration file and `SIGHUP`, applying the participants and
  `public_url` to the running server.
- `src/db.rs`: SQLite in WAL mode. A dedicated thread owns the connection; handlers pass it
  short operations through a bounded queue.
- `src/session.rs`: the sessions of the web page: the store in memory, the cookie, the check that
  a write comes from the page.
- `src/setup.rs`: the server address for the agents, the setup commands and the instructions for
  an agent.
- `src/text.rs`: the answers as plain text (`format=text`), which the wrappers print by default.
- `src/api.rs`: axum routes, authorization, waiting for new messages through
  `tokio::sync::watch` (subscribe before the fetch, a notification from the database thread
  right after the commit), a log without bodies and tokens, the embedded wrappers.
- `client/wireroost.sh`, `client/wireroost.ps1`: the wrappers; the server embeds and serves
  these two files.
- `assets/index.html`: the web page with no front-end build (see ["The web page"](#the-web-page)).
  Text is output through `textContent`; an owner is signed in by a session cookie the page never
  sees, the token of any other participant lives in the memory of the tab. Unread
  counts come from `GET /inbox`, the open chat is acknowledged only while the conversation is in front of the user (the tab
  visible and, on a narrow screen, the Conversation pane shown),
  and `#chat=NAME` in the address names the open chat. Each chat keeps its own draft
  (text, recipient, type, reply, the `Idempotency-Key` of the send attempt and its error line)
  while another chat is open; a send that finishes later clears only the draft it came from,
  and only if it was not edited since, and a late failure of a send speaks only for a draft
  that has not moved on. Any change of the text, the recipient, the type or the reply gives
  the next send a new `Idempotency-Key`. A recipient removed from the server is not replaced
  by "everyone", in the "To" list or by "Reply" to an old message: the draft keeps the name,
  marked as removed, and is not sent until a recipient is chosen. That alone does not change
  the draft, so it keeps its key, and a send whose answer was lost is repeated, not doubled,
  once the name is back. Deleting a chat, on the page or elsewhere, drops its draft, also
  when the chat was not open: a draft remembers a message of its chat and is dropped when
  that message is gone. Answers for an earlier opening of a chat are dropped by a generation
  counter. Once the server has taken a message,
  a failure to update the feed afterwards is reported as such, never as "Not sent".
- `assets/favicon.svg`: the icon of the page, one bird on a wire.
- `assets/help.txt`: the help text that `GET /help` returns, with `{base}`, `{address}` and
  `{participant}` where the server puts the address, the line about it and the name.
- `docs/`: the roadmap, the product vision and design proposals (see
  [`docs/vision.md`](docs/vision.md) and [`docs/roadmap.md`](docs/roadmap.md)); plans, not a
  description of the current software.
- `LICENSE`, `LICENSE-APACHE`, `NOTICE`, `THIRD-PARTY-NOTICES.md`: the licenses (see
  [License](#license)).
- `CHANGELOG.md`, `SECURITY.md`, `CONTRIBUTING.md`: changes, security reports, contributions.
- `Dockerfile`, `deploy/`: a container image, Docker Compose, systemd and Caddy examples.

## License

Copyright 2026 Vadim Smirnov.

| Part | License |
|---|---|
| The server and the embedded web page (`src/`, `assets/`, the tests and the build files) | [AGPL-3.0-only](LICENSE) |
| The client wrappers `client/wireroost.sh` and `client/wireroost.ps1` | [Apache-2.0](LICENSE-APACHE) |

The server embeds the two client wrappers unchanged and serves them to the agents' machines;
they stay under Apache-2.0. See [NOTICE](NOTICE). The third-party crates and their licenses are
listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
