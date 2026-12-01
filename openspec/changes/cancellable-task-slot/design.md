# Design — `SingleSlotTask<T>`

## Today's five reinventions

| Site | Spawn | Cancel | Drop |
|------|-------|--------|------|
| `AutocompleteController::fire_query` | `tokio::spawn` + store `AbortHandle` | `prev.abort()` before respawn | `Drop` aborts |
| `AutocompleteController::close` | n/a | manual abort | implicit |
| `AutocompleteController::Drop` | n/a | manual abort | this IS the drop |
| `EditorScreen::try_save` | already spawned by `spawn_autosave` | `await_or_abort` w/ timeout | n/a |
| `EditorScreen::AutosaveCompleted` | n/a | `is_finished()` poll | implicit |

Each row chose a slightly different shape, with different bug history.

## The shared invariants

Every "one task at a time" slot needs:

1. **Aborting an old task before spawning a new one.** Dropping the
   `JoinHandle` just detaches.
2. **Aborting on drop.** Otherwise the spawned future outlives the
   parent's logical lifetime and can hold an `Arc` (vault, channel
   tx) longer than expected.
3. **Awaiting with a timeout, aborting if the timeout fires.**
4. **Querying "is the slot busy?" without consuming it.**
5. **Receiving the result on the parent's channel (or `await`ing
   it).** Either form must survive abort racing with completion.

These five invariants are exactly what `SingleSlotTask<T>` exposes.

## API

```rust
pub struct SingleSlotTask<T> {
    handle: Option<JoinHandle<T>>,
    abort: Option<AbortHandle>,
}

impl<T: Send + 'static> SingleSlotTask<T> {
    pub fn empty() -> Self;

    /// Aborts any in-flight task, then spawns `fut`. Returns the new
    /// task's `AbortHandle` for callers that want to cancel from
    /// elsewhere; usually ignored.
    pub fn spawn<F>(&mut self, fut: F) -> AbortHandle
    where F: Future<Output = T> + Send + 'static;

    /// Abort the in-flight task (if any) and clear the slot. No-op on
    /// an empty slot.
    pub fn abort(&mut self);

    /// `Some(result)` if the task completed within the deadline.
    /// `None` if the deadline expired (caller can decide whether to
    /// abort or keep awaiting on the next tick).
    pub async fn await_with_timeout(
        &mut self,
        dur: Duration,
    ) -> Option<Result<T, tokio::task::JoinError>>;

    /// Cheap polling check — `true` between `spawn` and the moment
    /// the task's future finishes (cancellation or normal return).
    pub fn is_in_flight(&self) -> bool;
}

impl<T> Drop for SingleSlotTask<T> {
    fn drop(&mut self) { self.abort(); }
}
```

## Behavior on aborts racing completion

`AbortHandle::abort()` is asynchronous — it schedules cancellation;
the task may still produce its result if the abort lands after the
future's last await point. This is fine: every consumer in the
codebase already routes results through `mpsc::UnboundedSender`, and
the receiver-side handler is responsible for deciding whether a
stale result is actionable (e.g. `mark_saved_at_revision` already
rejects on revision mismatch). `SingleSlotTask` does not need to
suppress late completions.

## Tests

Existing tests for autocomplete cancellation
(`tests::aborting_close_drops_in_flight_query`,
`tests::drop_aborts_in_flight_query`) port to the new shape. New
tests:

- `single_slot_task_drop_aborts_in_flight`.
- `single_slot_task_spawn_aborts_previous`.
- `single_slot_task_timeout_returns_none_keeps_handle` so callers can
  abort explicitly if they want.
