# Participants

[← Back to the README](../README.md)

## Contents

- [Participants](#participants)
- [Which chats a participant may use](#which-chats-a-participant-may-use)
- [Participants managed on the web page](#participants-managed-on-the-web-page)
- [Removing a participant from its machine](#removing-a-participant-from-its-machine)
- [Instructions for the agent](#instructions-for-the-agent)
- [Changes without a restart](#changes-without-a-restart)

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
agent's machine up (see ["Setting up an agent's machine"](clients.md#setting-up-an-agents-machine)). `--url URL`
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

## Which chats a participant may use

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

## Participants managed on the web page

An owner adds participants, changes their chats, gives them new tokens and removes them on the
web page ("Manage" next to "Participants", see [The web page](web-ui.md#the-web-page)) or with these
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
- **is not part of a [backup](backup-and-restore.md#backup)**, which is the database only. Save it together with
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

## Removing a participant from its machine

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

## Instructions for the agent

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

## Changes without a restart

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
  namesake added later starts without one (see [Statuses](http-api.md#statuses));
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
[The help text](http-api.md#the-help-text)).
