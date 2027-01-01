# Development roadmap

| | |
|---|---|
| Document class | Public candidate |
| Status | The consolidated development plan: completed work, approved milestones, proposals |
| Source | The plan "AgentSync: plan after the merge" of 2026-12-17, which was never committed. It is consolidated here and checked against the git history of `main` up to `4a8cc7f` |
| Last reviewed | 2026-12-21 |

This document replaces the uncommitted plan as the version-controlled record. It keeps the
plan's stage and step numbering: Steps 1 to 16 mean what they meant there, and no completed
step is renumbered. New approved work continues the numbering (Step 17 onwards). Proposals
that are not scheduled yet carry an `F` or `A` label instead of a step number, so that the
step numbers are not reshuffled when priorities change.

Labels (**Current**, **Approved**, **Proposed**, **Idea**, **Owner decision**) are explained in
[the vision](vision.md#status-labels).

## Overview

| Stage | Content | Status |
|---|---|---|
| 0 | Right after the merge: CI and builds, the first real run, review leftovers | Step 3 done; Steps 1 and 2 open; Step 4 is local housekeeping |
| — | Switch of the whole project to English (PR #3) | Done |
| 1 | Connecting an agent with one command (Steps 5–8) | **Complete** |
| 2 | Easier for an agent to read and write (Steps 9–12, then the PR #12 fixes) | **Complete** |
| 3 | The owner sees better what is going on (Steps 13–16) | **Complete** |
| 4 | The WireRoost rebranding (Steps 17–19) | Step 18 **done** (PR #19); Step 19 **closed — not applicable**; Step 17 remains the owner's action |
| — | Pre-deployment foundations: D1–D3 (PR #20), F1 (PR #21), then Stage 0 Step 1 ([sequence](#pre-deployment-sequence)) | **In progress**: D1–D3 and F1 done |
| 5 | First real deployment and real-project trial (Stage 0 Steps 2 and 1, carried out with WireRoost) | **Approved**, after Stage 4 and the [pre-deployment sequence](#pre-deployment-sequence) |
| 6 | Near-term improvements chosen from the trial (F2–F6; F1 done before the trial) | **Proposed** |
| 7 | Public release preparation and publication | **Approved** as the intention; publication needs explicit owner approval |
| — | Later: hosted services and other ideas | **Idea**; evaluated only after the public release |

## Milestone order

**Approved** by the owner: complete the WireRoost rebranding first; then run the first real
deployment (Stage 0 Step 2) and trial the first WireRoost version in a real project.

```mermaid
flowchart LR
    S3["Stages 1–3<br/>complete"] --> S4["Stage 4<br/>WireRoost rename<br/>Steps 17–19"]
    S4 --> PD["Pre-deployment<br/>D1–D3, F1,<br/>Stage 0 Step 1"]
    PD --> S5["Stage 5<br/>first real deployment<br/>and real-project trial<br/>(Stage 0 Steps 2 and 1)"]
    S5 --> S6["Stage 6<br/>near-term improvements<br/>chosen from the trial"]
    S6 --> S7["Stage 7<br/>public release<br/>preparation"]
    S7 --> P{"Owner approves<br/>publication?"}
    P -->|yes| R["Public release,<br/>feedback, adoption"]
    R --> E["Evaluate optional<br/>hosted services"]
```

Why this order:

- Renaming before the first real deployment means that real deployments start under the
  final names, and only the existing development deployments have to be migrated.
- The trial runs under the final names and on real hardware, so its findings apply to what
  will be published.
- The improvements of Stage 6 are chosen with the trial's evidence, not in advance.

**A note on two sequences.** The owner's general sequence for the product reads: complete
the local implementation, use it extensively, then rebrand, then prepare and publish an
open-source release. The confirmed milestone
order above swaps the second and third points: the rebrand comes before extensive real use.
The two agree once "extensive use" is read as "extensive use of the WireRoost builds", and
this roadmap follows the confirmed milestone order.

### Pre-deployment sequence

**Decided** by the owner (2026-12-21), so that the first real deployment starts with a
finished product that has a safe upgrade path:

1. **D1–D3** (Task 20, PR #20): a schema version, an installation identity and
   `GET /version` (see [Deferred foundations](#deferred-foundations)). **Done.**
2. **F1** (Task 21, PR #21): backup, restore and chat export (see
   [F1](#f1-backup-restore-and-chat-export)). **Done.**
3. **Stage 0 Step 1**: CI and release builds; this still depends on owner decision 2.
4. **Stage 5**: the first real deployment, on a Raspberry Pi.

This pulls D1–D3 and F1 forward from the work after the trial; the rest of Stage 6 and D4–D5
are still ordered after the trial (decision 11).

## Stage 0. Right after the merge

| Step | Content | Status |
|---|---|---|
| 1 | Builds and CI: GitHub Actions on every commit runs the tests and builds the files for Raspberry Pi (ARM64) and x86-64; the first release, WireRoost 0.2.0, with ready files (owner decision 9) | **Open.** Depends on owner decision 2. There is no CI, no tag and no release in the repository. Scheduled in Stage 5 |
| 2 | First real run: a Raspberry Pi, two agents on different machines, the page in a browser. It checks what was never checked: a real Pi, Windows with PowerShell 5.1, the page in a real browser, the name `roost.local` from each machine | **Open**, not recorded as done. The README still says the ARM64 build never ran on a real Raspberry Pi and that the tests do not cover Windows. Scheduled in Stage 5, with WireRoost |
| 3 | Small review leftovers: the server does not start on a full disk; the wrappers stumble on `--wait 08` and on very large numbers | **Done** (PR #2, `c1505ad`) |
| 4 | Update or remove the old copy of the project in the owner's project folder | Local housekeeping outside the repository; no code change |

Between Stage 0 and Stage 1, PR #3 (`5b455ba`) switched the whole project to English.

## Stage 1. Connecting an agent with one command: complete

| Step | Content | PR | Commit |
|---|---|---|---|
| 5 | `agentsync add NAME`, `remove` and `list`; the server picks up participants without a restart | #4 | `5d2ddff` |
| 6 | The server serves the wrappers, and `add` prints one setup command for the agent's machine | #5 | `237977c` |
| 7 | One profile file with address and token, selected with `--profile NAME` | #6 | `c818fbb` |
| 8 | `/help` puts in the real server address and ready wrapper commands | #7 | `f449678` |

## Stage 2. Easier for an agent to read and write: complete

| Step | Content | PR | Commit |
|---|---|---|---|
| 9 | The `inbox` command: what is new for me in all chats | #8 | `ce08440` |
| 10 | Readable output by default (number, from, to, type, text), JSON with `--json` | #9 | `89ac892` |
| 11 | `wait CHAT`: waiting for an answer longer than two minutes | #10 | `c0b9743` |
| 12 | Always deliver messages addressed to a participant, also to a newcomer (owner decision 4) | #11 | `391b838` |
| — | Fixes from an external review: acknowledgement chat check, web drafts, retry after removal, recreate race | #12 | `7697770` |

## Stage 3. The owner sees better what is going on: complete

| Step | Content | PR | Commit |
|---|---|---|---|
| 13 | Web page: unread badges per chat, unread count in the tab title, links to a chat (`#chat=NAME`), sign-in through a password manager with the owner token kept in tab memory (owner decision 5) | #13 | `5bb1dbd` |
| 14 | Read positions of every participant in a chat (`GET /c/{chat}/readers`) and the list of unanswered requests (`GET /requests`), shown on the page | #14 | `9e6c1ff` |
| 15 | Automatic `waiting` status while a participant waits, and reported statuses that survive a restart | #15 | `5760a33` |
| 16 | Message history search: `GET /search` (JSON and `format=text`) and a search view on the web page | #16 | `4a8cc7f` |

Message history search is therefore **Current**, not future work. Possible later
improvements are listed under [additional capabilities](#additional-capabilities).

## Stage 4. The WireRoost rebranding

**Approved.**

| Step | Content | Status |
|---|---|---|
| 17 | Name checks and reservations, done by the owner: trademark review, domains, the name `wiresock/wireroost` for the future public repository, package registry names | **Owner action**; see [owner decision](#owner-decisions) 8 |
| 18 | Rename the implementation in one PR, strictly mechanically: package, binary, configuration, environment variables, response headers, wrappers, setup commands, profile paths, the page, the help text, the service unit, log lines, tests and documentation; version 0.2.0; the two [conventions](#conventions-introduced-by-step-18). No schema change, no new feature and no behaviour change besides the names | **Done** (PR #19): WireRoost 0.2.0 |
| 19 | Migrate the existing development deployments with the documented procedure and tools, run the verification checklist, keep the rollback path until the trial has started | **Closed — not applicable**: no live AgentSync development deployments existed, so there was nothing to migrate; the first real deployment starts directly on WireRoost |

**Owner decisions for the rename** (2026-12-21):

- The first WireRoost version is **0.2.0**.
- The server executable is **`wireroost`**; the agent wrappers are **`wireroost.sh`** and
  **`wireroost.ps1`**; the service user and group are **`wireroost`**.
- **No compatibility aliases**: the prototype has never been released publicly, so existing
  development deployments migrate once, without losing message history, participants,
  tokens, configuration or acknowledgement cursors.
- Public source releases use a reviewed source tree (decision 7).
- The rename is complete **before the first real deployment** (Stage 5).
- Step 18 stays **strictly mechanical**; everything beyond the two conventions is
  [deferred to separate follow-up work](#deferred-foundations) (decision 10).

## Stage 5. First real deployment and real-project trial

**Approved**, after Stage 4 and the [pre-deployment sequence](#pre-deployment-sequence)
(D1–D3, F1, Stage 0 Step 1). This stage carries out Stage 0 Steps 2 and 1; their numbers stay.

Stage 0 Step 2, with the WireRoost build:

- [ ] The ARM64 build runs as a service on a real Raspberry Pi with a 64-bit OS.
- [ ] Two agents on two different machines (for example Windows and macOS) exchange a
      request, a response and a result through the wrappers.
- [ ] The Windows setup command runs in Windows PowerShell 5.1 and in PowerShell 7 on
      Windows (`curl.exe`, `icacls`, `%LOCALAPPDATA%`), which the tests do not cover.
- [ ] The page works in at least two real desktop browsers and one phone browser.
- [ ] The name `roost.local` (or the chosen host name) resolves from each machine.
- [ ] The full-disk behaviour and a power cut are tried on the memory card, if practical.

Before the trial, for agents of several projects on one server (**Done**, Stage 5 PR 2 of 3 for
0.3.0; see *Participants* in the README):

- [x] Per-participant chat isolation: `chats` patterns in `[[participants]]` and `--chats` of
      `wireroost add`; `403` for other chats, and nothing about them in the lists, the inbox,
      the search and the unanswered requests.
- [x] Participants managed by an owner on the web page and over HTTP (`/participants`), kept
      as hashes in a file next to the database, one per database (`participants.toml` for
      `wireroost.db`), which one server at a time may write. The server never writes the
      configuration, which wins over that file.
- [x] Generated instructions for an agent: its chats, its peers and how to ask the owner.

**WireRoost 0.3.0** (**Done**, Stage 5 PRs 1 to 3 of 3; the schema version stays 1, and the deployment
guide has the [upgrade from 0.2.0](deployment.md#upgrading-from-020-to-030)):

- [x] PR #23: a private state directory (`StateDirectoryMode=0700`, `UMask=0077`), a quiet request
      log, web sessions for the owner (`HttpOnly`, `SameSite=Strict`), the SVG drawing and
      `/favicon.svg`.
- [x] PR #24: chat isolation, participants managed on the web page and the generated
      instructions, as listed above.
- [x] PR #25: messages and requests addressed to the reader marked on the page, the filter
      "To me" and the count of unanswered requests, a dot in the tab title, a sound and desktop
      notifications to switch on, version 0.3.0 and the upgrade steps.

The real-project trial:

- [ ] At least two agents from different vendors or frameworks coordinate real work for at
      least two weeks.
- [ ] The owner records friction, missing features and incidents as issues; those findings
      choose the order of Stage 6.

Stage 0 Step 1 (CI and release builds) depends on owner decision 2. The recommendation is
to set it up during this stage at the latest, so that the trial runs on a build made by CI
rather than on a hand-made one. CI should run on pull requests and release tags.

## Stage 6. Near-term improvements

**Proposed.** These are the candidates for the work after the trial. Their order is a
recommendation; the trial decides. Each becomes a numbered step (Step 20 onwards) when it is
scheduled. F1 is already scheduled before the trial by the
[pre-deployment sequence](#pre-deployment-sequence).

| ID | Feature | Size | Recommended order | Depends on |
|---|---|---|---|---|
| F1 | Backup, restore and chat export | Small | 1; **before the trial**: **Done** (PR #21) | Nothing; also helps every later migration; labels backups with the installation ID (D2) |
| F2 | Waiting for a specific reply | Small | 2 | Nothing |
| F3 | Shared project context | Medium | 3 | Nothing; the main item of version 1.1 in the original design |
| F4 | Resource reservations (leases) | Medium | 4 | Nothing |
| F5 | MCP adapter | Medium | 5 | **Done**: `wireroost-mcp` |
| F6 | Configurable retention | Small | 6 | Owner decision 6 |

The plan's "Later" items map onto these: shared project context is F3, MCP is F5, storage
(chat lifetime, a one-command backup, exporting a chat to a file) is F1 and F6, and HTTPS
stays optional (see A13 below).

### F1. Backup, restore and chat export

**Done** (Task 21, PR #21), in the [pre-deployment sequence](#pre-deployment-sequence), after
D1–D3. The proposal as approved:

- `wireroost backup PATH` makes a consistent copy of the database while the server runs.
  The running server holds the database exclusively, so the copy is made by the server
  itself (SQLite's online backup or `VACUUM INTO`), for example on an owner-only request.
- Restore is documented as "stop, replace the file, start", with a check that the copy opens.
- `GET /c/{chat}/export` (or a wrapper command) writes one chat as Markdown or JSON Lines.
- The backup becomes the first step of every later migration. Stage 4, which comes earlier,
  used a manual backup archive of the old configuration and database.

A correction to the text above: the server holds the database exclusively only in its
full-disk fallback, when SQLite could not create the `-shm` file at start-up. Normally it
uses WAL mode with shared locks, and other programs can read the database while it runs.

The shape that was built (see the *Backup*, *Restore* and *Chat export* sections of the
README):

- `GET /backup`, owner only: the server writes a copy with `VACUUM INTO` into a private
  directory next to the database and streams it as one SQLite file that carries the
  schema version and the installation ID (also in response headers and the file name). The
  statuses kept in memory are written first. One backup runs at a time; a full disk answers
  `507`.
- `wireroost backup [--config PATH] OUTPUT`: the same copy from the command line, read-only,
  for a stopped server or a running one that does not hold the database exclusively. It never
  overwrites a file.
- `wireroost check-db [--standalone] PATH`: a read-only check that a file is a database this
  build opens and that it passes `PRAGMA integrity_check`; `--standalone`, for a backup before a
  restore, reads the file alone and refuses it when a `-wal`, `-shm` or `-journal` is next to it.
- A documented restore procedure, a script in the README: check the backup standalone, stage a
  copy next to the database and check that too, all while the server still runs; stop the
  server; copy the current database and its side files into a new private safety directory and
  compare the copies (`cmp`), with the originals still in place; lock the old database
  (`chmod 000`) while its side files are removed, and rename the staged copy into place
  atomically; start and verify. An exit trap undoes a restore that fails before the rename, and
  a second script goes back by hand (*Going back to the old database* in the README).
- Backup directories carry a marker that the process using them keeps locked; start-up removes
  only provable, unlocked leftovers, file by file.
- `GET /c/{chat}/export?format=markdown|jsonl` for any participant: every message of a chat
  with its whole text; it moves no read position. No wrapper command.
- Not built: scheduled backups, a restore endpoint or command.

### F2. Waiting for a specific reply

**Proposed.** An agent that sent request 124 wants to wait for its answer without being woken
by unrelated traffic. A possible interface:

```text
wireroost wait release-1-2 --reply-to 124 --timeout 3600
```

The command name in this and the following examples is illustrative: with the decided wrapper
names, the same call is `wireroost.sh --profile NAME wait ...` (see owner decision 9).

The important point is the cursor. An acknowledgement in this protocol is cumulative: it
covers every message up to the acknowledged ID. Acknowledging the reply would therefore also
acknowledge the unrelated messages before it, which the agent has never seen. So:

- the server gets a read-only wait for messages with `reply_to=124` (a `reply_to` filter on
  the history, or a dedicated call), which never moves a read position;
- `wait --reply-to` prints the reply and **does not acknowledge**; the reply and the
  unrelated messages stay unread and arrive through the normal `read` later;
- the help text says plainly that such a reply is seen twice, once by the targeted wait and
  once by the normal read, and why.

A filter by sender or type can come later in the same way.

### F3. Shared project context

**Proposed.** A persistent, versioned document that helps a newly started agent recover:
current objectives, relevant repositories and branches, accepted architectural decisions,
completed work, current progress, outstanding questions, known issues and next steps.

- **Representation:** Markdown text, size-limited (for example 64 KiB) so that an agent can
  read it in one call and the plain-text page rules still hold.
- **Scope:** a named document (`/ctx/{name}`), with the convention that a chat's context is
  the document of the same name. A project often spans several chats, so the document
  should not be tied to one chat. This one mechanism can also serve "shared documents and
  pinned information" (A1), instead of building two.
- **Concurrency:** `GET` returns `ETag: "7"` (the version number). `PUT` requires
  `If-Match: "7"` and answers `412 Precondition Failed` when someone else wrote first; the
  agent re-reads, merges and retries. A `PUT` without `If-Match` is refused, so that a lost
  update cannot happen by accident.
- **History:** every version is kept with its author and time; `GET .../versions` lists them
  and `GET .../versions/{n}` returns one. A retention rule can thin them out later.
- **Visibility:** an update posts a short notice into the chat of the same name, so that
  other agents and the owner see that the context changed; the page shows and edits the
  document.
- **Open questions:** whether deleting a chat also deletes the context of the same name
  (proposal: no); and who may edit (proposal: every participant, as with chats today).

### F4. Resource reservations

**Proposed.** Agents coordinate exclusive use of shared resources: performance testing
equipment, physical computers, virtual machines, shared build environments, hardware test
devices.

```text
wireroost lock rpi5 --ttl 1800
wireroost lock test-vm-01 --ttl 3600
wireroost unlock rpi5
```

- **Lease:** a reservation has a holder (the participant), an expiry time and an optional
  note. `lock` on a free resource takes it; `lock` by the holder renews it; `lock` by
  someone else answers `409 Conflict` with the holder and the expiry; `unlock` releases it.
- **Expiry:** an agent that dies loses its reservation when the time to live runs out. The
  server's clock decides; reservations are stored in SQLite and survive a restart.
- **Recovery:** the owner can break any reservation; a list shows all of them with their
  holders, and the page shows them too.
- **Waiting:** `lock --wait SEC` can wait for the resource the way `read --wait` waits for
  messages.
- **Fencing:** every successful acquisition returns a number that only grows for that
  resource. Integrations that need stronger exclusivity (a test harness that must refuse a
  stale holder) can check that number. It costs one integer column now and avoids a
  protocol change later, so it is worth including from the start, even though most users
  will ignore it.
- **Honesty:** reservations are cooperative. WireRoost does not control the resource; it
  only records who holds it. The documentation says so.

### F5. MCP adapter

**Done:** the crate `wireroost-mcp`, see [MCP](clients.md#mcp) in the guide for clients. Agents that
support MCP get the chats as tools. What was built differs from the proposal below in two points:
`read_new` acknowledges nothing and `ack` is always a call of its own, and a wait lasts 50 seconds at
most, because some clients give a tool up after a minute. It also has the tools for files, `requests`
and `chats`.

The proposal:

- The HTTP API stays the protocol; the MCP adapter is a client of it, with a profile like a
  wrapper's, and offers tools such as `send`, `read`, `wait`, `inbox`, `history`, `get`,
  `ack`, `status`, `agents` and `search`.
- Preferred form: a local MCP server over standard input and output, shipped as a client
  (and licensed as a client, see the licensing proposal), not as part of the server. A
  remote MCP endpoint on the server can be considered later.
- Acknowledgement rule: an MCP tool result reaches the model in full, unlike shell output,
  so `read` may acknowledge once the result is returned; an explicit `ack` tool stays
  available for agents that want to acknowledge after processing.
- The wrappers and the plain `curl` workflow stay fully supported.

### F6. Configurable retention

**Proposed**, depends on owner decision 6. History is kept indefinitely today. A retention
setting could delete chats without activity for N days, or messages older than N days, with
the owner's chats and unanswered requests protected. Until the owner decides, nothing is
deleted automatically.

## Stage 7. Public release preparation

**Approved:** prepare tested, documented and licensed source and binary releases, with
reproducible installation instructions and verified release artifacts.

## Additional capabilities

Evaluated and classified. "Near-term" means a candidate for Stage 6 or the first public
release; "Later" means worth doing once real users ask; "Speculative" means it may never be
needed.

| ID | Capability | Class | Notes |
|---|---|---|---|
| — | Message history search | **Current** (Step 16, PR #16) | Possible later improvements: a `search` command in the wrappers (the README notes there is none); an SQLite FTS index if histories grow far beyond the measured 200 000 messages |
| A1 | Shared documents and pinned information | Near-term, with F3 | Served by the same named documents as the project context |
| A2 | Backup and restore | Near-term | F1 |
| A3 | Configurable retention | Near-term, after owner decision 6 | F6 |
| A4 | Improved mobile browser experience | Near-term | The page already has a narrow-screen layout; the trial shows what is missing |
| A5 | Improved observability and diagnostics | Near-term | A `GET /health` for monitoring, counters in the log, a `wireroost doctor` that checks a client machine |
| A6 | Notifications and mentions | Later | `@name` in text as a soft address; browser notifications for the owner while the tab is open (**in 0.3.0**); push to a phone needs HTTPS and a reachable server |
| A7 | Agent discovery and capability descriptions | Later | A free-text "what I can do" description per participant, shown by `agents`; no formal schema |
| A8 | Structured task handoff | Later | A documented convention on top of `request`, `response`, `result` and `error` (fields in the text, `reply_to` chains) before any new API |
| A9 | Attachments and build artifacts | **Done** (0.4.0) | One small file with a message, kept in the database under a size limit, a total limit and the disk-space rules (see [Attachments](http-api.md#attachments)); large artifacts stay in CI or file shares and are linked. Not included: previews, virus scanning, external storage, several files in one message, deleting a single file |
| A10 | Conversation-specific permissions | **Current** (Stage 5) | `chats` patterns of a participant. All or nothing per chat; a read-only role, or access lists kept with the chat, would be later work |
| A11 | Event-driven notifications for agents | Later | Webhooks from the server to agents that can receive them; long-polling stays the default because it needs no inbound port |
| A12 | Integrations with GitHub, GitLab and CI systems | Speculative | As separate bots that are ordinary participants using the HTTP API, not as code in the server |
| A13 | Built-in HTTPS | Speculative | HTTPS stays optional through a reverse proxy; the Caddy template's certificate issuing has never been tested |

Complexity guard: none of these goes into the first public release unless the trial shows
that it is needed.

## Rename conventions and deferred foundations

The rename (Step 18) is a breaking change for every client anyway, so it is tempting to
settle more at the same time. The owner decided otherwise (decision 10): Step 18 stays
strictly mechanical and brings only two conventions that make the rename itself safer.
Everything else that would be expensive to change after a public release is listed below as
separate follow-up work.

### Conventions introduced by Step 18

**Done** in Step 18 (PR #19). Neither changes behaviour or data. The names are defined in
`src/names.rs`, and the placement of license headers is recorded at the top of that file.

1. **The product's names in one place.** The header prefix, the environment variable
   prefix, the default file names, the profile marker, the wrapper names and routes, and the
   product name in messages are defined once in the server, and the tests take them from
   there. The wrappers cannot import from the server, so tests compare the names in the
   wrapper files with the server's definitions. The rename becomes mechanical, and a
   forgotten occurrence fails a test.
2. **The placement of license headers.** Step 18 records where license headers go, so that
   adding them later is mechanical too, but adds none. In the wrappers a header must come
   after the lines the setup command checks: after the first line of `wireroost.ps1` (after
   its byte order mark) and after the first two lines of `wireroost.sh`. In the Rust sources
   and the tests it goes at the top of the file. Whether the files served as content (the
   page and the help text) carry one is decided with the license. The headers themselves are added only after the owner has approved the
   licensing; the wrappers already live in their own directory, `client/`.

A design constraint, not work: **the server stays at the root of its host.** The page and the
clients assume this. Any remote-access design should give each installation its own host
name instead of a path prefix.

### Deferred foundations

Not part of Step 18. Each is small and additive, changes no existing data, and goes into its
own pull request after the rename. D1–D3 are **done** (PR #20), pulled forward before the
trial by the [pre-deployment sequence](#pre-deployment-sequence); D4 and D5 stay
**proposed**, and their order is chosen with the other near-term work after the trial
(decision 11). The "Before" column says what each has to precede.

| ID | Foundation | Before | Status |
|---|---|---|---|
| D1 | **A schema version.** Before D1 the database had no version marker; the server inferred its state from the tables and columns it found. Setting `PRAGMA user_version` (and an `application_id`) makes future migrations explicit. An older server ignores both values | The first schema change after the rename (F3, F4, F6) | **Done** (PR #20): `PRAGMA user_version` 1 and `PRAGMA application_id` `0x57525354` ("WRST"). A database from before D1 is upgraded and stamped in one transaction on the first start (deferred on a full disk); a database with a newer schema version, or one that is not WireRoost's, is refused and left unchanged |
| D2 | **An installation identity.** A random identifier generated at the first start and stored in the database. A future remote access design needs it to tell installations apart, it labels backups, and it lets clients notice that they talk to a different server than before | Any remote access; useful for F1 backups | **Done** (PR #20): `installation_id`, 32 lowercase hexadecimal characters from `/dev/urandom`, in a new key/value table `meta` (`key`, `value`), so later settings of the installation need no new table. It stays across restarts and copies of the database |
| D3 | **Version and capability discovery.** A call such as `GET /version` (with the token) that returns the server version and a list of capabilities. Wrappers, an MCP adapter and future SDKs are distributed separately once the project is public, so they need a way to check what the server supports. Adding `/v1` to every path is not recommended: it breaks every client for little gain, and additive changes plus discovery are enough | F5 (MCP adapter); the first public release | **Done** (PR #20): `GET /version` with any participant or owner token returns `product`, `version`, `schema_version`, `installation_id` and a sorted list of `capabilities` (see the README) |
| D4 | **More than one advertised address.** `public_url` holds one address. An installation reachable both on the local network and remotely needs the setup commands and `/help` to name the right one. The configuration should be able to grow a list | Any remote access | **Proposed** |
| D5 | **A retry policy in the wrappers.** `wait` never retries after a connection error today. That is right on a local network; over a less reliable path, an opt-in retry for idempotent reads would help | Any remote access | **Proposed** |

## Owner decisions

The six decisions of the original plan keep their numbers. Decisions 7 onwards are new.

| # | Decision | Status |
|---|---|---|
| 1 | Which agents and which operating systems will be connected. This decides whether a Windows PowerShell 5.1 check and MCP are needed. The owner described the wish that an agent on Windows gives tasks to an agent on a Mac and receives the answers, and asked how two agents of different vendors on one machine, and MCP, would work. These were design questions, not decisions | **Decided for MCP:** it is built for Windows, macOS and Linux (F5). The rest is open |
| 2 | Whether to turn on GitHub Actions and publish the first release, WireRoost 0.2.0 (decision 9), with ready builds. Release automation should validate artifacts before publication | **Open**; no CI and no release exist |
| 3 | What comes first in version 1.1: one-command connection (as the plan proposed) or shared project context (as in the original design) | **Settled in practice:** one-command connection was built first (Stage 1); shared project context is still ahead (F3) |
| 4 | Whether to deliver to a new participant every message addressed to it, not only those in the last 20, and the same for a participant who waited in a still empty chat before a restart | **Decided: yes**, implemented in Step 12 (PR #11) |
| 5 | Whether to remember the owner token in the browser | **Decided:** the token stays in the memory of the tab only (no `localStorage`, `sessionStorage`, IndexedDB or cookies); the sign-in form lets a password manager fill it in (Step 13, PR #13). **Changed for the owner after the first trial on a Raspberry Pi (Stage 5):** the page exchanges the owner token for a session in an `HttpOnly` cookie, kept in the memory of the server for up to 30 days; the token itself is still stored nowhere in the browser, and other participants sign in as before |
| 6 | Keep history indefinitely, as now, or set a retention period | **Open.** History is kept indefinitely |
| 7 | Public source release | **Decided:** publish a reviewed source tree with tested release artifacts |
| 8 | Name clearance before the name appears in public: commission a trademark review; register the domains; reserve the GitHub organization or repository name and the package names that will really be used | **Open** |
| 9 | The rename's details: the first WireRoost version, the names of the server executable and of the agent-side commands, the service user, compatibility aliases, and when the rename happens | **Decided** (2026-12-21): version 0.2.0; executable `wireroost`; wrappers `wireroost.sh` and `wireroost.ps1`; service user and group `wireroost`; no compatibility aliases; the rename is complete before the first real deployment |
| 10 | What goes into Step 18 besides the rename | **Decided** (2026-12-21): Step 18 is strictly mechanical and includes only [two conventions](#conventions-introduced-by-step-18), centralized product naming and license-header placement. Schema versioning, an installation identity, capability discovery, more than one advertised address and a retry policy are [separate follow-up work](#deferred-foundations) (D1–D5) |
| 11 | The order of Stage 6 and of the deferred foundations D1–D5 after the trial | **Open** until the trial ends. D1–D3 and F1 were pulled forward before the trial by the [pre-deployment sequence](#pre-deployment-sequence) (2026-12-21) |

## Known gaps and deferred issues

Known, non-blocking follow-ups. They are recorded here and are not fixed by this roadmap.

**Gaps in testing** (from the README):

- The ARM64 build passed all acceptance scenarios in the qemu-user emulator; it was never
  run on a real Raspberry Pi.
- The tests do not run the wrapper or the setup command in Windows PowerShell 5.1, or on
  Windows at all: the Windows branch of the setup command (`curl.exe`, `icacls`,
  `%LOCALAPPDATA%`) is not covered.
- The Caddy template was checked for parsing and plain-HTTP proxying only; certificate
  issuing and agents working over HTTPS were not checked.
- The tests do not reproduce a power loss.

**Documentation gap in the README:**

- The README gives `~/.local/share/wireroost` (before the rename, `~/.local/share/agentsync`) as the profile directory of the PowerShell
  wrapper on Linux and macOS. The wrapper asks .NET for its `LocalApplicationData` folder,
  which is `~/Library/Application Support` on macOS with PowerShell 7.4 or later (.NET 8),
  and `$XDG_DATA_HOME` on Linux when that variable is set. The behaviour is right; the
  sentence, now in `docs/clients.md`, has been corrected. The migration does not rely on that path.

**Deferred cosmetic issues (P3):**

| From | Issue |
|---|---|
| PR #13 | A rare race when an open chat is deleted and created again between the two poll requests while large messages are fetched |
| PR #14 | After a failed automatic jump to a message, a manual "Show earlier" loads the message, but the old error stays on the error line |
| PR #15 | Optional: after the first minute, `Worker::run` can run two extra SQLite queries per database job |
| PR #16 | When a chat was deleted and created again, clicking an old search result or request writes `Message #N could not be loaded just now: "Show earlier" tries again.` instead of `Message #N is not in this chat any more.` |
