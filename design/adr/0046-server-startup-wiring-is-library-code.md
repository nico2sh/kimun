# 0046. Server startup wiring is library code; the binary is the restart loop

Date: 2026-09-09

## Status

Superseded by design/adr/0071. It was: Accepted

## Context

`server/src/bin/kimun-server.rs` held the whole of startup: the 180-line
config → pipeline build (three embedder arms, two store arms, the LLM key
gate, the fingerprint, the reranker attach), the route table, the one place
the bearer middleware is applied, and `/health` — the probe the client keys
every capability decision on (`tui/src/server_client`). A binary is not
importable, so none of it had a test: the web UI module tests twelve routes
and `/health` was the one with none, and the key gate's four-way fallback
was verified by running the server.

ADR-0028 already gave the binary a shape — the in-process restart loop —
but the loop body had grown to carry everything else too.

## Decision

1. **`kimun_server::startup` owns the wiring** between "config loaded" and
   "listener bound": `build(&RagConfig) -> Parts` (the pipeline, or why
   there is none), `router(Arc<AppState>) -> Router` (`/health` open, `/api`
   behind the bearer, the web UI merged), `health_handler`, and
   `spawn_job_sweep`. `AppState::from_parts` turns a build into state.
2. **`build` never fails.** `Parts` is the three-way answer the rest of the
   server already speaks: `rag: Some` (configured), `rag: None` with no
   error (*unconfigured*, ADR-0024), `rag: None` with `startup_error`
   (*degraded*). The bin's "absorb the error and come up degraded" is now
   the module's contract, not the caller's courtesy.
3. **The embedder factory is the test seam.** The embedder is the one part
   that must reach the network or download a model to come up, so
   `build_with(config, make_embedder)` takes the factory and `build` passes
   the real one: tests pass a factory yielding the crate's fake embedder
   (or an error, for the degraded arm) plus an embedded SQLite store in a
   temp dir, and drive the whole of `build` — store, key gate, reranker,
   fingerprint, the `Parts` wrapping — for real. The LLM key gate reads the
   environment through a closure for the same reason.
4. **The binary is the restart loop of ADR-0028 and nothing else:** CLI,
   tracing init, and per iteration — load the config, `startup::build`,
   state, bind, serve, drain.

## Considered options

- **Keep the wiring in the bin; test it by spawning the binary.** Rejected:
  every test would bind a port and download a model, and the key gate's
  branches are unreachable without a matching environment.
- **Move `main` itself into the library, as the TUI did (ADR-0045).**
  Rejected for now: the loop is the process-lifetime part (signals,
  listener, tracing init) and gains nothing from the move; the TUI's case
  was a double-compiled tree, which the server never had.
- **A `Parts` that can fail (`Result<Option<…>>`) as the old function did.**
  Rejected: three states encoded as `Ok(Some)`, `Ok(None)`, `Err` put the
  degraded rule in the caller; a struct with the two error fields names the
  states and is what `AppState` stores anyway.

## Consequences

- `/health`'s JSON is pinned by a table test per server state (unconfigured,
  degraded, semantic-only, full), so a change to the probe the client depends
  on fails a test before it fails the client.
- The bearer gate has a router test: `/api` rejects without or with a wrong
  token, `/health` and the web UI stay open.
- `startup::build` with a reachable-embedder config still needs the network
  or a model; every arm is tested through `build_with`. A test config must
  set `[reranker] enabled = false` — the default reranker downloads a model.
- The "API is OPEN to the network" warning moved with the bearer gate into
  `router`, keyed on `ServerConfig::binds_loopback` (a loopback IP, bracketed
  or not, or `localhost`) instead of two string compares that flagged `::1`
  as open.
- The web UI's per-page re-derivation of unconfigured / semantic-only from
  the raw `rag` field is unchanged; one capability answer on `AppState`
  is a separate decision.

## Amendment, 2026-12-03: superseded

The Kimün server crate was removed, and its startup wiring with it. Nothing replaces it.
