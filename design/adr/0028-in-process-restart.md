# 0028. Web-UI restart is an in-process serving loop, not process exit or hot reload

Date: 2026-07-16

## Status

Superseded by design/adr/0071. It was: Accepted

## Context

Config edits from the web UI are written to the TOML file and applied at the
next start (the pipeline — embedder, vector store, LLM client — is built once
at startup and never mutated live). Operators wanted to apply saved changes
without shelling into the host to restart the service.

## Decision

`main` runs a **restart loop**: each iteration builds the whole server
(config load → pipeline → router → bind) and serves until a shutdown signal.
The web UI's `POST /restart` (same-origin-guarded, behind the web session
like every config mutation) sends on a channel held in `AppState`; axum's
graceful shutdown drains in-flight requests, the iteration returns
`Shutdown::Restart`, and the next iteration re-reads the config file and
rebinds. Ctrl-C takes the same graceful path but returns
`Shutdown::Terminate`.

Consequences of the loop shape:

- **Every setting applies**, including the bind address/port — a hot-reload
  design cannot rebind. `--default-config` runs load from the seeded file on
  restart iterations, so web edits are honored there too.
- **No supervisor dependency**: works the same under systemd, launchd,
  Docker, or a bare terminal. Supervisors still work around it (the process
  only exits on Ctrl-C/kill).
- Tracing/log-buffer initialization stays outside the loop (a second `init`
  would panic; the ring buffer deliberately survives restarts so /logs shows
  the restart itself).
- Per-iteration background tasks must not pin the old iteration's state: the
  job-sweep task holds a `Weak<AppState>` and exits when the iteration's
  state drops, otherwise every restart would leak a pipeline (embedder model
  included).
- A restart into a broken config (e.g. unbindable address) fails the next
  iteration and exits the process with the error — the price of applying
  bind-address changes. The UI warns that the server may come back on a
  different address.

## Considered options

- **Exit 0 and let the service manager restart** — simplest, but dead ends
  for anyone running `kimun-server` in a terminal, and couples the feature to
  deployment choices.
- **Hot reload behind `arc_swap`** — no downtime, but cannot apply bind
  changes, threads a swap point through every handler and the auth
  middleware, and creates "applied except…" states that are hard to explain.
- **Re-exec the binary** — POSIX-only, loses Windows.

## Amendment, 2026-12-03: superseded

The Kimün server was removed, and its web UI restart loop with it. Nothing replaces it, because the app has no server to restart.
