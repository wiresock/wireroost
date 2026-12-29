# Backup and restore

[← Back to the README](../README.md)

## Contents

- [Backup](#backup)
- [Restore](#restore)
- [Going back to the old database](#going-back-to-the-old-database)

## Backup

A backup is one SQLite file: a consistent copy of the whole database (messages, their
[files](http-api.md#attachments), read positions, statuses, the records of `Idempotency-Key`, the
schema version and the `installation_id`), with no `-wal` or `-shm` next to it. The configuration
`wireroost.toml` is not in it (see [Restore](#restore)), and neither is the file next to the
database with the [participants managed on the web
page](participants.md#participants-managed-on-the-web-page): `participants.toml` for
`wireroost.db`, `NAME.participants.toml` for a database `NAME`. Copy both separately. They hold
token hashes, not tokens.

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
# Backup written to /var/backups/wireroost/2026-12-21.db (49152 bytes, schema version 2, installation 3f9a1c0e...)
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
# OK: wireroost-3f9a1c0e-20261221T100000Z.db is a standalone WireRoost database file (schema version 2, installation 3f9a1c0e..., 812 messages in 9 chats, 14 attachments)
```

The number of attachments is there when the database has any. A backup of an earlier schema version
is accepted too, with a note that the server upgrades it on its first start.

On a problem it prints `wireroost: PATH: REASON` and exits with code 1.

Keep backups, `wireroost.toml` and `owner.token` outside any git working tree: the
`.gitignore` of this repository ignores `*.db`, `*.db-wal`, `*.db-shm`, `wireroost.toml` and the
files of managed participants, but not databases and configurations with other names.

## Restore

There is no restore command: a restore replaces the database file with a backup while the server
is stopped. For the service of [`deploy/wireroost.service`](../deploy/wireroost.service) with
`db_path = "/var/lib/wireroost/wireroost.db"`, save this script as `restore.sh`, set the paths at
its top and run it as an administrator with `sudo bash restore.sh`.

**For a version rollback**, stop the service and select the intended binary and compatible
configuration before running this script. Step 7 automatically starts the installed binary.
Starting 0.4.0 on a pre-0.4.0 backup upgrades its schema again; see
[Going back to 0.3.3](deployment.md#going-back-to-033).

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
      say "FAILED. The database was not touched. Keep the service stopped until the binary and configuration match the database; only then run: systemctl start wireroost"
      ;;
    switching)
      if [ ! -e "$NEW" ]; then
        say "The backup is in place, but a later step FAILED: see systemctl status wireroost."
      elif put_back; then
        rm -f "$NEW"
        say "FAILED. The old database is back in place. Keep the service stopped until the binary and configuration match the database; only then run: systemctl start wireroost"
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

8. Check the restored server: `GET /version` shows the `installation_id` of the backup (printed
   by `check-db --standalone`; the default backup name also includes its start), and the history of a chat, its readers
   (`GET /c/{chat}/readers`) and the statuses (`GET /agents`) are as they were at the time of the
   backup. Only then remove the safety directory.

**When a step fails**, the script stops, undoes what it can and says what state it left.
Before starting the service, select the binary and configuration for the database that is
actually in place. The restart hints from the script and the table below assume that they match.
For a failed 0.4.0-to-0.3.3 rollback before the rename, keep the service stopped and retry the
restore with 0.3.3, or put 0.4.0 and its compatible configuration back before restarting on the
old schema-2 database. After a successful rename, keep 0.3.3 for the restored schema-1 backup.

| Failed step | State | What to do |
|---|---|---|
| 1, 2 | The server and its database were not touched | Fix the cause, run the script again |
| 3, 4 | The old database is in place, untouched; the server may be stopped | Run the script again, or select the version and configuration compatible with the original database before starting the service |
| 5, or 6 (before the rename) | The script puts the side files back and unlocks the old database | The same |
| 5, or 6 (before the rename), and putting it back failed too | The old database is locked, the server refuses to start | [Go back by hand](#going-back-to-the-old-database) |
| 6 (after the rename), 7 | The backup is in place and stays there; the server may be stopped | Check the file system and the log, then start the intended restore version with compatible configuration, or see why it failed with `systemctl status wireroost` |

An old `-wal` or `-journal` must never lie next to the new file: SQLite would replay it into the
restored database. The old main file must not be left without its `-wal` either: after a crash
the log can hold everything, and a server started on the main file alone would find an empty
database and set up a new one, with a new `installation_id`. That is why the old file is locked
while its side files are gone, and why `db_path` is never without a file.

The script is not a transaction. `kill -9` or a power failure ends it without the clean-up:

- Before step 5 the old database is complete. Start the service on it only with a compatible
  binary and configuration. The file `wireroost.db.restoring` may be left; the next run asks
  you to remove it.
- Between the lock of step 5 and the rename of step 6, normally a moment, the database stays
  locked and the server refuses to start ("unable to open database file"). Go back by hand as
  below, then restore again. The lock is only set once the safety copy is complete and compared,
  so the copy can be relied on then.
- After the rename the backup is in place. With the intended binary and compatible configuration
  selected, `systemctl start wireroost` completes the restore.

The lock stops a server that runs as an ordinary user, as the service does; it does not stop one
that runs as root. Nothing else may use the database during the restore.

Neither `wireroost.toml` nor the separate file with
[web-managed participants](participants.md#participants-managed-on-the-web-page) is part of the
database backup: keep copies of both, if present. A database-only restore does not change the
tokens. Preserve the current participant files unless deliberately restoring a previous roster;
restoring an older roster can also restore revoked tokens. On a new machine, install the intended
server version and compatible configuration, including the managed participant file if present,
with the appropriate owner and private modes. Start that version once so it makes its database,
then run the script.

### Going back to the old database

This puts back the old database from the safety directory of a restore, after a restore that
was cut off while the database was locked, or after a complete one when the backup turns out to
be the wrong one (what was written since the restore is then lost). Run it as an administrator
the same way, as a script with `sudo bash`; if it is cut off, run it again. Do not use it with the
directory of a restore that failed in step 4: that copy may be incomplete, and the database
itself was not touched then.

The recovery script also starts the installed binary at the end. Stop the service and select the
version and configuration compatible with the database in the safety directory before running
it. If recovering the schema-2 database that preceded a 0.4.0-to-0.3.3 rollback, select 0.4.0
with its compatible configuration, not 0.3.3. To retry the rollback afterward, stop the service
again and select 0.3.3 and compatible configuration before restoring the pre-upgrade backup.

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
