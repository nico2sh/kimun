# Core runs on any executor: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: an app on any executor can use `kimun_core` with no tokio runtime. Core has no normal dependency on tokio or sqlx.

Architecture: step one (Tasks 1 and 2) replaces sqlx with rusqlite behind a crate-private Index pool, while tokio still runs the blocking calls. Step two (Tasks 3 and 4) moves the blocking calls to the `blocking` crate, moves the locks to `async-lock`, and makes tokio a dev-dependency. The public async API keeps its signatures. Only `DBError` changes.

Tech stack: Rust 2021 workspace (`core`, `tui`, `gui`). New in core: `rusqlite` 0.32 with `bundled`, `blocking` 1.x, `async-lock` 3.x, `futures-executor` 0.3. The last three are already in `Cargo.lock`. Removed from core: `sqlx`, and `tokio` as a normal dependency.

Spec: `design/adr/0092-core-runs-on-any-executor.md`. Read it with this plan. The terms NoteIndex, Index pool, Index file and NoteLocks are in `CONTEXT.md`.

## Global constraints

- Every public async function of core keeps its signature. The TUI and the GUI do not change, except where they name `DBError::DBError`.
- rusqlite is 0.32, so that `libsqlite3-sys` stays at 0.30.1 with the `bundled` feature. Do not upgrade it in this plan.
- The Index pool has one writer and four readers. The size is a constant, not a setting.
- Every connection sets `journal_mode = DELETE`, `foreign_keys = ON`, a busy timeout of 5 seconds and a prepared-statement cache of 100. Readers also set `query_only = ON`.
- A caller waits up to 30 seconds for a free connection.
- Each write transaction starts with `BEGIN IMMEDIATE` (`TransactionBehavior::Immediate`).
- The schema and the schema version string do not change. An index file from the sqlx build opens with no rebuild.
- No rusqlite, sqlx or tokio type appears in a public signature of core. The conversion from `rusqlite::Error` is crate-private.
- All `std::fs` calls in core stay in `nfs` or `system` (CLAUDE.md). The index file stays an `IndexFile`.
- The owner commits. Each task ends at a commit point: stop there, report the result, and give the suggested message. Task 2 and Task 4 are the two step boundaries.
- Run tests as `rtk proxy cargo test …` and clippy as `rtk proxy cargo clippy …`, and read the summary line. TUI tests run with `-p kimun-notes --lib`. GUI tests run with `-p kimun-gui --bin kimun-gui`, never `--lib`.

## Review focus

1. On Windows, a rename or delete of a workspace closes the index and then moves the file. If a reader is still borrowed, the close must wait for it, or the move fails. Task 1 pins this with `close_waits_for_a_borrowed_reader`.
2. A sync pass and a save that write the index at the same moment both land, and neither gets `SQLITE_BUSY`. Task 2 pins this with `a_sync_and_a_save_at_once_both_land`.
3. An index file that the sqlx build wrote opens with no rebuild. Task 2 pins this with `an_index_from_before_the_swap_opens_without_a_heal`, which writes the file with plain rusqlite in the shape that sqlx left.
4. A panic in blocking work, for example in the vault walker, gives `VaultError::TaskJoin` and does not crash the app. Task 3 pins this with `a_panic_in_blocking_work_becomes_task_join`.
5. The person closes the sidebar, and the app drops the browse stream after the first row. The sync must still finish, and search must find every note. Task 4 pins this with `a_dropped_browse_stream_still_syncs_the_index`.

---

### Task 1: the Index pool

Files:
- Create: `core/src/index/pool.rs`, registered in `core/src/index/mod.rs`
- Modify: `core/Cargo.toml` (add `rusqlite = { version = "0.32", features = ["bundled"] }`, and keep sqlx until Task 2)
- Modify: `core/src/error.rs` (`DBError::Sqlite`, `DBError::sqlite`)
- Test: tests in `core/src/index/pool.rs` (`#[cfg(test)] mod tests`)

sqlx and rusqlite 0.32 share `libsqlite3-sys` 0.30.1, so both can link while Task 2 ports the index.

Interfaces:

```rust
// core/src/index/pool.rs
pub(crate) const READERS: usize = 4;
pub(crate) const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(30);

/// One writer and four query-only readers on one index file. Cheap to clone.
#[derive(Clone)]
pub(crate) struct IndexPool { /* Arc<inner> */ }

impl IndexPool {
    /// Opens the writer first (creates the file if missing), then the readers.
    /// Sets the pragmas from the Global constraints on each connection.
    pub(crate) fn open(path: &Path) -> Result<Self, DBError>;
    /// Borrows a reader on a blocking thread and runs `f` on it.
    pub(crate) async fn read<T, F>(&self, f: F) -> Result<T, DBError>
    where T: Send + 'static, F: FnOnce(&rusqlite::Connection) -> Result<T, DBError> + Send + 'static;
    /// Borrows the writer on a blocking thread, opens `BEGIN IMMEDIATE`, runs `f`,
    /// commits on `Ok` and rolls back on `Err`.
    pub(crate) async fn write<T, F>(&self, f: F) -> Result<T, DBError>
    where T: Send + 'static, F: FnOnce(&rusqlite::Transaction<'_>) -> Result<T, DBError> + Send + 'static;
    /// Waits until every borrowed connection comes back, then closes all five.
    /// Later `read`, `write` and `close` calls give `DBConnectionClosed` / return at once.
    pub(crate) async fn close(&self);
}

// core/src/error.rs, in DBError (replaces nothing yet; DBError::DBError goes in Task 2)
/// An operation on the SQLite index failed.
#[error("Database Error: {0}")]
Sqlite(#[source] Box<dyn std::error::Error + Send + Sync + 'static>),

impl DBError {
    pub(crate) fn sqlite(e: rusqlite::Error) -> Self;
}
```

Build the borrow with a `std::sync::Mutex` over the free connections and a `Condvar`, and wait with `Condvar::wait_timeout` up to `ACQUIRE_TIMEOUT`. The writer is a slot of its own with the same wait. A timeout gives `DBError::Other("no index connection was free after 30 seconds")`. In this task, `read`, `write` and `close` run their blocking part in `tokio::task::spawn_blocking`. Task 3 replaces that.

- [ ] Step 1: write the failing tests in `pool.rs`:
  - `the_pragmas_are_set_on_every_connection`: on the writer and on a reader, `PRAGMA journal_mode` is `delete`, `foreign_keys` is `1` and `busy_timeout` is `5000`. On a reader, `query_only` is `1`.
  - `a_reader_cannot_write`: an `INSERT` through `read` gives an `Err` with the `Sqlite` variant, and the table stays empty.
  - `two_writes_at_once_both_commit`: `tokio::join!` two `write` calls that each insert one row. Both are `Ok`, and the table has two rows.
  - `a_failed_write_rolls_back`: a `write` that inserts a row and then returns `Err` leaves the table empty.
  - `a_read_during_a_write_sees_the_committed_rows`: a `write` holds its transaction open on a `std::sync::Barrier` after its insert. A `read` in that time sees the old row count. After the commit, a `read` sees the new count.
  - `close_waits_for_a_borrowed_reader`: a `read` holds its reader on a barrier. `close` does not return until the barrier releases. After `close` returns, `std::fs::rename` of the file succeeds.
  - `calls_after_close_give_connection_closed`: `read` and `write` after `close` give `DBError::DBConnectionClosed`.
  - In `error.rs`: `a_sqlite_error_keeps_its_source_and_message`. The `Display` starts with `Database Error: `, and `std::error::Error::source` is `Some`.
- [ ] Step 2: run `rtk proxy cargo test -p kimun_core pool`. Expected: the tests do not compile.
- [ ] Step 3: build `IndexPool`, `DBError::Sqlite` and `DBError::sqlite` to the interface above.
- [ ] Step 4: run the tests again. Expected: they pass. Then run `rtk proxy cargo test -p kimun_core` and `rtk proxy cargo clippy -p kimun_core --all-targets -- -D warnings`. `IndexPool` has no caller yet, so allow `dead_code` on the module with a comment that Task 2 removes the allow.
- [ ] Step 5: commit point. Suggested message: `feat(core): an index pool with one writer and four readers`.

### Task 2: the index runs on the pool, and sqlx goes

Files:
- Modify: `core/src/index/mod.rs` (`NoteIndex` holds an `IndexPool`; every query and transaction moves to it)
- Modify: `core/src/index/cards.rs`, `core/src/index/implicit.rs`, `core/src/index/filters.rs`
- Modify: `core/src/index/tests.rs` (the schema seam and the 30 sqlx uses in schema tests)
- Modify: `core/src/index/file.rs` and `core/src/system/mod.rs` (doc comments that name sqlx: the close and the journal mode)
- Modify: `core/src/error.rs` (remove `DBError::DBError` and `impl From<sqlx::Error> for VaultError`)
- Modify: `core/Cargo.toml` (remove `sqlx`)
- Modify: any TUI or GUI code that names `DBError::DBError`. This plan found none.
- Modify: `core/README.md` (one line: the index uses SQLite through rusqlite, and no SQLite type is in the API)

Interfaces:
- Consumes: `IndexPool`, `DBError::sqlite` from Task 1.
- Produces: `NoteIndex` with its crate-private methods unchanged in name and signature. `NoteIndex::open_with` stays `async`. It calls `IndexPool::open` on a blocking thread. The test seam `fn pool(&self) -> &IndexPool` replaces the one that gives `&SqlitePool`.

Porting rules:
- A function that took `&SqlitePool` or `&mut Transaction<'_, Sqlite>` takes `&rusqlite::Connection` or `&rusqlite::Transaction<'_>` and becomes synchronous. The `NoteIndex` method wraps it in one `self.pool.read(...)` or `self.pool.write(...)` call. Values that the closure needs move into it, so they must be owned.
- Every `self.pool.begin()` becomes one `write` call. A method that did several queries in one transaction keeps them in one `write` closure.
- `save_note` ran its statements on the pool with no transaction. It now runs them in one `write`.
- Keep each SQL string as it is. Change only the binding: `?` placeholders stay, `.bind(x)` becomes a `params![...]` or `params_from_iter` entry.
- Use `prepare_cached` for a SQL string that does not change between calls.
- `close` calls `IndexPool::close`.

- [ ] Step 1: write the failing tests in `core/src/index/tests.rs`:
  - `a_sync_and_a_save_at_once_both_land`: `tokio::join!` an `apply` of an `IndexDiff` with 200 notes and 20 `save_note` calls for other notes. Every call is `Ok`, and `get_all_notes` has all 220 notes.
  - `an_index_from_before_the_swap_opens_without_a_heal`: open a fresh index, fill it, close it, then reopen it. The reopened index has `healed` false and gives the same notes. Then open the file with a plain `rusqlite::Connection`. `PRAGMA journal_mode` must be `delete`, and the version row must be the current schema version.
- [ ] Step 2: run `rtk proxy cargo test -p kimun_core index::`. Expected: the new tests fail or do not compile, and the rest pass on sqlx.
- [ ] Step 3: port the index to the pool by the rules above. Remove `DBError::DBError`, the `From<sqlx::Error>` impls and the `sqlx` dependency. Fix the doc comments that name sqlx so that they describe the pool. In `core/src/system/mod.rs`, keep the record of the Windows dead ends, and say that the second dead end was read from sqlx before the swap.
- [ ] Step 4: run `rtk proxy cargo test -p kimun_core`. Expected: every test passes, the two new ones included. Then run these commands:
  - `rtk proxy cargo test --workspace`
  - `rtk proxy cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo doc --no-deps -p kimun_core`
  - `cargo tree -p kimun_core -e normal | grep -c sqlx`, which must print `0`
  - `rtk proxy cargo check --profile bench --workspace --all-targets`
- [ ] Step 5: commit point. Suggested message: `feat(core)!: the index uses rusqlite on its own pool`. This is the end of step one.

### Task 3: blocking work runs on the `blocking` pool

Files:
- Create: `core/src/blocking_work.rs` (crate-private), registered in `core/src/lib.rs`
- Modify: `core/Cargo.toml` (add `blocking = "1"`)
- Modify: `core/src/index/pool.rs` (`read`, `write` and `close` use the helper)
- Modify: `core/src/nfs/mod.rs`, `core/src/nfs/backup.rs`, `core/src/nfs/cards.rs`, `core/src/nfs/pinned_notes.rs`, `core/src/nfs/retrieval_settings.rs`, `core/src/nfs/saved_searches.rs`, `core/src/nfs/synonyms.rs`, `core/src/nfs/undo.rs`, `core/src/nfs/vault_id.rs`, `core/src/nfs/wiki_declaration.rs`, `core/src/system/mod.rs`, `core/src/sync/mod.rs`, `core/src/lib.rs` (every non-test `tokio::fs` and `tokio::task::spawn_blocking`)

Interfaces:

```rust
// core/src/blocking_work.rs
/// Runs `f` on the `blocking` crate's thread pool. A panic in `f` gives
/// `VaultError::TaskJoin` with `what` and the panic message, as a failed
/// `spawn_blocking` join did.
pub(crate) async fn run_blocking<T, F>(what: &'static str, f: F) -> Result<T, VaultError>
where T: Send + 'static, F: FnOnce() -> T + Send + 'static;
```

`IndexPool` needs the same panic rule with `DBError`. Make the helper generic over the error, or add a twin `run_blocking_db` that maps a panic to `DBError::Other`. Use `std::panic::catch_unwind` with `AssertUnwindSafe` inside the closure that `blocking::unblock` runs.

Porting rules:
- A `tokio::fs::x(..).await` becomes `run_blocking("…", move || std::fs::x(..)).await`, with the `io::Result` flattened into the existing error. If one function makes several calls in a row, put them in one closure. An example is the `create_dir_all` and the `write` of one save.
- Reads with `AsyncReadExt` become `std::io::Read` on a `std::fs::File` inside the closure. Keep the byte limits that the async code had.
- `tokio::task::spawn_blocking(f).await` becomes `run_blocking("…", f).await`. Keep each existing `TaskJoin` message text.
- Tests keep `tokio::fs` and `#[tokio::test]`. Do not port test code.
- Do not add `std::fs` outside `nfs` and `system`. `blocking_work.rs` does no file work.

- [ ] Step 1: write the failing tests in `blocking_work.rs`:
  - `run_blocking_gives_the_closure_result`: the result of a closure that returns `7` is `Ok(7)`.
  - `a_panic_in_blocking_work_becomes_task_join`: a closure that panics with "walker broke" gives `Err(VaultError::TaskJoin(m))`, and `m` contains `what` and "walker broke".
  - `run_blocking_works_without_a_tokio_runtime`: run the first test's call with `futures_executor::block_on` in a plain `#[test]`. Add `futures-executor = "0.3"` to `[dev-dependencies]` for this.
- [ ] Step 2: run `rtk proxy cargo test -p kimun_core blocking_work`. Expected: the tests do not compile.
- [ ] Step 3: build `run_blocking`, then port the files above by the rules.
- [ ] Step 4: run the tests again. Expected: they pass. Then run `grep -rn "tokio::fs\|spawn_blocking" core/src --include='*.rs'` and make sure that every hit is in test code. Then run `rtk proxy cargo test -p kimun_core`, the workspace clippy and `python3 .github/scripts/check-host-fs.py`.
- [ ] Step 5: commit point. Suggested message: `refactor(core): blocking work runs on the blocking crate's pool`.

### Task 4: locks, the browse stream, and tokio as a dev-dependency

Files:
- Modify: `core/Cargo.toml` (add `async-lock = "3"` and `futures-executor = "0.3"` to `[dependencies]`, and move `tokio` to `[dev-dependencies]`)
- Modify: `core/src/note_locks.rs`, `core/src/nfs/pinned_notes.rs`, `core/src/vault_wiki_moves.rs`, `core/src/lib.rs` (locks and the vault id)
- Modify: `core/src/vault_browse.rs` (`browse_vault_stream`)
- Modify: `core/src/lib.rs` (the crate doc example), `core/README.md` (one short paragraph: any executor runs core)
- Create: `.github/scripts/check-core-deps.sh`, and add a step that runs it to `.github/workflows/check.yml`, next to the `check-host-fs.py` step
- Create: `core/tests/no_runtime.rs`

Interfaces:
- Consumes: `run_blocking` from Task 3.
- `NoteLocks` gives `async_lock::MutexGuardArc<()>` where it gave `tokio::sync::OwnedMutexGuard<()>`, through `Mutex::lock_arc`. `NoteVault::lock_note` and the `NoteGuards` alias follow. The lock order and the lock keys do not change.
- The vault id cell is `Arc<async_lock::OnceCell<VaultId>>`. `get_or_try_init` keeps its use.
- `browse_vault_stream` keeps its signature. Inside the deferred `stream::once`, start the walk with `blocking::unblock(move || futures_executor::block_on(vault.browse_into(options, sender)))`.
- Keep the `catch_unwind` rule from Task 3. A panic still gives `TaskJoin("vault browse: …")`.
- A dropped stream must not cancel the `unblock` task. Send the outcome through a `futures_channel::oneshot`, and detach the task with `Task::detach`.

`check-core-deps.sh` runs `cargo tree -p kimun_core -e normal --prefix none`. If a line starts with `tokio ` or `sqlx`, the script prints those lines and fails.

- [ ] Step 1: write the failing tests:
  - In `core/tests/no_runtime.rs`, a plain `#[test]` with no tokio: `a_vault_works_without_a_tokio_runtime`. With `futures_executor::block_on`, open a workspace in a temp folder, create a note, save it with `save_note_checked`, run `search_notes` for a word in it, collect `browse_vault_stream` from the root, and read the vault id. Every step is `Ok`, and the search and the browse find the note.
  - In `core/src/vault_browse.rs` tests: `a_dropped_browse_stream_still_syncs_the_index`. Write 300 notes to disk, take one row from `browse_vault_stream`, drop the stream, then poll `index_ready` up to 10 seconds. After that, `search_notes` finds the last note.
  - `bash .github/scripts/check-core-deps.sh` must fail while tokio is still a normal dependency. Record that output in the report.
- [ ] Step 2: run `rtk proxy cargo test -p kimun_core --test no_runtime`. Expected: it panics with "there is no reactor running" or a similar tokio message.
- [ ] Step 3: move the locks and the vault id to `async-lock`, rebuild the browse stream, move tokio to `[dev-dependencies]`, write the script and the CI step, and update the crate doc example to use `futures_executor::block_on`.
- [ ] Step 4: run the new tests. Expected: they pass, and `bash .github/scripts/check-core-deps.sh` passes. Then run these commands:
  - `rtk proxy cargo test --workspace`
  - `rtk proxy cargo test -p kimun-gui --bin kimun-gui`
  - `rtk proxy cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo doc --no-deps --workspace`
  - `rtk proxy cargo test -p kimun_core --features embeddings`
  - `bash .github/scripts/check-logic-layer.sh`
  - `python3 .github/scripts/check-host-fs.py`
  - `python3 .github/scripts/check-design-records.py`
- [ ] Step 5: commit point. Suggested message: `feat(core)!: core runs on any executor`. This is the end of step two.
