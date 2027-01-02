# Deployment: building, running, HTTPS and upgrades

[← Back to the README](../README.md)

## Contents

- [Building and starting the server](#building-and-starting-the-server)
- [Running on a Raspberry Pi](#running-on-a-raspberry-pi)
- [Upgrading from 0.3.3: attachments and schema version 2](#upgrading-from-033-attachments-and-schema-version-2)
- [Going back to 0.3.3](#going-back-to-033)
- [Upgrading from 0.3.0, 0.3.1 or 0.3.2 to 0.3.3](#upgrading-from-030-031-or-032-to-033)
- [Going back to 0.3.2](#going-back-to-032)
- [A `db_path` that begins with `file:` or is `:memory:`](#a-db_path-that-begins-with-file-or-is-memory)
- [Upgrading from 0.2.0 to 0.3.0](#upgrading-from-020-to-030)
- [Docker and Docker Compose](#docker-and-docker-compose)
- [Monitoring](#monitoring)
- [HTTPS (optional)](#https-optional)

## Building and starting the server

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
`wireroost add --owner` prints that address next to the token. See ["The web page"](web-ui.md#the-web-page).

The commands read `./wireroost.toml` unless `--config PATH` (or `-c PATH`) names another file.
`wireroost check` reads the configuration the way `serve` does and says what is wrong with it.
Both refuse a `listen` that is not an address with a port (`listen = "8080"`), an empty
`db_path`, and a `db_path` that SQLite would not take for a file: `:memory:` is a database in
memory to it, gone with every restart, and a name that begins with `file:` is a URI with
options of its own, which can ask for one in memory too. A file that really has such a name is
written with a directory: `./:memory:`. Versions before 0.3.3 took these values; for a server
that ran with one, see [A `db_path` that begins with `file:` or is
`:memory:`](#a-db_path-that-begins-with-file-or-is-memory) before changing it.
`check` does not open the database. It reads the schema version in the header of the file and warns
when the first start of this version would upgrade the database (make a backup first) or refuse it.
It also says what the limits for [files](http-api.md#attachments) are. `wireroost serve` checks the
database when it starts (see [Version](http-api.md#version)).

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
back, see [Participants](participants.md#participants).

The minimum Rust version is 1.89. It is recorded in `Cargo.toml` (`rust-version`), and an older
`cargo` refuses to build with a clear message. The bound is set by the dependencies: rusqlite 0.44
requires 1.89, sha2 and libsqlite3-sys require 1.88.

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
[`deploy/wireroost.service`](../deploy/wireroost.service): the user `wireroost`, the binary in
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
root can list the directory after the first `chmod`.) A later [restore](backup-and-restore.md#restore) keeps the modes:
the script gives the new database file the mode of the old one.

## Upgrading from 0.3.3: attachments and schema version 2

Messages can carry [small files](http-api.md#attachments). They are kept in the database, in a
table of their own, so **the schema version becomes 2 on the first start, and 0.3.3 does not open
the database after that**. The upgrade is one transaction that adds an empty table; no message,
position or status changes, and it takes a moment whatever the size of the database. For the
service of [`deploy/wireroost.service`](../deploy/wireroost.service), with the backup made after
the stop, so that it has every message the old version took:

```bash
# 1. Stop the server. Then save the database, configuration and old binary, for a way back
sudo systemctl stop wireroost
sudo install -d -m 700 -o wireroost -g wireroost /var/backups/wireroost
sudo -u wireroost wireroost backup --config /etc/wireroost/wireroost.toml /var/backups/wireroost/before-schema-2.db
sudo -u wireroost wireroost check-db --standalone /var/backups/wireroost/before-schema-2.db   # must print OK
sudo cp -p /etc/wireroost/wireroost.toml /var/backups/wireroost/
sudo sh -c '! [ -e /var/lib/wireroost/participants.toml ] || cp -p /var/lib/wireroost/participants.toml /var/backups/wireroost/'
sudo cp -p /usr/local/bin/wireroost /usr/local/bin/wireroost-0.3.3

# 2. The new binary. check warns that the first start upgrades the database
sudo install -m 755 target/release/wireroost /usr/local/bin/wireroost
sudo -u wireroost wireroost check --config /etc/wireroost/wireroost.toml
sudo systemctl start wireroost
curl -fsS -H "Authorization: Bearer $OWNER_TOKEN" http://<server>:8080/version   # "schema_version": 2
```

The database backup does not include the web-managed participants. The command above saves
that file for the default database path; for another name or a symlink, see
[Participants managed on the web page](participants.md#participants-managed-on-the-web-page).
Keep both configuration files private, and omit the empty lock file.

Do not install 0.4.0 unless the backup and the configuration and binary copies all succeeded
and `check-db` printed OK. If a step fails before installing 0.4.0,
`sudo systemctl start wireroost` goes on with the old version and nothing has changed. `check` of the new version can be run before all this too,
from any path and next to the running 0.3.3: it says the same about the upgrade and touches nothing.

On a disk that is short of space the server starts without the upgrade, takes no files meanwhile
and does it by itself once there is room.

The configuration needs no change: without the three `attachment_` settings the server takes files
up to 4 MiB each and 256 MiB together. The database, and with it every backup, can grow by that
much; the files of one participant take half of that at most. Set `attachment_total_mb` to what the
disk can hold, or `attachment_max_mb = 0` to take no files at all. A reverse proxy with a limit of
its own for the size of a request has to allow the largest file and 1 MiB of text; the Caddy
template has no such limit, nginx allows 1 MiB unless `client_max_body_size` says otherwise.

Run the setup command again on the machines of the agents, or fetch the wrapper there, to get
`attach`, `attachments` and `download`. The older wrappers work as before: `read` and `history`
show a line for each file, and with `--json` a message with a file has the field `attachments`.

### Going back to 0.3.3

0.3.3 says that the database has schema version 2 and does not start. It also refuses a
configuration with the `attachment_` settings, so take those lines out of `wireroost.toml` first.
Then there are two ways, both with the server stopped:

- **Keep the messages, lose the files.** Take the table out and set the version back. The messages
  stay, also those that came with a file, without it. Make a backup of the database with the new
  binary before, if the files may be needed again.

  ```bash
  sudo systemctl stop wireroost
  sudo -u wireroost sqlite3 /var/lib/wireroost/wireroost.db "DROP TABLE attachments; PRAGMA user_version = 1;"
  sudo install -m 755 /usr/local/bin/wireroost-0.3.3 /usr/local/bin/wireroost
  sudo systemctl start wireroost
  ```

  The file of the database keeps its size: the room of the files goes to new messages. `VACUUM;` in
  `sqlite3` makes it smaller, and needs as much free disk space as the database takes.
- **Restore the backup** from before the upgrade ([Restore](backup-and-restore.md#restore)).
  The messages and files written since that backup are lost. Stop every writer and keep the
  service stopped while installing the saved 0.3.3 binary. Remove the `attachment_` settings
  from the configuration before running the restore script:

  ```bash
  sudo systemctl stop wireroost
  sudo install -m 755 /usr/local/bin/wireroost-0.3.3 /usr/local/bin/wireroost
  /usr/local/bin/wireroost version   # wireroost 0.3.3
  # Set BACKUP in restore.sh to /var/backups/wireroost/before-schema-2.db, then:
  sudo bash restore.sh
  ```

  The script starts the installed binary at the end. **Do not start 0.4.0 on the restored
  database**: it would upgrade the schema again. If the restore fails before replacing the
  database, the old schema-2 database is still in place; do not try to start 0.3.3 on it.
  Resolve the failure and retry, or deliberately return to 0.4.0 with compatible configuration.
  After a successful restore, `GET /version` must show version 0.3.3 and schema version 1.
  On the same host the participant files can stay as they are. On a replacement host, restore
  the separately saved configuration and managed participants before starting the restored
  service, keeping their ownership and private modes. Do not inadvertently restore revoked
  tokens. Check that an agent can read and send with its expected token.

The database can be upgraded again later. The `attach`, `attachments` and `download` commands of
the newer wrappers are answered `HTTP 404` by 0.3.3; their other commands work with it.

## Upgrading from 0.3.0, 0.3.1 or 0.3.2 to 0.3.3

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

### Going back to 0.3.2

The older binary opens the database, and the commands of the 0.3.3 wrappers work with it, with
one exception: `get CHAT ID` and `get CHAT ID --json` are answered `HTTP 400` (`unknown field
format`), because a server before 0.3.3 gives a single message only as its text. `get CHAT ID
--raw` asks for that and works. To have `get` as it was, run the setup command again on the
machines of the agents once the older server runs: a server hands out the wrapper of its own
version.

### A `db_path` that begins with `file:` or is `:memory:`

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
    [Participants managed on the web page](participants.md#participants-managed-on-the-web-page) for the name
    of that file).
  - `:memory:`, `file::memory:` and a URI with `mode=memory` were databases in memory: nothing
    of them is left, and any file name will do.
  - A URI with other options after a `?` (`file:data.db?mode=rwc`) was the file before the `?`,
    with the participants file named after the whole value in the same way. One with a
    directory in it (`file:data/chat.db`, `file:/var/lib/wireroost/data.db`) did not start the
    older server, which first made a file under the value as it was written.

The message of `wireroost check` says the same in short for the value it refuses.

## Upgrading from 0.2.0 to 0.3.0

For the service of [`deploy/wireroost.service`](../deploy/wireroost.service), with the configuration
in `/etc/wireroost` and the database in `/var/lib/wireroost/wireroost.db`. The database schema
does not change, the configuration, the tokens and the wrappers of 0.2.0 work as they are, and the
service is down only between steps 3 and 5. `<server>` is the address of the server and
`$OWNER_TOKEN` the owner token.

**1. Back up, before anything else.** Make a [backup](backup-and-restore.md#backup) and check it:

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
database is [new and stays](participants.md#participants-managed-on-the-web-page).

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

## Docker and Docker Compose

The `Dockerfile` builds the server as a static musl binary on a minimal Alpine base. The image
runs as the non-root user `wireroost`, keeps its data in the volume `/var/lib/wireroost` and
listens on port 8080. Its default configuration is `listen = "0.0.0.0:8080"` and
`db_path = "/var/lib/wireroost/wireroost.db"`.

With `docker run`, create the owner in the volume before the server starts:

```bash
docker build -t wireroost .
docker run --rm -v wireroost-data:/var/lib/wireroost wireroost add alice --owner --url http://roost.local:8080
docker run -d --name wireroost -p 8080:8080 -v wireroost-data:/var/lib/wireroost wireroost
```

With Docker Compose, [`deploy/docker-compose.yml`](../deploy/docker-compose.yml) builds the same
image, restarts the container unless it is stopped, mounts the volume `wireroost-data` and runs
the container with a read-only root file system and `no-new-privileges`:

```bash
docker compose -f deploy/docker-compose.yml build
docker compose -f deploy/docker-compose.yml run --rm wireroost add alice --owner --url http://roost.local:8080
docker compose -f deploy/docker-compose.yml up -d
```

Use the same Compose project for the bootstrap and for `serve`, so that both use the same
volume. Replace `roost.local` with the address the agents reach the server by; pass `--url` when
adding participants, or set `public_url` in the writable configuration in the volume. Start the
server only after the owner exists in that volume, and never publish plain HTTP to an untrusted
network (see [HTTPS](#https-optional)).

[`tests/container-smoke.sh`](../tests/container-smoke.sh) checks this bootstrap: it creates an
owner and a participant in a fresh volume, starts the server, exchanges a message and checks
that the message is still there after a restart (see [Testing](testing.md)).

## Monitoring

`wireroost health` asks the running server whether it works ([`GET /health`](http-api.md#health),
no token needed) and answers with the exit code: 0 when its database answers, 1 when it does not, or
when there is no answer within 4 seconds.

```text
$ wireroost health --config /etc/wireroost/wireroost.toml
WireRoost 0.4.0 at 127.0.0.1:8080 works, disk ok
```

It asks at the address that `listen` in the configuration names, on this machine when that is
`0.0.0.0`; without `--config` in `./wireroost.toml`, and without such a file at port 8080 of this
machine. `--url http://roost.local:8080` asks another server. The command speaks plain HTTP only: to
ask through a proxy with HTTPS, use `curl -fsS https://roost.local/health`. A disk that is `low` or
`full` is in the line and does not change the exit code.

**systemd.** `Restart=on-failure` in the unit already starts a server again that has ended. To hear
of one that runs and does not work, let a timer ask:

```ini
# /etc/systemd/system/wireroost-health.service
[Unit]
Description=Ask WireRoost whether it works
# What to do about a failure, for example a unit of yours that sends a mail:
# OnFailure=notify-admin@%n.service

[Service]
Type=oneshot
User=wireroost
ExecStart=/usr/local/bin/wireroost health --config /etc/wireroost/wireroost.toml
```

```ini
# /etc/systemd/system/wireroost-health.timer
[Unit]
Description=Ask WireRoost every minute whether it works

[Timer]
OnCalendar=minutely

[Install]
WantedBy=timers.target
```

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now wireroost-health.timer
systemctl list-units --failed                # wireroost-health.service is there while the check fails
journalctl -u wireroost-health -n 20
```

**Docker.** The image has this check as its `HEALTHCHECK`, every 30 seconds, and reads the address from
the configuration in the volume, so it follows a changed `listen`:

```bash
docker inspect --format '{{.State.Health.Status}}' wireroost     # starting, healthy or unhealthy
docker exec wireroost wireroost health                           # the same check by hand
```

Docker only shows the state; it does not restart an unhealthy container. In Docker Compose another
service can wait for it with `depends_on: {wireroost: {condition: service_healthy}}`.

**Prometheus.** Put `metrics = true` into `wireroost.toml` and restart the server. `GET /metrics` takes
an owner token, which opens everything else too, so give the monitor an owner of its own, whose token
can be changed without touching yours, and keep it in a file that only Prometheus can read:

```bash
sudo wireroost add monitor --owner --config /etc/wireroost/wireroost.toml     # prints the token once
```

```yaml
scrape_configs:
  - job_name: wireroost
    authorization:
      credentials_file: /etc/prometheus/wireroost.token
    static_configs:
      - targets: ["roost.local:8080"]
```

Over plain HTTP that token crosses the network with every scrape: see [HTTPS](#https-optional) where
the network is not trusted. The metrics are listed under [Metrics](http-api.md#metrics). Worth an
alert: `up{job="wireroost"} == 0`, `wireroost_disk_free_bytes` close to `min_free_mb`,
`wireroost_attachments_size_bytes` close to `wireroost_attachments_limit_bytes`, and a rise of
`wireroost_http_responses_total{class="5xx"}`.

## HTTPS (optional)

By default the server listens on plain HTTP at `0.0.0.0:8080`, which is enough for a local
network. If HTTPS is needed, set `listen = "127.0.0.1:8080"` and put a reverse proxy in front of
the server; a template for Caddy with a local certificate authority is in
[`deploy/Caddyfile.example`](../deploy/Caddyfile.example). The client and proxy timeouts must be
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
