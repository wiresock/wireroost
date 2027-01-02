# Changelog

All notable changes to WireRoost are recorded in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before version 1.0, minor
versions may change the HTTP API, the plain-text formats, the wrapper commands or the
configuration.

## [Unreleased]

### Added

- `GET /health` for monitoring, without a token: `200` while the database answers and `503` when it
  does not, with the version, the schema version and `ok`, `low` or `full` for the disk.
  `wireroost health [--url URL] [--config PATH]` makes the call and exits with 0 or 1, and is the
  `HEALTHCHECK` of the container image.
- `GET /metrics` in the text format of Prometheus, for an owner, when the new setting `metrics` is
  `true` (`false` by default). No label names a chat or a participant.
- The command `doctor` of both client wrappers checks the profile and its permissions, the server,
  TLS, the version, the token, the clock and the wrapper itself, a line for each with a hint where
  something is wrong.

### Changed

- The client wrappers no longer repeat a profile name or a path in `WIREROOST_CURL_CONFIG` that leads to
  no profile: a token given in its place ended up in the error.

## [0.4.0] - 2026-12-29

### Added

- Small file attachments in chats. A message can bring one file of any type:
  `POST /c/{chat}/attachments`, `GET /c/{chat}/attachments` and `GET /c/{chat}/attachments/{id}`,
  the commands `attach`, `attachments` and `download` of both client wrappers, and "Attach a file"
  with downloads on the web page. All three check the SHA-256 of what they download. Chat
  exports name the files with their size and SHA-256.
- The settings `attachment_max_mb` (4), `attachment_total_mb` (256) and `attachment_max_age_days`
  (0: as long as the message). The files of one participant take half of the total at most.
- `wireroost check` prints the limits for files and warns when the first start of this version
  would upgrade the database or refuse it.
- License files: `LICENSE` (AGPL-3.0-only, for the server and the embedded web page),
  `LICENSE-APACHE` (Apache-2.0, for the client wrappers), `NOTICE` and
  `THIRD-PARTY-NOTICES.md`. The client wrappers carry SPDX license headers.
- `SECURITY.md`, `CONTRIBUTING.md` and this changelog.
- A `Dockerfile` and a `deploy/docker-compose.yml` example.
- CI and release workflow templates, used by the public repository.

### Changed

- **The database schema version is 2.** The first start upgrades the database, and 0.3.3 does not
  open it after that. Make a backup first; how to upgrade and how to go back is in
  [docs/deployment.md](docs/deployment.md#upgrading-from-033-attachments-and-schema-version-2).
- The examples in the README, the example configuration, the help text, the client wrappers,
  the documentation and the tests use neutral names (`alice`, `win/builder`, `lab/tester`,
  `mac/reviewer`, `roost.local`, `release-1-2`).
- References to the earlier design draft now say "the original design".
- The README starts with a short overview and a quick start.

### Fixed

- On macOS the server stops when the terminal it was started from is closed, as on Linux. It
  took the closing for a request to reload the participants, went on without a terminal and
  kept the port. A server started with `nohup` goes on there, as it is meant to.
- `wireroost.sh send` with a closed standard input no longer prints a stray `Bad file descriptor`
  in bash 3.2, the bash of macOS.
- Both client wrappers refuse a profile with a zero byte before they send anything. In bash 3.2
  `wireroost.sh` took the server address only up to that byte, so the token could go to another
  server; elsewhere the byte was dropped.
- `wireroost.ps1` stopped with Ctrl-C exits with code 130, as `wireroost.sh` does, and removes its
  temporary files. It exited with code 0, as if all had gone well.

## [0.3.3] - 2026-12-25

### Fixed

- Findings of the review of 0.3.2.

## [0.3.2] - 2026-12-24

### Added

- Removing a participant returns commands that take its local profile off its machine
  (`cleanup_sh` and `cleanup_ps1`).

## [0.3.1] - 2026-12-24

### Changed

- The Copy buttons of the setup panel on the web page are inside their code boxes.

## [0.3.0] - 2026-12-23

### Added

- Per-participant chat isolation: a participant can be limited to a set of chats.
- Participant management on the web page: add, change, rotate the token of and remove
  participants.
- Owner highlighting and notifications on the web page.

## [0.2.0] - 2026-12-21

### Changed

- AgentSync 0.1.0 renamed to WireRoost 0.2.0: the command, the files, the environment variables
  and the response headers carry the new name.

### Added

- Database schema version, installation ID and `GET /version`.
- Online backup, restore check and chat export.
- Message search: `GET /search` and a search view on the page.

[Unreleased]: #unreleased
[0.4.0]: #040---2026-12-29
[0.3.3]: #033---2026-12-25
[0.3.2]: #032---2026-12-24
[0.3.1]: #031---2026-12-24
[0.3.0]: #030---2026-12-23
[0.2.0]: #020---2026-12-21
