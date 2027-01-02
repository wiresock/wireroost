# HTTP API

[← Back to the README](../README.md)

## Contents

- [HTTP API](#http-api)
- [Plain-text answers](#plain-text-answers)
- [Statuses](#statuses)
- [The inbox](#the-inbox)
- [Who read a chat](#who-read-a-chat)
- [Unanswered requests](#unanswered-requests)
- [Search](#search)
- [Attachments](#attachments)
- [Version](#version)
- [Health](#health)
- [Metrics](#metrics)
- [Chat export](#chat-export)
- [Differences from the original design](#differences-from-the-original-design)
- [The help text](#the-help-text)

## HTTP API

All calls except the page itself, `GET /`, `GET /health` and the two client wrappers under `/client/` require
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
| `POST /c/{chat}/attachments?name=log.zip&text_bytes=0` | Send a message with a small file. The body is the file, or the text of the message and the file after it. The other parameters are those of `POST /c/{chat}`. See [Attachments](#attachments). `T` |
| `GET /c/{chat}/attachments?limit=50&before=7` | The files of a chat, newest first: name, size, SHA-256 and the message of each. Reads only. `T` |
| `GET /c/{chat}/attachments/{id}` | Download a file, always as an attachment |
| `POST /status?state=working` | State (`working`, `waiting`, `idle`, `blocked`) and a short description in the body. Stored: it survives a restart; on a full disk it is answered as usual and written later. See [Statuses](#statuses). `T` |
| `GET /agents` | Participants, their latest request, their state: `waiting` while a `/new` or `/inbox` wait of theirs is open, otherwise the reported one. Reads only. See [Statuses](#statuses). `T` |
| `DELETE /c/{chat}` | Delete the history, the files and the cursors of a chat, also of a name that has cursors and no message. Owner only |
| `GET /c/{chat}/export?format=markdown` | Every message of a chat with its whole text, as Markdown (the default) or JSON Lines (`format=jsonl`), to keep. Reads only. See [Chat export](#chat-export) |
| `POST /session` | Sign in to the web page: the owner token in `Authorization` gives a session cookie and `{"you","owner"}`; another participant gets `403`. For browsers only. See [The web page](web-ui.md#the-web-page) |
| `DELETE /session` | Sign out of the web page: ends the session of the cookie and takes the cookie away. `204`, also when there is none |
| `GET /version` | Version, schema version, installation ID and capabilities of the server. Reads only. See [Version](#version) |
| `GET /health` | Whether the server works: `200`, or `503` when its database does not answer. No token needed. Reads only. See [Health](#health) |
| `GET /metrics` | Counters and gauges for Prometheus. Only with `metrics = true` in the configuration. Owner only. Reads only. See [Metrics](#metrics) |
| `GET /participants`, `POST`, `PATCH`, `DELETE`, `POST /participants/rotate` | The participants and changes to the ones the server manages. Owner only. See [Participants managed on the web page](participants.md#participants-managed-on-the-web-page) |
| `GET /backup` | A consistent copy of the database as one SQLite file. Owner only. See [Backup](backup-and-restore.md#backup) |

Limits: `wait` up to 120 seconds, at most 16 waits of one participant open at a time, `limit`
from 1 to 50 (from 1 to 1000 for `/chats` and `/inbox`), a message body up to 1 MiB, a file up to
4 MiB by default (`attachment_max_mb`), a page up to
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

A participant that may use only [some chats](participants.md#which-chats-a-participant-may-use) gets `403` with
`{"error":"participant 'NAME' does not have access to chat 'CHAT'"}` for any other chat, and the
calls over all chats leave those out.

A client that has not sent the request headers within `read_timeout_secs` (10 seconds by
default) is disconnected; an idle keep-alive connection is closed the same way. The request body
must arrive within three times that period, otherwise the response is `408`; a message with a
file has a second more for every 128 KiB it may have. The timer does not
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
that write: `POST /c/{chat}`, `POST /c/{chat}/ack` and `POST /status`, and by
`/c/{chat}/attachments`, both to send a file and to list them. `/help` is text already
and does not take it. `/c/{chat}/messages/{id}` takes it with one difference: without `format`
it answers with the text of the message alone, byte for byte, which is what the web page and
earlier clients ask for; `format=text` gives the message the way a page shows it, and
`format=json` the object a JSON page has for it, both with the whole text. The status codes are the same
in both forms, and an error is JSON whatever was asked for. A `format` that is not accepted is
refused before the call does anything: nothing is sent, acknowledged or set.

| Call | Text |
|---|---|
| `/c/{chat}/new`, `GET /c/{chat}` | For each message: `#ID from=NAME [to=NAME] type=TYPE [reply_to=#ID] ts=TIME [truncated=true]`, then the lines of its text, each indented by two spaces (an empty line stays empty). After a message that came as its beginning: `[#ID is cut: SHOWN of SIZE bytes shown. Full text: get CHAT ID]`. For a file of the message: `[attachment ID: SIZE bytes, sha256=HEX, name="NAME". To save it: download CHAT ID]`, or, when the file was removed for its age, `... It is no longer on the server]`. Without messages: `No new messages.` or `No messages.` A page of the history that is not all there is ends with `[There are older messages: history CHAT --before ID]` or `[There are newer messages: history CHAT --after ID]` |
| `/c/{chat}/messages/{id}` with `format=text` | The message as a page has it: the line `#ID ...` and the text, indented. It is never cut, so there is no `truncated=true` and no last line about a cut |
| `/inbox` | Two lines a chat: `CHAT unread=N to_you=N latest=#ID from=NAME type=TYPE ts=TIME`, then the start of that message on one line, indented, with ` [...]` when the message is longer. Nothing unread: `No unread messages.`, with `to_me=true`: `No unread messages addressed to you.` |
| `/chats` | A line a chat: `CHAT messages=N last=#ID ts=TIME`, or `No chats.` When the disk is short of space, a last line in square brackets says so |
| `/agents` | A line a participant: `NAME [owner] state=STATE since=TIME seen=TIME: DESCRIPTION`; the caller is marked `[you]` (`[owner, you]`), the state and the description are there when they were reported, `state=waiting` while the participant has a wait open (with the time and the description of the reported status, or without `since` when none was reported), `seen=never` stands for no request yet, also after a restart. The last line is `now=TIME`, the clock of the server |
| `POST /c/{chat}` | `Sent #ID in CHAT.` with `201`; `Already sent as #ID in CHAT: the same Idempotency-Key, no new message.` with `200` |
| `POST /c/{chat}/attachments` | The line of `POST /c/{chat}`, then `[attachment ID: SIZE bytes, sha256=HEX, name="NAME"]` |
| `GET /c/{chat}/attachments` | A line a file: `attachment=ID message=#ID from=NAME ts=TIME size=SIZE sha256=HEX [expired=true] name="NAME"`, or `No attachments.` When there are more: `[There are older attachments: attachments CHAT --before ID]` |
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
[Backup](backup-and-restore.md#backup)). The maintenance postponed by such a start (recalculating the chat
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
about any chat it [may use](participants.md#which-chats-a-participant-may-use):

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
  use only [some chats](participants.md#which-chats-a-participant-may-use) the messages of all other chats count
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

### Attachments

A message can carry one small file of any type: a log, a patch, a screenshot, a small archive.
Whoever may use the chat may send, list and download its files, and nobody else
(`403`, as for every other call on that chat). Large artifacts do not belong here: put them on a
file share or in the CI and send a link.

**Sending.** `POST /c/{chat}/attachments?name=NAME` sends a message and its file in one call. The
body is the file as it is; its `Content-Type` is not looked at. The message then says
`Attached: NAME`. For a text of its own, put the text (UTF-8) at the start of the body and its
length in bytes into `text_bytes`; the rest of the body is the file. The text is not a parameter
because the address of a request ends up in the logs of proxies and has a limited length.
`to`, `type`, `reply_to`, `ack`, `format`, the header `Idempotency-Key` and the codes are those of
`POST /c/{chat}`.

```bash
# The file alone
curl -fsS --config "$cfg" -H 'Content-Type: application/octet-stream' --data-binary @build.log \
  'http://roost.local:8080/c/lab/attachments?name=build.log&to=lab/tester&type=result'
# {"attachment":{"id":7,"name":"build.log","sha256":"9f86d081...","size":48213,"url":"/c/lab/attachments/7"},"id":131}

# A text and the file
text='The log of the build that failed.'
{ printf %s "$text"; cat build.log; } | curl -fsS --config "$cfg" -H 'Content-Type: application/octet-stream' \
  --data-binary @- "http://roost.local:8080/c/lab/attachments?name=build.log&text_bytes=$(printf %s "$text" | wc -c)"
```

The message and the file are stored in one transaction: both or neither. A repeat with the same
`Idempotency-Key` stores nothing and answers `200` with the saved message; the key covers the
name and the content of the file too, so another file under it is `409`. An empty file is `400`.

| Refused | When |
|---|---|
| `413` | The file is larger than `attachment_max_mb` |
| `507` | The files of the server would take more than `attachment_total_mb` together, those of the sender more than half of it, or the disk is short of space. A file has to fit twice above `min_free_mb`: once in the write-ahead log and once in the database |
| `403` | The participant may not use the chat, or the server takes no files (`attachment_max_mb = 0`) |
| `503` | Other files are being taken: the server takes four at a time, two of them from one participant, and one more waits for its turn first |

Nothing of a refused message is stored, neither the text nor the file.

**Names.** The server keeps a name that is safe in a header, on the page and on the disk of
whoever saves the file: the last part of a path only, with `_` in place of control and invisible
characters, of double quotes and backticks, and of `<`, `>`, `:`, `|`, `?` and `*`, without a `.`
or a `-` at its start, no device name of Windows, 160 bytes at most with the extension kept. The
answer has the name that was kept.

**Where files show up.** A message with a file has the field `attachments` in every JSON answer
that has the message (`/new`, the history, one message); a message without one does not have the
field. The text form has a line at the left edge after the text of the message (see
[Plain-text answers](#plain-text-answers)). `GET /c/{chat}/attachments` lists the files of the
chat, newest first, `limit` of them (1 to 50, 50 by default); `before` with the ID of the last file
of a page gives the next one:

```json
{"attachments":[{"id":7,"name":"build.log","size":48213,"sha256":"9f86d081...","url":"/c/lab/attachments/7","message":131,"from":"win/builder","ts":"2026-12-29T14:27:14Z"}],"has_more":false}
```

**Downloading.** `GET /c/{chat}/attachments/{id}` gives the bytes as they were sent. The ID is
that of the file, not of the message, and counts only together with its chat. Whatever the file is,
the answer is a download: `Content-Disposition: attachment` with the name, `Content-Type:
application/octet-stream`, `X-Content-Type-Options: nosniff`, `Content-Security-Policy:
default-src 'none'; sandbox` and `Cache-Control: no-store`. `X-WireRoost-Sha256` is the SHA-256
that the server computed when the file came; the wrappers and the web page compare it with what they
got. A participant can have eight downloads under way at a time, and the server 32: one more waits
for its turn first, three times `read_timeout_secs` at most, and is `503` then. A download is under
way until the client has taken its last bytes. The server does not look into files: it neither
scans them nor shows a preview. A file from a chat is input data like its text, so treat one you did
not expect with care.

**How long files stay.** A file goes with its message, when the owner deletes the chat. With
`attachment_max_age_days` the server also removes the bytes of files older than that, at its start
and then every hour, by its own clock. The message stays, and so do the name, the size and the
SHA-256 of the file, with `"expired": true`; its download is `410`.

The files are in the database, so a [backup](backup-and-restore.md#backup) has them and a restore
brings them back with their messages. The [chat export](#chat-export) names them without the
bytes. The settings are in `wireroost.toml` and are read at the start of the server:

| Setting | Default | |
|---|---|---|
| `attachment_max_mb` | 4 | The largest file, in MiB, up to 32. `0` takes no files; those that are there can still be downloaded |
| `attachment_total_mb` | 256 | All files together, in MiB, at least `attachment_max_mb`. The files that one participant sent, in all chats, may take half of it (but always one file of the largest size), so an agent in a loop does not take the room of the others |
| `attachment_max_age_days` | 0 | How many days a file is kept. `0`: as long as its message |

`GET /chats` has `attachment_max_mb` in its `storage` block: a client learns there how large a file
may be, and that the server takes none when it is `0`. The [capability](#version) `attachments`
says that the server has these three calls.

### Version

`GET /version` tells a client which server it talks to and what that server can do. It takes no
parameters and answers JSON only:

```json
{
  "product": "WireRoost",
  "version": "0.3.0",
  "schema_version": 2,
  "installation_id": "3f9a1c0e7b2d4e6f8a0b1c2d3e4f5a6b",
  "capabilities": ["agents", "attachments", "backup", "chat-isolation", "chats", "delete-chat", "export", "health", "help", "history", "idempotency", "inbox", "metrics", "participants", "read-new", "readers", "requests", "search", "send", "session", "status", "text-format", "waiting-status", "web-ui", "wrappers"]
}
```

- `product`: the name of the product.
- `version`: the version of the server, the one `wireroost version` prints.
- `schema_version`: the version of the database schema, `2` in this version. It is lower (`1`, or
  `0` for a database from before schema versions) only while a database from an earlier version
  waits for disk space to be upgraded (see below); such a server takes messages but no files.
- `installation_id`: 32 lowercase hexadecimal characters that name this installation. It is
  made once, on the first start with a database, and kept in the database: it stays the same
  across restarts, and a copy of the database file (a backup, a move to another machine) carries
  it along. It is an identifier, not a secret. It is `null` only while it waits for disk space.
- `capabilities`: the features of this server, sorted. A client checks for a name in the list
  instead of comparing version numbers. `metrics` is there whether the configuration switches them on
  or not.

The database records its schema version in `PRAGMA user_version` and is marked with
`PRAGMA application_id` `0x57525354` ("WRST"); the installation ID is in the table `meta`. A
database from before this change (an earlier build of WireRoost, or of the prototype before the
rename) is upgraded and stamped with the current schema version on the first start, in one
transaction and without changing any existing row; the server logs it. Schema version 2 adds one
table, `attachments`, and a database of version 1 is upgraded the same way. An older server
refuses a database of version 2: how to go back is in
[Deployment](deployment.md#going-back-to-033). On a full disk, a database of
version 1, or one from before
schema versions that already has the tables of 0.2.0, starts all the same, and the server
upgrades it once there is room. A database of the
0.1.0 prototype still needs free space for its schema upgrade first (see "Starting on a full
disk" in [HTTP API](#http-api)). A database with a newer schema version, or an SQLite database
of another program (a different `application_id`, objects WireRoost does not use, or a table of
WireRoost's name without the columns, keys or indexes its statements need), makes
`wireroost serve` refuse to start with exit code 1 and a message that names the file and says
what is wrong. Nothing is written to such a database: the database file stays as it was, and
so does a write-ahead log (`-wal`) or a rollback journal (`-journal`) next to it, the files that
hold data. Only when a `-wal` with content has to be read may SQLite make or update its
shared-memory index (`-shm`), which holds no data; a database without a `-wal` with content gets
no side file at all. `wireroost check` says so beforehand when the first start would upgrade the
database or refuse it.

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

### Health

`GET /health` tells a monitor whether the server works. It needs no token, takes no parameters and
answers JSON:

```json
{"disk":"ok","schema":2,"status":"ok","version":"0.4.0"}
```

- The status code is the answer: `200` when the database answers, `503` with `"status":"unavailable"`
  when it fails or does not answer within 3 seconds. The log of the server says why.
- `version` and `schema` are `version` and `schema_version` of [`GET /version`](#version).
- `disk` is `ok`; `low` when the free space is below `min_free_mb`, so that new messages are refused
  with `507`; or `full` when less than 1 MiB is left on the disk, where an acknowledgement may not be
  recorded either. Both are still `200`: the server works, reading goes on, and starting it again,
  which is what a monitor may do about a failure, frees no space.

It says nothing else, no name, no path and no number of anything, because anyone who reaches the
server may ask. It only reads, so it works on a full disk, and it does not count as a request of a
participant in `GET /agents`. The database is asked once a second at most, however many ask: an answer
can be a second old. `wireroost health` makes this call and turns the answer into an exit code; see
[Monitoring](deployment.md#monitoring).

### Metrics

With `metrics = true` in `wireroost.toml` (off by default, read at startup) `GET /metrics` answers an
owner with counters and gauges in the text format of Prometheus,
`text/plain; version=0.0.4; charset=utf-8`. Without the setting the call does not exist: `404` for
everyone. With it, a call without a token gets `401` and a participant who is not an owner `403`.

| Metric | Type | |
|---|---|---|
| `wireroost_messages_sent_total` | counter | Messages stored. A repeat with the same `Idempotency-Key` is not one |
| `wireroost_acks_total` | counter | Acknowledgements recorded, also those that came with a message (`ack=`) |
| `wireroost_open_waits` | gauge | `/new` and `/inbox` requests that are waiting for a message right now |
| `wireroost_unanswered_requests` | gauge | Requests without an answer, as [`GET /requests`](#unanswered-requests) counts them, among the newest 10000 requests |
| `wireroost_database_size_bytes` | gauge | The database file, with the space in it that is free for reuse and without the write-ahead log |
| `wireroost_attachments_size_bytes` | gauge | All files of messages together |
| `wireroost_attachments_limit_bytes` | gauge | What they may take: `attachment_total_mb` |
| `wireroost_disk_free_bytes` | gauge | Free space on the disk that holds the database. Absent when the system does not tell |
| `wireroost_http_responses_total{class="2xx"}` | counter | HTTP responses by the class of the status code: `2xx`, `3xx`, `4xx`, `5xx` |
| `wireroost_uptime_seconds` | gauge | Since the server started |

The counters begin at 0 when the server starts. No label holds the name of a chat or of a
participant. The call only reads and works on a full disk; when the database does not answer it is
`503`. How to set Prometheus up is in [Monitoring](deployment.md#monitoring).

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
as the other answers, with `truncated` always `false`. A [file of a message](#attachments) is
listed in both formats with its name, its size and its SHA-256, not with its bytes: in Markdown
under `Attachments:` after the text, in JSON Lines as `attachments` with the `url` of the download:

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
- Messages can carry a small file (see [Attachments](#attachments)); the original design has text
  only.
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
  ["Participants"](participants.md#participants)). `SIGHUP` reloads the participants; it stops the server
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
  `wait`, `inbox`, `send`, `attach`, `attachments`, `download`, `ack`, `history`, `get`, `status`,
  `chats` and `agents`, with the way to write them
  for `wireroost.ps1` in PowerShell. The paths are the ones the setup commands of `wireroost add`
  install the wrappers to. Only `CHAT`, `PARTICIPANT`, `FILE`, `ID` and `TEXT` are left to fill in.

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
address (see [Setting up an agent's machine](clients.md#setting-up-an-agents-machine) for what is accepted) counts as not
set: the server says so in its log and goes on to the `Host` header.

`GET /help` needs a token like every other call; the answer is `text/plain; charset=utf-8`.
