//! The Index pool: one writer and four query-only readers on one index file.
//!
//! The pool is crate-private. It exists so that the index can run on rusqlite, a synchronous
//! SQLite library, and still offer async calls that any executor can drive (design/adr/0092).
//!
//! Writes go through the single writer behind a lock, so two writes of one process queue in Rust
//! instead of competing inside SQLite. Each write starts with `BEGIN IMMEDIATE`, which takes the
//! write lock up front: a deferred transaction could read, lose the race to another commit, and
//! then fail at once with `SQLITE_BUSY` when it tries to write. Readers open with `query_only`, so
//! a bug in a read path cannot change the index.

use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use crate::error::DBError;

/// How many reader connections the pool holds. With the writer, the total stays at the five
/// connections the index used before the pool. A constant, not a setting (design/adr/0092, rule 4).
pub(crate) const READERS: usize = 4;

/// How long a caller waits for a free connection before giving up, as before the pool.
pub(crate) const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long SQLite itself retries a lock held by another process. The writer lock only orders
/// writes of this process, and two processes can still open one index.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// How many prepared statements each connection keeps, as before the pool.
const STATEMENT_CACHE: usize = 100;

/// One writer and four query-only readers on one index file. Cheap to clone: every clone shares
/// the same connections.
#[derive(Clone)]
pub(crate) struct IndexPool {
    inner: Arc<Inner>,
}

struct Inner {
    slots: Mutex<Slots>,
    /// Signalled each time a connection comes back, so waiting borrowers and `close` wake up.
    returned: Condvar,
}

/// The free connections and the count of the borrowed ones, guarded by one mutex so that a
/// borrow, a return and the close all see one consistent picture.
struct Slots {
    readers: Vec<Connection>,
    /// `None` while the writer is borrowed, and after the close.
    writer: Option<Connection>,
    borrowed: usize,
    closed: bool,
}

/// Which slot a borrow takes from and gives back to.
#[derive(Clone, Copy)]
enum Role {
    Reader,
    Writer,
}

impl IndexPool {
    /// Opens the writer first, so that it creates the file if it is missing, then the readers.
    /// Sets the pragmas from design/adr/0092 (rules 6 to 8) on each connection.
    pub(crate) fn open(path: &Path) -> Result<Self, DBError> {
        let writer = Connection::open(path).map_err(DBError::sqlite)?;
        configure(&writer, path)?;
        let readers = (0..READERS)
            .map(|_| open_reader(path))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            inner: Arc::new(Inner {
                slots: Mutex::new(Slots {
                    readers,
                    writer: Some(writer),
                    borrowed: 0,
                    closed: false,
                }),
                returned: Condvar::new(),
            }),
        })
    }

    /// Borrows a reader on a blocking thread and runs `f` on it.
    pub(crate) async fn read<T, F>(&self, f: F) -> Result<T, DBError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, DBError> + Send + 'static,
    {
        let inner = self.inner.clone();
        run_blocking(move || {
            let conn = inner.borrow(Role::Reader)?;
            f(&conn)
        })
        .await
    }

    /// Borrows the writer on a blocking thread, opens `BEGIN IMMEDIATE`, runs `f`, commits on
    /// `Ok` and rolls back on `Err`.
    pub(crate) async fn write<T, F>(&self, f: F) -> Result<T, DBError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> Result<T, DBError> + Send + 'static,
    {
        let inner = self.inner.clone();
        run_blocking(move || {
            let mut conn = inner.borrow(Role::Writer)?;
            end_open_transaction(&conn)?;
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(DBError::sqlite)?;
            match f(&tx) {
                Ok(value) => {
                    tx.commit().map_err(DBError::sqlite)?;
                    Ok(value)
                }
                Err(e) => {
                    // The caller's error is the one that matters, so a failed rollback is only
                    // logged. If `rollback` fails, rusqlite's `Transaction::drop` sends ROLLBACK
                    // once more. If that fails too, the writer goes back into the pool with the
                    // transaction still open, and the next borrow ends it with
                    // `end_open_transaction`.
                    if let Err(rollback) = tx.rollback() {
                        log::warn!("Index rollback failed after an error: {rollback}");
                    }
                    Err(e)
                }
            }
        })
        .await
    }

    /// Runs `VACUUM` on the writer, outside any transaction: SQLite refuses a `VACUUM` inside
    /// one, so it cannot go through [`write`](Self::write). Waits for the writer like a write.
    pub(crate) async fn vacuum(&self) -> Result<(), DBError> {
        let inner = self.inner.clone();
        run_blocking(move || {
            let conn = inner.borrow(Role::Writer)?;
            end_open_transaction(&conn)?;
            conn.execute_batch("VACUUM").map_err(DBError::sqlite)
        })
        .await
    }

    /// Waits until every borrowed connection comes back, then closes all five, so that the index
    /// file is free when this returns (a rename or a delete of it succeeds, also on Windows).
    /// Later `read` and `write` calls give `DBConnectionClosed`, and a later `close` returns at
    /// once.
    pub(crate) async fn close(&self) {
        let inner = self.inner.clone();
        let closed = run_blocking(move || {
            inner.close();
            Ok(())
        })
        .await;
        if let Err(e) = closed {
            log::error!("Closing the index failed: {e}");
        }
    }
}

/// Rolls back a transaction that an earlier write left open on the writer. That happens only
/// when a commit or a rollback failed and the rollback on drop failed too, for example after an
/// I/O error. Without this, every later `BEGIN IMMEDIATE` fails until the app restarts. If the
/// rollback fails again, this write fails, and the next one tries again.
fn end_open_transaction(conn: &Connection) -> Result<(), DBError> {
    if conn.is_autocommit() {
        return Ok(());
    }
    log::warn!("The index writer came back inside a transaction, rolling it back");
    conn.execute_batch("ROLLBACK").map_err(DBError::sqlite)
}

impl std::fmt::Debug for IndexPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IndexPool").finish_non_exhaustive()
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Slots> {
        // A panic while the lock is held cannot leave `Slots` half-updated: every change under
        // the lock is a single push, take or counter step. So a poisoned lock is safe to use.
        self.slots
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Takes a free connection of `role`, waiting up to `ACQUIRE_TIMEOUT` for one to come back.
    fn borrow(&self, role: Role) -> Result<Borrowed<'_>, DBError> {
        self.borrow_within(role, ACQUIRE_TIMEOUT)
    }

    /// Takes a free connection of `role`, waiting up to `timeout` for one to come back. A
    /// timeout gives `DBError::PoolError`.
    fn borrow_within(&self, role: Role, timeout: Duration) -> Result<Borrowed<'_>, DBError> {
        let deadline = Instant::now() + timeout;
        let mut slots = self.lock();
        loop {
            if slots.closed {
                return Err(DBError::DBConnectionClosed);
            }
            let free = match role {
                Role::Reader => slots.readers.pop(),
                Role::Writer => slots.writer.take(),
            };
            if let Some(conn) = free {
                slots.borrowed += 1;
                return Ok(Borrowed {
                    pool: self,
                    role,
                    conn: Some(conn),
                });
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(DBError::PoolError(format!(
                    "no index connection was free after {timeout:?}, because other index tasks hold every connection"
                )));
            }
            slots = self
                .returned
                .wait_timeout(slots, left)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
    }

    fn give_back(&self, role: Role, conn: Connection) {
        let mut slots = self.lock();
        match role {
            Role::Reader => slots.readers.push(conn),
            Role::Writer => slots.writer = Some(conn),
        }
        slots.borrowed -= 1;
        drop(slots);
        // Both readers and the writer wait on one condvar, and so does `close`, so wake them all;
        // each one checks for its own slot.
        self.returned.notify_all();
    }

    fn close(&self) {
        let mut slots = self.lock();
        // Mark the pool closed first, so no new borrow starts while the borrowed ones come back.
        slots.closed = true;
        while slots.borrowed > 0 {
            slots = self
                .returned
                .wait(slots)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        let readers = std::mem::take(&mut slots.readers);
        let writer = slots.writer.take();
        drop(slots);
        // Wake borrowers still waiting for a slot, so they see the close at once instead of
        // after the acquire timeout.
        self.returned.notify_all();
        for conn in readers.into_iter().chain(writer) {
            if let Err((_, e)) = conn.close() {
                log::warn!("Closing an index connection failed: {e}");
            }
        }
    }
}

/// A connection on loan from the pool. Dropping it gives the connection back, also when the
/// work on it panics, so a panic cannot shrink the pool or hang `close`.
struct Borrowed<'a> {
    pool: &'a Inner,
    role: Role,
    conn: Option<Connection>,
}

impl Deref for Borrowed<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn
            .as_ref()
            .expect("a borrowed connection is present until drop")
    }
}

impl DerefMut for Borrowed<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        self.conn
            .as_mut()
            .expect("a borrowed connection is present until drop")
    }
}

impl Drop for Borrowed<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            self.pool.give_back(self.role, conn);
        }
    }
}

/// Opens a reader on an index file that the writer already created. The reader never creates
/// the file, and `query_only` makes any write through it fail.
fn open_reader(path: &Path) -> Result<Connection, DBError> {
    let flags = OpenFlags::default() - OpenFlags::SQLITE_OPEN_CREATE;
    let conn = Connection::open_with_flags(path, flags).map_err(DBError::sqlite)?;
    configure(&conn, path)?;
    conn.pragma_update(None, "query_only", true)
        .map_err(DBError::sqlite)?;
    Ok(conn)
}

/// Applies the settings every connection shares, the ones the index used before the pool plus
/// an explicit rollback journal. WAL stays off: its locking on Windows is a known trap (design/adr/0092,
/// rule 8).
///
/// `path` only names the file in a warning.
fn configure(conn: &Connection, path: &Path) -> Result<(), DBError> {
    // `journal_mode` answers with the mode now in force as a row. SQLite can refuse the change
    // without an error (for example on an in-memory database), so read the answer. A different
    // mode still works, so it is a warning and not a failed open.
    let mode = conn
        .pragma_update_and_check(None, "journal_mode", "DELETE", |row| {
            row.get::<_, String>(0)
        })
        .map_err(DBError::sqlite)?;
    if !mode.eq_ignore_ascii_case("delete") {
        log::warn!(
            "The index at {} uses journal mode {mode}, not delete",
            path.display()
        );
    }
    conn.pragma_update(None, "foreign_keys", true)
        .map_err(DBError::sqlite)?;
    conn.busy_timeout(BUSY_TIMEOUT).map_err(DBError::sqlite)?;
    conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE);
    Ok(())
}

/// Runs blocking SQLite work off the async thread, on core's own pool. A panic in `work` gives
/// `DBError::Other` with the "index task failed" prefix. `NoteIndex::open_with` also opens the
/// pool through it.
pub(super) async fn run_blocking<T, F>(work: F) -> Result<T, DBError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, DBError> + Send + 'static,
{
    crate::blocking_work::run_catching(work)
        .await
        .map_err(|message| DBError::Other(format!("index task failed: {message}")))?
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Barrier};
    use std::time::Duration;

    use super::*;

    fn open_pool() -> (tempfile::TempDir, std::path::PathBuf, IndexPool) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.sqlite");
        let pool = IndexPool::open(&path).unwrap();
        (dir, path, pool)
    }

    async fn with_table() -> (tempfile::TempDir, std::path::PathBuf, IndexPool) {
        let (dir, path, pool) = open_pool();
        pool.write(|tx| {
            tx.execute("CREATE TABLE t (x INTEGER)", [])
                .map_err(DBError::sqlite)?;
            Ok(())
        })
        .await
        .unwrap();
        (dir, path, pool)
    }

    fn count(conn: &rusqlite::Connection) -> Result<i64, DBError> {
        conn.query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0))
            .map_err(DBError::sqlite)
    }

    fn insert(conn: &rusqlite::Connection) -> Result<(), DBError> {
        conn.execute("INSERT INTO t (x) VALUES (1)", [])
            .map_err(DBError::sqlite)?;
        Ok(())
    }

    /// Reads (journal_mode, foreign_keys, busy_timeout, query_only) from one connection.
    fn pragmas(conn: &rusqlite::Connection) -> Result<(String, i64, i64, i64), DBError> {
        let get_i = |name: &str| {
            conn.pragma_query_value(None, name, |r| r.get::<_, i64>(0))
                .map_err(DBError::sqlite)
        };
        let mode = conn
            .pragma_query_value(None, "journal_mode", |r| r.get::<_, String>(0))
            .map_err(DBError::sqlite)?;
        Ok((
            mode,
            get_i("foreign_keys")?,
            get_i("busy_timeout")?,
            get_i("query_only")?,
        ))
    }

    #[test]
    fn a_borrow_that_times_out_is_a_pool_error() {
        let (_dir, _path, pool) = open_pool();
        let _held = pool.inner.borrow(Role::Writer).unwrap();

        let result = pool
            .inner
            .borrow_within(Role::Writer, Duration::from_millis(20));
        match result {
            Err(DBError::PoolError(message)) => {
                assert!(
                    message.contains("no index connection was free"),
                    "{message}"
                )
            }
            Err(other) => panic!("expected a pool error, got {other:?}"),
            Ok(_) => panic!("expected a pool error, got a connection"),
        }
    }

    #[tokio::test]
    async fn the_pragmas_are_set_on_every_connection() {
        let (_dir, _path, pool) = open_pool();

        let writer = pool.write(|tx| pragmas(tx)).await.unwrap();
        assert_eq!(writer, ("delete".to_string(), 1, 5000, 0));

        let reader = pool.read(pragmas).await.unwrap();
        assert_eq!(reader, ("delete".to_string(), 1, 5000, 1));
    }

    #[tokio::test]
    async fn a_reader_cannot_write() {
        let (_dir, _path, pool) = with_table().await;

        let result = pool.read(insert).await;
        assert!(matches!(result, Err(DBError::Sqlite(_))), "got {result:?}");
        assert_eq!(pool.read(count).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn two_writes_at_once_both_commit() {
        let (_dir, _path, pool) = with_table().await;

        let (a, b) = tokio::join!(pool.write(|tx| insert(tx)), pool.write(|tx| insert(tx)));
        a.unwrap();
        b.unwrap();
        assert_eq!(pool.read(count).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn a_failed_write_rolls_back() {
        let (_dir, _path, pool) = with_table().await;

        let result = pool
            .write(|tx| {
                insert(tx)?;
                Err::<(), _>(DBError::Other("stop".into()))
            })
            .await;
        assert!(matches!(result, Err(DBError::Other(_))), "got {result:?}");
        assert_eq!(pool.read(count).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn a_read_during_a_write_sees_the_committed_rows() {
        let (_dir, _path, pool) = with_table().await;
        let inserted = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));

        let write = tokio::spawn({
            let pool = pool.clone();
            let (inserted, release) = (inserted.clone(), release.clone());
            async move {
                pool.write(move |tx| {
                    insert(tx)?;
                    inserted.wait();
                    release.wait();
                    Ok(())
                })
                .await
            }
        });

        let during = pool
            .read(move |conn| {
                inserted.wait();
                count(conn)
            })
            .await
            .unwrap();
        assert_eq!(during, 0);

        tokio::task::spawn_blocking(move || release.wait())
            .await
            .unwrap();
        write.await.unwrap().unwrap();
        assert_eq!(pool.read(count).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn close_waits_for_a_borrowed_reader() {
        let (_dir, path, pool) = open_pool();
        let held = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let reader_done = Arc::new(AtomicBool::new(false));

        let read = tokio::spawn({
            let pool = pool.clone();
            let (held, release, reader_done) = (held.clone(), release.clone(), reader_done.clone());
            async move {
                pool.read(move |_| {
                    held.wait();
                    release.wait();
                    reader_done.store(true, Ordering::SeqCst);
                    Ok(())
                })
                .await
            }
        });
        tokio::task::spawn_blocking(move || held.wait())
            .await
            .unwrap();

        let closing = tokio::spawn({
            let pool = pool.clone();
            async move { pool.close().await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!closing.is_finished(), "close returned with a reader out");

        tokio::task::spawn_blocking(move || release.wait())
            .await
            .unwrap();
        closing.await.unwrap();
        assert!(reader_done.load(Ordering::SeqCst));
        read.await.unwrap().unwrap();

        std::fs::rename(&path, path.with_extension("moved")).unwrap();
    }

    #[tokio::test]
    async fn a_panic_in_a_write_gives_the_writer_back() {
        let (_dir, _path, pool) = with_table().await;

        let result = pool
            .write(|_| -> Result<(), DBError> { panic!("boom in a write") })
            .await;
        assert!(
            matches!(&result, Err(DBError::Other(m)) if m.starts_with("index task failed")),
            "got {result:?}"
        );

        pool.write(|tx| insert(tx)).await.unwrap();
        assert_eq!(pool.read(count).await.unwrap(), 1);
        pool.close().await;
    }

    #[tokio::test]
    async fn a_write_ends_a_transaction_left_open_on_the_writer() {
        let (_dir, _path, pool) = with_table().await;
        {
            // Stands in for a failed commit whose rollbacks also failed.
            let conn = pool.inner.borrow(Role::Writer).unwrap();
            conn.execute_batch("BEGIN").unwrap();
            insert(&conn).unwrap();
        }

        pool.write(|tx| insert(tx)).await.unwrap();
        assert_eq!(pool.read(count).await.unwrap(), 1);
        pool.vacuum().await.unwrap();
    }

    #[tokio::test]
    async fn vacuum_runs_outside_a_write_transaction() {
        let (_dir, _path, pool) = with_table().await;
        pool.write(|tx| insert(tx)).await.unwrap();

        pool.vacuum().await.unwrap();

        assert_eq!(pool.read(count).await.unwrap(), 1);
        pool.write(|tx| insert(tx)).await.unwrap();
        assert_eq!(pool.read(count).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn calls_after_close_give_connection_closed() {
        let (_dir, _path, pool) = open_pool();
        pool.close().await;

        let read = pool.read(|_| Ok(())).await;
        assert!(
            matches!(read, Err(DBError::DBConnectionClosed)),
            "got {read:?}"
        );
        let write = pool.write(|_| Ok(())).await;
        assert!(
            matches!(write, Err(DBError::DBConnectionClosed)),
            "got {write:?}"
        );
        // A second close has nothing to wait for and returns at once.
        pool.close().await;
    }
}
