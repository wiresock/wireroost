# Testing

[← Back to the README](../README.md)

## Contents

- [Testing](#testing)
- [The MCP bridge](#the-mcp-bridge)
- [The container smoke test](#the-container-smoke-test)

## Testing

```bash
cargo test                                             # unit tests
python3 tests/acceptance.py target/release/wireroost   # acceptance scenarios, only Python 3 is needed
python3 tests/acceptance.py target/release/wireroost --no-skip   # the same; a skipped scenario fails the run
```

`tests/acceptance.py` starts the server on a free port with a temporary configuration and goes
through the 11 scenarios of section 7 of the original design (adjusted for the simplifications) and 95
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
read position moved), the two scripts of [Restore](backup-and-restore.md#restore), taken from that guide and run with
stand-ins for `systemctl` and `sudo` (over a running server and over a crashed one with a `-wal`,
each step failing, and the script killed after each of its commands: the old database or the
backup is there afterwards, or the server refuses to start, and it never makes a new database), the files of messages (sent with and
without a text and shown where the message is; the same bytes in a download, always as an attachment
of a neutral type whatever name and content were sent; a repeat with the same key; no way to a file
of a chat the participant may not use; a file of exactly the largest size and one byte more, with and
without a declared length; the total limit and that of one participant; uploads that hang and that are
broken off; downloads that nobody reads; a chat deleted with its files, also during a download of one; a backup that has them; a
database of schema version 1 upgraded and taken back with the statements of
[Deployment](deployment.md#going-back-to-033); files removed for their age), the inbox (`GET /inbox`: what counts as unread, the order, `to_me`,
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
the background that outlives its terminal, a server under `nohup`, a server whose log is piped to `tee`, the wrappers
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
a byte order mark at the start of the profile or of a later line, a zero byte in it (refused before any request), a relative path and a path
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
`SIGTERM`, `SIGINT`, `SIGHUP` and `SIGQUIT` during the wait, and `wireroost.ps1` by `SIGINT`,
which must end its curl, exit with 128 plus the number of the signal, leave no temporary file and
not lose the message that comes later; `wireroost.ps1` stopped by a program that runs it inside
itself, which must go on. Two scenarios are about files: `attach`, `attachments` and
`download` (the first of them also with `--json`), and what
`download` does with an answer whose SHA-256 does not fit or is not there, on a machine that
cannot compute one, when another program puts a file there while it is saved, when there are no
hard links or no program that makes them, when it is killed in the middle of the file, and with
names that would lead out of the directory.
The eleventh is about a participant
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
it, the next start with space creates the table), a file that has no room (refused, nothing left, texts
still taken) and a database of schema version 1 (it starts without files and is upgraded once there is
room), the participants managed on the page (a change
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
another owner), "Copy link", the feed, folded logs, sending, files (chosen, taken back, refused by their size, sent with
and without a text and once also after a lost answer, shown as text only and saved by a click, one that is
gone), per-chat drafts, chats deleted or created again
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

## The MCP bridge

```bash
cargo test -p wireroost-mcp
```

Besides its unit tests (the profile, the arguments, the keys of repeated messages, the files) the
bridge has two sets of tests that start it as an MCP client does and drive it over standard input
and output:

- `wireroost-mcp/tests/server.rs` with a real server, which the test builds and starts on a free
  port: a conversation of two agents with a wait that a message ends, `ack`, requests, search and a
  message too long for a page; a repeated `send`; a cancelled wait and a client that goes away, after
  which the server no longer shows the participant as waiting; a file sent and saved with its
  SHA-256, and a name that is taken; signals. `WIREROOST_BIN` names another server to test with.
- `wireroost-mcp/tests/stub.rs` with a stand-in for the server: clients of the protocol before and
  since July 2026, the request each tool makes, arguments that are refused before any request, a
  broken connection and the key of the repeat, also when a try after it, a repeat or a call beside it
  is refused, servers that are too old, something else, or come
  later, a damaged, a cut and a nameless file, HTTPS with `cacert`, and the
  token: in an answer, in an argument, as a number too, in the address, and in everything the bridge
  says before it serves a client, also with tokens made by hand that look like a part of a profile.

CI runs them on Linux and macOS. The server does not run on Windows, so there CI runs all but
`server.rs`. It also makes the release builds for the six systems and starts the ones it can. Not
covered: a Windows client with a server on another machine, and the clients themselves.

## The container smoke test

```bash
bash tests/container-smoke.sh --build   # builds the image with Docker Compose first
```

`tests/container-smoke.sh` needs Docker with Docker Compose and a free port 8080. It creates an
owner and a participant in a fresh volume with `deploy/docker-compose.yml`, starts the server,
sends a message as the owner and reads it as the participant, restarts the container and checks
that the message is still there. It removes its Compose project and volume when it ends. Without
`--build` it uses the image that is already built.
