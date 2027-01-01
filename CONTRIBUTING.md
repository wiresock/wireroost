# Contributing to WireRoost

Thank you for your interest in WireRoost. Bug reports and suggestions are welcome as issues.
Before you start a larger change, please open an issue to discuss it.

## Licenses

WireRoost uses two licenses (see [NOTICE](NOTICE)):

- the server and the embedded web page (`src/`, `assets/`, the tests and the build files) are
  licensed under **AGPL-3.0-only** ([LICENSE](LICENSE));
- the client wrappers (`client/wireroost.sh`, `client/wireroost.ps1`) are licensed under
  **Apache-2.0** ([LICENSE-APACHE](LICENSE-APACHE));
- the MCP bridge (`wireroost-mcp/`, with its tests) is licensed under **Apache-2.0** too.

Until a contributor agreement is published, external changes to the server are not accepted;
issues and bug reports are welcome in any case. By contributing to the client wrappers or the
MCP bridge, you agree that your contribution is licensed under Apache-2.0.

Only contribute code that you wrote yourself or that you have the right to contribute under
these licenses.

## Building and testing

You need stable Rust 1.89 or newer and a C compiler (for the bundled SQLite).

```bash
# The server and, with --all and --workspace, the MCP bridge. Without them: the server alone
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release

# Acceptance scenarios: only Python 3 is needed. The PowerShell wrapper is tested with
# PowerShell 7 (`pwsh`, or a path in WIREROOST_PWSH); without it those scenarios are skipped.
python3 tests/acceptance.py target/release/wireroost

# The built-in page, in jsdom against a live server (see [Testing](docs/testing.md))
npm install jsdom
node tests/page-test.js "$PWD/node_modules/jsdom" http://127.0.0.1:8080 <owner token> <agent token>
```

## Definition of done

A change is ready for review when:

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo test --workspace` pass;
- `tests/acceptance.py` passes against the release binary, and `tests/page-test.js` passes if
  the page changed;
- new behaviour has tests, and fixed bugs have a test that failed before the fix;
- the README, the help text (`assets/help.txt`) and the example configuration describe the
  behaviour as it is after the change;
- user-visible changes are listed in [CHANGELOG.md](CHANGELOG.md);
- the client wrappers keep their first lines (`#!/usr/bin/env bash` and `# wireroost.sh`, and
  the byte order mark with `# wireroost.ps1`), which the setup command checks, and their
  license headers, and so do the files of the MCP bridge;
- no secrets, tokens, personal names or private host names are added to code, tests or
  documentation; examples use neutral names such as `alice`, `win/builder` and `roost.local`.

## Commit messages

Write commit messages in English, in the imperative mood, and say what the change does and why.
