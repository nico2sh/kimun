# 0066. The agent connector reports the server's state and never changes the machine

Date: 2026-11-26

## Status

Accepted. It builds on two earlier decisions. ADR 0059 says that the app updates only a server that the install script put there. ADR 0065 makes the answer a bounded tool loop over pushed data.

## Context

The agent connector is the MCP server and the skills (see `CONTEXT.md`). It works without a Kimün server. A server with an embedder adds `semantic_search`, and it needs no LLM key. So the server is a soft dependency: the connector is useful without it and better with it.

Three situations follow. No server is installed. A server is installed but not running. A server is set up and answers. In the first two, an agent can see that `semantic_search` is not available. A user then expects one of two things: that the connector fixes it, or that it says how to fix it.

Several facts limit the choice. An agent app starts the MCP process, and a model decides when its tools run. The install script writes a marker, `server-install.toml`, that proves the script installed the server on this machine. Only the apps change the service, and only on a user's click (ADR 0059). The CLI has no command to set the server address, and the skills are not in the install scripts. A user who has only the binary cannot follow the documented `cp -r skills/...` step.

## Decision

**The connector reports the server's state and the exact next step. It never starts, installs or changes anything on the machine.**

- A new state, Stopped, covers a server that a marker shows as installed here, with the configured address pointing at this machine, that does not answer. `vault_info` and `semantic_search` report the state with a hint that names the next step: the install line, `kimun server use <url>`, or the start command for the system. Every hint says that the agent must tell the user and must not run the command.
- Once per session, the agent mentions the server in one sentence, and only when the question gains from it. It never delays or changes the answer.
- A user can act with four small CLI pieces: `kimun server use <url> [--token]`, `kimun server use --off`, `kimun server status`, and `kimun mcp --print-config`. After a change of the address, the agent app restarts the MCP server. The MCP process reads the address once at start.
- Skills install with the standard tool, `npx skills add nico2sh/kimun`, and update with `npx skills update`. A plain `kimun skill install` is the fallback for users without Node. It writes the two skills built into the binary, refuses to overwrite an existing folder, and never writes through a symlink.

## Considered options

- **Start the server from the MCP process.** Rejected. A tool call changes the user's machine, and a model decides when it runs. A start also looks like a read. ADR 0059 already draws the line: when the user clicks, the app controls the service.
- **Probe the default address and use a server that nobody configured.** Rejected. The sync sends the text of the notes to a service that the user never chose, and the apps do not know it.
- **Our own installer for skills, with a marker in each folder, a record of installs, a status command, a check at MCP start-up, and a refresh after `kimun update`.** Rejected after the research. The Skills CLI does the install, the update and the check for dozens of agent apps. Homebrew and Cargo users never run `kimun update`, so the refresh misses them. Only the plain fallback stays.
- **Skills as stubs that read the method from the binary at use time.** Rejected. Each use costs a shell call, an app that cannot run commands gets no method, and all the measured results are for the full-text skill.
- **Document the file edit only, with no `server` commands.** Rejected. The path has a way in (an edit) and no way out except another edit, and the hints could not give one exact command.

## Consequences

- A user with a stopped server runs the start command themselves. This is one extra step by design.
- The skill comes from the repository and tracks `main`, while the binary comes from a release. The skill can be ahead of the binary. The skill carries one line for that case: if `vault_info` or `semantic_search` does not exist, tell the user to update Kimün and use `search_notes` meanwhile.
- The `kimun server use` command saves the address even when the server does not answer. A user can set the address before starting the server.
- The new file work, such as the home folder rules for Windows and Unix and the writes of the fallback, lives in `kimun_core::system` (ADR 0044). The embedded skill text lives inside the `tui` crate, and a CI check keeps it equal to the `skills/` folder.
- Windows has no install script. The hint there points to the Docker and WSL2 instructions.
- Only the Linux and macOS install-script cases can be told apart as Stopped. A Docker, Cargo or remote server that does not answer is reported as unreachable.

## Amendment, 2026-12-03: the server is removed

The Kimün server was removed (design/adr/0071). The server state, the `semantic_search` hint, `vault_info` server fields and `kimun server use` and `kimun server status` are gone. Two parts still hold. The connector never starts, installs or changes anything on the machine. Skills install with `npx skills add nico2sh/kimun`, and `kimun skill install` is the fallback. `kimun mcp --print-config` also stays.
