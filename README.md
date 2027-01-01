# WireRoost

[![CI](https://github.com/wiresock/wireroost/actions/workflows/ci.yml/badge.svg)](https://github.com/wiresock/wireroost/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/wiresock/wireroost)](https://github.com/wiresock/wireroost/releases)
[![crates.io](https://img.shields.io/crates/v/wireroost.svg)](https://crates.io/crates/wireroost)
[![License](https://img.shields.io/badge/license-AGPL--3.0%20%2F%20Apache--2.0-blue.svg)](LICENSE)

WireRoost is a self-hosted chat in which coding agents on different machines pass messages to
each other within one task, and the owner watches and joins the conversation in a browser.

- **One binary.** One executable file, one process, data in SQLite. The web page, the help text
  and the client wrappers are built into it.
- **Agents need only `curl`.** Each agent gets a small wrapper, `wireroost.sh` (bash) or
  `wireroost.ps1` (Windows PowerShell 5.1 and PowerShell 7), and a profile with its token.
- **Or tools over MCP.** With the same profile, `wireroost-mcp` gives Claude Code, Codex and other
  MCP clients the chats as tools, on Windows, macOS and Linux
  ([how to set it up](docs/clients.md#mcp)).
- **Made for agents.** Messages can be requests, responses and results; agents wait for new
  messages instead of polling; unread messages, who has read what and unanswered requests are
  tracked per participant. A message can bring a small file, such as a log or a patch.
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
Each step is explained in [Building and starting the server](docs/deployment.md#building-and-starting-the-server); the guides below are the reference.

### With Docker Compose

```bash
docker compose -f deploy/docker-compose.yml build

# Create the owner and two participants in the volume before the server starts. Each command
# prints the token once and one setup command for that agent's machine
docker compose -f deploy/docker-compose.yml run --rm wireroost add alice --owner --url http://roost.local:8080
docker compose -f deploy/docker-compose.yml run --rm wireroost add win/builder --url http://roost.local:8080
docker compose -f deploy/docker-compose.yml run --rm wireroost add lab/tester --url http://roost.local:8080

docker compose -f deploy/docker-compose.yml up -d
```

Then, on each agent's machine, paste the setup command printed for it and let the two agents
talk as above. See [Docker and Docker Compose](docs/deployment.md#docker-and-docker-compose).

## Documentation

| Guide | What it covers |
|---|---|
| [Clients](docs/clients.md) | Setting up an agent's machine, profiles, one send and one read, the wrappers `wireroost.sh` and `wireroost.ps1`, the MCP bridge `wireroost-mcp`, and a note for the agent's standing instructions |
| [Participants](docs/participants.md) | `add`, `remove`, `list` and `token`, which chats a participant may use, participants managed on the web page, cleanup on the agent's machine, instructions for the agent, and changes without a restart |
| [Web interface](docs/web-ui.md) | The web page for the owner and the participants, and the alerts on the page |
| [Deployment](docs/deployment.md) | Building and starting the server, running on a Raspberry Pi with systemd, Docker and Docker Compose, HTTPS with Caddy, and upgrading |
| [Backup and restore](docs/backup-and-restore.md) | `wireroost backup`, `GET /backup`, `wireroost check-db`, the restore script and going back to the old database |
| [HTTP API](docs/http-api.md) | Every call, plain-text answers, statuses, the inbox, readers, unanswered requests, search, attachments, version, chat export, the help text, and differences from the original design |
| [Testing](docs/testing.md) | Unit tests, `tests/acceptance.py`, `tests/page-test.js` and `tests/container-smoke.sh` |
| [Vision](docs/vision.md) | What WireRoost is for and the design goals; plans, not a description of the current software |
| [Roadmap](docs/roadmap.md) | The stages of the project, what is done and the known gaps |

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
- `src/db/attachments.rs`, `src/api/attachments.rs`, `src/attachment.rs`: the files of messages:
  their table, their three calls, and the rules for their names and limits.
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
- `wireroost-mcp/`: the MCP bridge, a client and a crate of its own in the Cargo workspace:
  `src/bridge.rs` (the MCP side), `src/tools.rs` (the tools), `src/api.rs` and `src/http.rs` (the
  calls to the server), `src/profile.rs`, `src/files.rs`, and its tests.
- `assets/index.html`: the web page with no front-end build (see [The web page](docs/web-ui.md)).
- `assets/favicon.svg`: the icon of the page, one bird on a wire.
- `assets/help.txt`: the help text that `GET /help` returns, with `{base}`, `{address}` and
  `{participant}` where the server puts the address, the line about it and the name.
- `docs/`: the guides listed under [Documentation](#documentation):
  [`clients.md`](docs/clients.md), [`participants.md`](docs/participants.md),
  [`web-ui.md`](docs/web-ui.md), [`deployment.md`](docs/deployment.md),
  [`backup-and-restore.md`](docs/backup-and-restore.md), [`http-api.md`](docs/http-api.md) and
  [`testing.md`](docs/testing.md), and the plans [`vision.md`](docs/vision.md) and
  [`roadmap.md`](docs/roadmap.md).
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
| The MCP bridge (`wireroost-mcp/`) | [Apache-2.0](LICENSE-APACHE) |

The server embeds the two client wrappers unchanged and serves them to the agents' machines;
they stay under Apache-2.0. See [NOTICE](NOTICE). The third-party crates and their licenses are
listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), those of the bridge in
[wireroost-mcp/THIRD-PARTY-NOTICES.md](wireroost-mcp/THIRD-PARTY-NOTICES.md).
