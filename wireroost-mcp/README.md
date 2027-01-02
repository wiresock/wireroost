# wireroost-mcp

A local MCP server that gives agents such as Claude Code and Codex the chats of a
[WireRoost](https://github.com/wiresock/wireroost) server as tools. It is one program without
anything to install beside it, for Windows, macOS and Linux, and uses the profile that the
setup command of `wireroost add` writes for the wrappers.

```bash
wireroost-mcp --profile win/builder --check        # OK: WireRoost 0.4.0 at http://roost.local:8080
claude mcp add --transport stdio wireroost -- /path/to/wireroost-mcp --profile win/builder
```

The tools, the configuration for Codex and everything else are in
[the guide for clients](https://github.com/wiresock/wireroost/blob/main/docs/clients.md#mcp).

To build it, from the root of the repository: `cargo build --release -p wireroost-mcp`.

Copyright 2026 Vadim Smirnov. Licensed under Apache-2.0 (`LICENSE-APACHE` of the repository),
unlike the server. The licenses of the crates it is built with are in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
