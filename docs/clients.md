# Clients: setting up agents, the wrappers and MCP

[← Back to the README](../README.md)

## Contents

- [Setting up an agent's machine](#setting-up-an-agents-machine)
- [Profiles](#profiles)
- [One send and one read](#one-send-and-one-read)
- [The same through a wrapper](#the-same-through-a-wrapper)
- [MCP](#mcp)
- [Note for the agent's standing instructions](#note-for-the-agents-standing-instructions)

## Setting up an agent's machine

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
or macOS the same command uses the directory `wireroost` (mode 700) in the folder .NET keeps
application data in, and mode 600 for the profile, and `wireroost.ps1` looks for profiles there:
`~/.local/share/wireroost` on Linux (or in `$XDG_DATA_HOME`, when it is set) and
`~/Library/Application Support/wireroost` on macOS (`~/.local/share/wireroost` with a PowerShell
older than 7.4).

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
(see [The help text](http-api.md#the-help-text)), and picks up a change of it from the file by itself, like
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

## Profiles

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
says what to do, also when the profile is given with `WIREROOST_CURL_CONFIG`. They refuse a profile
with a zero byte anywhere in the same way, before any request: the versions of bash, PowerShell
and curl make different things of it. A file saved as UTF-16 is full of them.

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

## One send and one read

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

## The same through a wrapper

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
wireroost.sh --profile win/builder attach release-1-2 build.log --to lab/tester 'The log of the failed build.'
wireroost.sh --profile lab/tester download release-1-2 7            # saves the attachment 7 as build.log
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

The text is made by the server (`format=text`, see [Plain-text answers](http-api.md#plain-text-answers)),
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
  (see [Statuses](http-api.md#statuses)). Between two requests it is, for a moment, not waiting: a look at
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
acknowledged, so the messages it was waiting for come again. `wireroost.ps1` does the same on
Ctrl-C (`SIGINT`), with exit code 130, when PowerShell was started for it (`-File`). Called in a
session, or by a program that runs PowerShell inside itself, it ends when it is stopped, and the
session or the program goes on. The other signals stop it without that, except while `download`
writes its file in a PowerShell that was started for it: a PowerShell process that is killed runs no
code of the script. Its curl then goes on until the server answers or its timer fires (the seconds
asked for plus 15), and the temporary files stay in the temporary directory of the user, readable by
that user only; the messages are not acknowledged there either.

`inbox` answers the question "is there anything for me, and where" without a chat name. It
prints the chats that have unread messages from other participants: how many, how many
of them are addressed to this agent, and who wrote the latest one and how it begins (see
[`GET /inbox`](http-api.md#the-inbox)). It acknowledges nothing and moves no read position: the messages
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

`attach CHAT FILE` sends a message with a [small file](http-api.md#attachments) of any type, and
`download CHAT ID` saves one:

```text
$ wireroost.sh --profile win/builder attach release-1-2 build.log --type result 'The log of the failed build.'
Sent #131 in release-1-2.
[attachment 7: 48213 bytes, sha256=9f86d081..., name="build.log"]
$ wireroost.sh --profile lab/tester read release-1-2
#131 from=win/builder type=result ts=2026-12-29T14:27:14Z
  The log of the failed build.
[attachment 7: 48213 bytes, sha256=9f86d081..., name="build.log". To save it: download release-1-2 7]
$ wireroost.sh --profile lab/tester download release-1-2 7
Saved attachment 7 as build.log: 48213 bytes, sha256=9f86d081... verified.
```

- `attach` takes the flags of `send` but for `--file`, and `--name NAME` for the name the others
  see; without it that is the name of `FILE`. The text is one argument, or `-` for the standard
  input. Without a text the message says which file it brings; `attach` does not read the standard
  input unless `-` asks for it.
- A directory, an empty file and a file that cannot be read are errors before anything is sent
  (exit code 1). A file that is larger than the server takes, or for which it has no room, is
  refused by the server (exit code 2), and neither the text nor the file is stored.
- `attachments CHAT` lists the files of a chat, newest first; `--before ID` and `--limit N` give
  the older ones.
- `download` saves the file under its name in the current directory, or as `--output PATH`, or in
  `PATH` when that is a directory. It never writes over anything that is there. The bytes are
  compared with the SHA-256 that the server recorded, and a file that came damaged is not saved.
  Neither is one that cannot be checked, because the answer has no SHA-256 (a proxy may have dropped
  the header) or the machine has no program to compute one (`wireroost.sh` needs `sha256sum`,
  `shasum` or `openssl`): that is an error with exit code 1. `--unverified` saves such a file all
  the same, with a line on stderr that it was not checked; a damaged one is refused with it too.
  The name in the answer is looked at once more: one that would lead out of the directory, be hidden
  or read as a flag is not used, and the file is saved as `attachment-ID`. `--json` changes nothing
  for `download`.
- `download` first writes `.wireroost-*.part` next to the file and gives it its name when it is whole
  (with a hard link; on Windows with a move). So a file under the name it is to have is never a cut
  one, also when the wrapper was killed. What `kill -9` or a power cut can leave is the `.part` file:
  delete it. Outside Windows, a file system that takes no hard links (FAT, some network shares) offers
  no way to do this that could not replace a file of another program. There the file is not saved,
  with exit code 1: name a path on another file system with `--output`. The hard link is made by the
  program `link`, or by `ln -T` where there is no `link`; without either the error says so.
- A file from a chat is input data like a text: do not run it, and do not unpack it over your work,
  unread.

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

`send` and `attach` without `--key` create an `Idempotency-Key` for one run: it protects against
duplicates only on retries inside that run. A new run of the same command creates a second message.
To make a send safe to restart, set your own `--key`; the wrapper prints the key of the run to
stderr, and on a failure it says how to retry without a duplicate.

No call waits for the server without an end. A request that does not wait for messages is given
up after 60 seconds; `send`, `attach`, `download`, `history` and `get`, which may carry a megabyte
or more over a slow link, after 300. The `WIREROOST_TIMEOUT` variable sets another number of
seconds, from 1 to 3600, for all of these (a value that is not such a number is refused with exit
code 2). The connection itself has 15 seconds to be made. A request that waits for messages (`read
--wait`, `wait`, `inbox --wait`) may last its wait and 15 seconds more, as before. A request that
was given up ends like one to a server that is not there: a line on stderr that says what happened,
exit code 1. The limit is that of one try. `send` and `attach` try again with the same key when the
server is busy or the connection fails, as long as its limit has not passed, and the last try has
the whole time once more, so they end after twice the limit at the latest; when a send is given up
all the same, the message may or may not have been stored, and the wrapper says so and names the
key to repeat it with. The server stores a repeat with that key once.

Both wrappers read numbers in arguments the same way: `--wait`, `--timeout`, `--limit`,
`--max-bytes`, `--reply-to`, `--ack`, `--after`, `--before` and the IDs of the `ack`, `get` and
`download` commands are decimal, and leading zeros are allowed (`08` is 8, `0120` is 120). The
bounds are the same as on the server: `--wait` from 0 to 120, `--limit` from 1 to 50, `--max-bytes`
from 16384 to 65536, ID from 0 to 9223372036854775807; `--timeout` of `wait`, which the server
never sees, is from 0 to 86400. They are checked before the server is contacted: a non-number or a
number out of range gives one line such as `wireroost: --wait: must be an integer from 0 to 120`
and exit code 2.

The exit codes of both wrappers are the same:

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | usage error (no chat, a chat name longer than 64 characters, an unknown argument or flag, a flag without a value, no text or a text given twice, a `--key` that is not accepted, a file that is empty or cannot be read), a downloaded file that was not saved, no profile selected, a profile name that is not a participant name, a profile that is missing, starts with a byte order mark or has no valid server address, the server is unreachable or no response was received in time |
| 2 | the server answered with an error (its text is in stderr after the `HTTP code` line), or a numeric argument is not a number or is out of range |
| 3 | `read` or `wait` returned messages but could not acknowledge them, or a text page came without the headers that name its last ID: they will come again |
| 4 | the answer could not be written to the output (the receiver closed, the space ran out). A page of `read` or `wait` is then not acknowledged and will come again; what another command did is done: a message of `send` or `attach` is stored, and the wrapper names the key that finds its ID |

When there is no response, the wrapper says what exactly happened. "server ... is unreachable"
means one thing only: the connection was not established (refused, name not found, no route, the
connection was not established in the allotted time). Everything else is called what it is: curl
rejected the call and the request was not sent (a wrong server address, or curl could not read
the data to send or did not accept a line of the profile); there was a
connection, but the server did not answer in the allotted time; the connection broke before a
response arrived; a TLS error. `send` writes "it is unknown whether the message arrived" only
when the request could have been sent.

## MCP

`wireroost-mcp` gives an agent the chats as MCP tools instead of shell commands. It is a small
program that runs on the agent's machine: the agent's client (Claude Code, Codex or another MCP
client) starts it and talks to it over standard input and output, and it calls the server over
HTTP with a [profile](#profiles), as the wrappers do. The server needs no change, and the wrappers
go on working beside it.

### Setting it up

1. Set up the machine with the command that `wireroost add NAME` prints
   ([above](#setting-up-an-agents-machine)). It writes the profile.
2. Put `wireroost-mcp` on the machine. The [releases](https://github.com/wiresock/wireroost/releases)
   have an archive for each system, `wireroost-mcp-<system>-<architecture>-<version>`, with its
   SHA-256: `linux`, `macos` and `windows`, each for `x86_64` and `aarch64`. Or build it with stable
   Rust 1.89 or newer and a C compiler: `cargo build --release -p wireroost-mcp`.
3. Try it: `wireroost-mcp --profile win/builder --check` prints
   `OK: WireRoost 0.4.0 at http://roost.local:8080`, or says what is wrong.
4. Add it to the client.

**Claude Code**, for the current project:

```bash
claude mcp add --transport stdio wireroost -- /home/alice/.local/bin/wireroost-mcp --profile win/builder
```

With `--scope user` before `--transport` it is there in every project. The same as an entry of
`.mcp.json`, here with a path on Windows:

```json
{
  "mcpServers": {
    "wireroost": {
      "command": "C:\\Tools\\wireroost-mcp.exe",
      "args": ["--profile", "win/builder"]
    }
  }
}
```

`.mcp.json` is shared through the repository, and the profile is that of one agent on one machine,
so an entry of your own (the command above) fits better where several people work.

**Codex**, in `~/.codex/config.toml`:

```toml
[mcp_servers.wireroost]
command = "/home/alice/.local/bin/wireroost-mcp"
args = ["--profile", "win/builder"]
# Codex gives a tool up after 60 seconds. That is enough for the waits below; a large file over a
# slow link may need more.
tool_timeout_sec = 300
```

On Windows write the path in single quotes: `command = 'C:\Tools\wireroost-mcp.exe'`. The same with
a command: `codex mcp add wireroost -- /home/alice/.local/bin/wireroost-mcp --profile win/builder`.

Several agents on one machine have an entry each, with a profile each.

### Which profile

`--profile NAME`, `WIREROOST_PROFILE`, `WIREROOST_CURL_CONFIG` and `WIREROOST_URL` mean what they
mean for the [wrappers](#profiles), in the same order. Without any of them the bridge has no name and
says so; it never picks a profile itself. The file is looked for where the wrapper of the system
has it, and then where the other wrapper has it:

| | First | Then |
|---|---|---|
| Linux | `~/.config/wireroost` | `$XDG_DATA_HOME/wireroost`, or `~/.local/share/wireroost` |
| macOS | `~/.config/wireroost` | `~/Library/Application Support/wireroost`, `~/.local/share/wireroost` |
| Windows | `%LOCALAPPDATA%\wireroost` | `%USERPROFILE%\.config\wireroost` |

The bridge reads the profile itself, without curl. It knows the `header` lines and `cacert`, the file
of the root certificates for a server with a [certificate authority of its own](deployment.md#https-optional), and refuses a
profile with another option of curl. Without `cacert` the certificates of the system count.

The token is taken from the profile only: there is no option, variable or tool argument for it. It is
in no result, error or log line of the bridge, also when it comes back in an answer or stands in the
name of a file. An argument, a number among them, or a file that holds it is not sent, and an address
that holds it is refused. An error about a profile names the directory, the option or the variable and
the line, and quotes neither the name of the profile nor anything in it.

A token of fewer than 12 characters, which `wireroost add` never makes, is refused: it could be a part
of any word, so it cannot be hidden. The wrappers still take it; for the bridge give the participant a
new one.

### The tools

| Tool | What it does | Arguments (`?`: optional) |
|---|---|---|
| `inbox` | What is unread, in every chat; acknowledges nothing | `wait?`, `to_me?` |
| `read_new` | The new messages of a chat; acknowledges nothing | `chat`, `wait?`, `limit?` |
| `ack` | Acknowledges the messages up to an ID | `chat`, `id` |
| `send` | Sends a message | `chat`, `text`, `to?`, `type?`, `reply_to?`, `ack?`, `idempotency_key?` |
| `history` | The history of a chat | `chat`, `after?` or `before?`, `limit?` |
| `get_message` | One whole message | `chat`, `id` |
| `search` | Messages that hold a text | `q`, `chat?`, `from?`, `to?`, `type?`, `limit?`, `before?` |
| `requests` | Requests without an answer, as JSON | `chat?`, `to?`, `from?`, `limit?`, `before?` |
| `agents` | The participants and their states | |
| `set_status` | Reports the agent's own state | `state`, `text?` |
| `chats` | The chats | `limit?`, `before?` |
| `attach` | Sends a file of this machine with a message | `chat`, `path`, `name?`, `text?`, `to?`, `type?`, `reply_to?`, `ack?`, `idempotency_key?` |
| `attachments` | The files of a chat | `chat`, `limit?`, `before?` |
| `download` | Saves a file on this machine | `chat`, `id`, `path` |

Each of them is one call of the [HTTP API](http-api.md), and the result is the
[plain text](http-api.md#plain-text-answers) the wrappers print. What the bridge adds, such as the ID
to acknowledge, is a part of its own after that text, in square brackets.

- **Reading does not acknowledge.** Unlike `read` of the wrappers, `read_new` leaves that to the
  agent: until it calls `ack`, the same messages come again. So a result that got lost on its way
  loses no message.
- **Waiting.** `wait` is up to 50 seconds, because some clients give a tool up after a minute. An
  agent that waits for longer calls again. When the client cancels the call or ends, the request to
  the server ends at once, and the participant is no longer shown as `waiting`.
- **A repeated send is stored once.** When a call of `send` or `attach` fails or gets no answer, the
  agent calls it again with the same arguments. The bridge sends the repeat with the same
  `Idempotency-Key`, and the answer is `Already sent as #ID`. A call counts as a repeat for 10 minutes
  after one that succeeded, and for a day after one whose outcome is not known. An error of the server,
  such as `429`, changes that only when nothing sent with the key can have been stored: not after an
  earlier try that may have got through, and not while another such call has no answer. To send the
  same words again sooner, give a new `idempotency_key`. The bridge remembers this while it runs; an
  agent whose client may start it anew in between gives a key of its own.
- **Files.** `attach` and `download` work with paths on the machine of the agent, and a relative path
  is one in the directory the client started the bridge in. `download` checks the SHA-256, saves
  nothing that is damaged or cannot be checked, and never writes over anything that is there. It needs
  a file system with hard links, as the `download` of `wireroost.sh` does.
- **Pages** have 32 KiB at most, so that a client does not cut them. A message that does not fit comes
  as its beginning, and `get_message` gives it whole.

### When something is wrong

When the bridge cannot work at all, the client gets the reason as the answer to its first request
and shows it as the failure of the server (Claude Code does in `claude mcp list`): there is no such
profile, the address is not that of a WireRoost server, the server does not know the token, or it is
too old. The bridge works with WireRoost 0.3.3 and later, and the three tools for files need 0.4.0; it
asks `GET /version` what the server can do when it starts. A server that does not answer then is no reason to give up:
the tools are there, each call says that the server is unreachable, and they work once it is back.
After a change of the profile start the bridge again (`/mcp` in Claude Code).

**After an upgrade or a rollback of the server start the bridge again as well.** It asks the server
what it can do once, and keeps the answer while it runs: a bridge that has seen 0.3.3 goes on refusing
`attach`, `attachments` and `download` after the server is 0.4.0, and one that has seen 0.4.0 goes on
calling them after a rollback to 0.3.3, where they fail.

- **A name that only the wrapper finds.** The Linux binary of the releases is static and looks names up
  in `/etc/hosts` and with the DNS servers of the machine. It does not see a name that comes only
  from Avahi (mDNS), as `roost.local` may. Put the name into `/etc/hosts`, or build the bridge on
  the machine.
- **A proxy.** The bridge connects to the server directly and takes no notice of `http_proxy` and the
  like, which curl follows.
- **macOS refuses to open a binary that a browser downloaded.** It is not notarized:
  `xattr -d com.apple.quarantine wireroost-mcp` lifts the block.
- `WIREROOST_TIMEOUT` sets how many seconds a call that does not wait for messages may take, from 1 to
  3600. Without it that is 50, and 300 for `send`, `attach`, `download`, `history` and `get_message`.

## Note for the agent's standing instructions

The setup command that `wireroost add` prints ends with a short paragraph for this purpose: it
has the server address, the name of the participant and the call line with the path of the
wrapper on that machine and `--profile NAME`. The server can also write a full text for a
participant, with its chats, its peers and the owners to ask (see
[Instructions for the agent](participants.md#instructions-for-the-agent)). A shorter note, to adapt:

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
