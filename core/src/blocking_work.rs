//! Blocking work on the `blocking` crate's thread pool.
//!
//! Core does file and SQLite work that blocks its thread. This module runs that work on a pool
//! that does not belong to an async runtime, so core's async functions work under any executor
//! (design/adr/0092, rule 12).

use std::panic::{self, AssertUnwindSafe};

use crate::error::VaultError;

/// Runs `f` on the `blocking` crate's thread pool. A panic in `f` gives
/// `VaultError::TaskJoin` with `what` and the panic message, as a failed
/// `spawn_blocking` join did.
pub(crate) async fn run_blocking<T, F>(what: &'static str, f: F) -> Result<T, VaultError>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    run_catching(f)
        .await
        .map_err(|message| VaultError::TaskJoin(format!("{what}: {message}")))
}

/// Runs filesystem work `f` on the pool. A panic in `f` becomes an `io::Error` that names `what`
/// and carries the panic message, so the caller keeps its own error type: the ones that wrap
/// `io::Error` take it with `From`.
pub(crate) async fn run_io<T, E, F>(what: &'static str, f: F) -> Result<T, E>
where
    T: Send + 'static,
    E: From<std::io::Error> + Send + 'static,
    F: FnOnce() -> Result<T, E> + Send + 'static,
{
    run_catching(f)
        .await
        .map_err(|message| E::from(std::io::Error::other(format!("{what}: {message}"))))?
}

/// Runs `f` on the pool and gives the panic message as the error when `f` panics. The caller maps
/// the message to its own error type.
pub(crate) async fn run_catching<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    blocking::unblock(move || catch_panic(f)).await
}

/// Runs `f` on this thread and gives the panic message as the error when `f` panics. For work
/// that is already on a pool thread, such as a detached walk.
pub(crate) fn catch_panic<T, F>(f: F) -> Result<T, String>
where
    F: FnOnce() -> T,
{
    panic::catch_unwind(AssertUnwindSafe(f)).map_err(|payload| panic_message(&*payload))
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn run_blocking_gives_the_closure_result() {
        let got = run_blocking("seven", || 7).await;
        assert_eq!(got.unwrap(), 7);
    }

    #[tokio::test]
    async fn a_panic_in_blocking_work_becomes_task_join() {
        let got: Result<(), _> = run_blocking("vault walker", || panic!("walker broke")).await;
        match got {
            Err(VaultError::TaskJoin(m)) => {
                assert!(m.contains("vault walker"), "{m}");
                assert!(m.contains("walker broke"), "{m}");
            }
            other => panic!("expected TaskJoin, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_panic_in_io_work_becomes_an_io_error() {
        let got: Result<(), std::io::Error> = run_io("scan", || panic!("disk broke")).await;
        let message = got.unwrap_err().to_string();
        assert!(
            message.contains("scan") && message.contains("disk broke"),
            "{message}"
        );
    }

    #[test]
    fn run_blocking_works_without_a_tokio_runtime() {
        let got = futures_executor::block_on(run_blocking("seven", || 7));
        assert_eq!(got.unwrap(), 7);
    }
}
