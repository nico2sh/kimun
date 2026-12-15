# 0092. Core runs on any executor

Date: 2026-12-14

## Status

Accepted on 2026-12-14. This is candidate 6 of the architecture review of 2026-12-14 on the split between core and the frontends. Plan: `design/plans/2026-12-14-core-without-tokio-plan.md`.

## Context

The goal of core is a standalone library. An nvim plugin, a web app or any other program can build a note vault on it. Core gives an async API with 136 public async functions. No tokio type appears in a public signature. But core needs a running tokio runtime at call time. If a caller uses another executor, the first call panics with "there is no reactor running".

An executor is the code that runs async functions. Tokio is one executor. gpui, smol and `futures::executor::block_on` are others.

Core needs tokio for five reasons:

1. The index uses sqlx with the `runtime-tokio` feature. Every query runs on tokio. The sqlx backend for async-std cannot replace it, because the async-std project is discontinued.
2. The `nfs` and `system` modules use `tokio::fs` in about 50 places.
3. Six places use `tokio::task::spawn_blocking` for blocking work, for example the vault walk and the atomic replace.
4. The per-note locks, the pinned-notes locks and the vault id use `tokio::sync::Mutex` and `tokio::sync::OnceCell`.
5. `browse_vault_stream` calls `tokio::spawn`.

The GUI works around this. It starts a tokio runtime next to gpui's own executor and runs every core call there. Each new app on core must do the same.

sqlx is also part of the public API. `DBError::DBError` wraps `sqlx::Error`, and `VaultError` has a `From<sqlx::Error>`. A caller that matches on the inner error depends on the sqlx version that core uses.

The index runs in SQLite's default rollback journal mode. sqlx does not set the journal mode, so the index has never used WAL. `core/src/system/mod.rs` records why WAL stays off: its locking on Windows is a known trap, and an open Windows bug already keeps a handle on a closed index.

## Decision

1. Core has no normal dependency on tokio or sqlx. Tokio stays as a dev-dependency, so the core tests keep `#[tokio::test]`. A dev-dependency does not reach an app that uses core.
2. The API stays async. Every public async function keeps its signature, and callers keep their `.await`. Any executor can run the futures.
3. The work happens in two steps. Each step is a commit point and ships on its own.
   - Step one replaces sqlx with rusqlite, a synchronous SQLite library. Tokio stays in this step.
   - Step two removes tokio.
4. The index owns a connection pool with one writer connection and four reader connections. The total stays at five, as today. The size is fixed and is not a setting.
5. The writer is behind a lock in core, so writes from one process queue in Rust and do not compete inside SQLite. Each write transaction starts with `BEGIN IMMEDIATE`, which takes the write lock at the start. sqlx started transactions as deferred. Another write can commit after a deferred transaction reads and before it writes. In that case, the deferred transaction fails at once with `SQLITE_BUSY`.
6. Each reader connection opens with the `query_only` pragma, so a read cannot write.
7. Every connection gets the settings that sqlx set before: `foreign_keys = ON`, a busy timeout of 5 seconds and a cache of 100 prepared statements. A caller waits up to 30 seconds for a free connection, as with the sqlx pool. The busy timeout stays because two processes can still open one index, and the lock in rule 5 covers one process only.
8. The index stays in rollback journal mode, and core now sets `journal_mode = DELETE` explicitly. WAL can be a later change of its own, tested on Windows.
9. Closing the index waits until every borrowed connection comes back, and then closes all five. After `close` returns, the index file is free, as with the sqlx pool. A call after the close gives `DBError::DBConnectionClosed`.
10. `DBError::DBError(sqlx::Error)` becomes `DBError::Sqlite`. It keeps the SQLite error as its source and the message "Database Error: {0}". The conversion from the rusqlite error is private to core, so no SQLite library type appears in the public API.
11. Step one uses rusqlite 0.32. It builds on `libsqlite3-sys` 0.30.1, the crate that sqlx uses today. So the SQLite C library does not change in the swap. A later rusqlite upgrade is a change of its own.
12. In step two, blocking work runs on the thread pool of the `blocking` crate. That crate works under any executor. One crate-private helper wraps it and turns a panic in the blocking work into `VaultError::TaskJoin`, as `spawn_blocking` did.
13. In step two, the locks and the vault id move to the `async-lock` crate. It has the same owned guard and `OnceCell` types.
14. In step two, `browse_vault_stream` starts its walk on a thread of the blocking pool and runs it to the end there. A stream that the caller drops early still finishes the sync, as today.
15. A CI check looks at the normal dependencies of core. If tokio or sqlx appears there, the check fails.
16. The TUI and the GUI keep their own tokio runtimes. They use tokio for other work, for example the nvim connection and remote images. They no longer need tokio for core.

## Considered options

- Core starts a private tokio runtime on a background thread and runs its futures there. Rejected: callers no longer need a runtime, but tokio and sqlx stay in every build of core. The problem is hidden, not removed.
- Core becomes synchronous. Rejected: every call site in the TUI and the GUI changes, and each must move the call to a background task. The streaming browse is lost.
- Keep sqlx and use its async-std backend. Rejected: the async-std project is discontinued.
- A general pool from `r2d2` and `r2d2_sqlite`. Rejected: any of its connections can start a write, so two writes of one process can compete inside SQLite.
- One connection behind a lock. Rejected: a long sync pass blocks every search until it ends.
- Switch to WAL in the same change. Rejected: WAL changes how the index locks on Windows, where an open bug already exists. The swap must not change locking.
- Wrap `rusqlite::Error` in the public error. Rejected: every rusqlite upgrade then becomes a breaking release of core.
- Let the browse stream drive the walk itself, with no thread. Rejected: a dropped stream stops the sync halfway, and search then misses notes until the next sync.

## Consequences

- `CONTEXT.md` defines the Index pool, and the NoteIndex entry names rusqlite and the pool instead of sqlx.
- An app on any executor can use core with no extra runtime.
- Two writes of one process no longer compete inside SQLite, and the deferred-upgrade failure is gone.
- Readers wait for a commit for a short time, because rollback mode needs an exclusive lock at commit. This is the same as today.
- Core 0.13 changes `DBError`. A caller that matches `DBError::DBError` must change to `DBError::Sqlite`. Core 0.13 is already a breaking release.
- A panic in blocking work still becomes `VaultError::TaskJoin`, not a crash of the caller.
- Core keeps about 150 to 250 lines of pool code that a library gave before, with its own tests.
- The core build no longer compiles tokio's full feature set or sqlx. The SQLite C library is still compiled from source, as before.

## Amendment, 2026-12-14: exits during a write, and panic errors

The build of the plan showed two facts that the decision above does not record.

When a tokio runtime shut down, it waited for its blocking work, so a file write that had started always finished. The threads of the `blocking` crate end with the process. If the app exits during a write, the write can stop halfway. The TUI and the GUI save the open note before they exit. That save takes the per-note lock, so it also waits for an autosave that is still running. An app on core that exits during a save must wait for that save itself.

A panic in blocking work does not always become `VaultError::TaskJoin`. A panic in work that `run_blocking` runs becomes `TaskJoin`. A panic in file work becomes an `io::Error`, as with `tokio::fs`. A panic in the index becomes `DBError::Other` with the text "index task failed". All three are internal errors with no message for the user.
