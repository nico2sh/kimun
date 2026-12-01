# Shared `SingleSlotTask<T>` for cancellable tokio handles

## Why

The branch reinvents the "single in-flight cancellable task" pattern
in at least five places, each with its own bookkeeping:

1. **`AutocompleteController::fire_query`** — aborts `self.in_flight`
   before spawning the next query, takes an `AbortHandle` snapshot.
2. **`AutocompleteController::close`** — aborts `self.in_flight`,
   clears state.
3. **`Drop for AutocompleteController`** — aborts `self.in_flight` so
   the spawned task does not outlive the controller and keep the
   `Arc<NoteVault>` alive past expected lifetime.
4. **`EditorScreen::try_save`** — `await_or_abort` polls a `JoinHandle`
   with a `tokio::time::timeout`, calls `abort()` on timeout.
5. **`EditorScreen::AutosaveCompleted`** + `spawn_autosave` — polls
   `self.autosave_task.is_finished()` to decide whether the slot can
   be respawned, with bespoke "clear the slot on completion" logic.

Each instance has had its own bug fixes during this branch:

- `7a448ada fix(autocomplete): abort in-flight query on close + drop`
- `5e28b796 fix(editor): abort the autosave handle on try_save timeout`
- `3ea5b89d fix(editor): only drop autosave_task on completion when it's finished`
- `491c637e fix(editor): mark_saved_at_revision no-ops on stale completion`

The shared footgun ("dropping a `JoinHandle` only detaches; cancel via
`AbortHandle`") gets rediscovered at every site.

## What Changes

Introduce a `SingleSlotTask<T>` type that owns the pattern in one
place:

```rust
pub struct SingleSlotTask<T> {
    handle: Option<JoinHandle<T>>,
    abort: Option<AbortHandle>,
}

impl<T: Send + 'static> SingleSlotTask<T> {
    pub fn spawn<F>(&mut self, fut: F) where F: Future<Output = T> + Send + 'static {
        if let Some(prev) = self.abort.take() { prev.abort(); }
        let handle = tokio::spawn(fut);
        self.abort = Some(handle.abort_handle());
        self.handle = Some(handle);
    }
    pub fn abort(&mut self) {
        if let Some(h) = self.abort.take() { h.abort(); }
        self.handle = None;
    }
    pub async fn await_with_timeout(&mut self, dur: Duration) -> Option<Result<T, _>> { … }
    pub fn is_in_flight(&self) -> bool {
        self.handle.as_ref().map(|h| !h.is_finished()).unwrap_or(false)
    }
}

impl<T> Drop for SingleSlotTask<T> {
    fn drop(&mut self) {
        if let Some(h) = self.abort.take() { h.abort(); }
    }
}
```

All five sites switch to this type. The drop-aborts-not-detaches
contract is enforced by the type itself.

## Capabilities

### Modified Capabilities

- `editor-rendering`, `autocomplete-controller`: same observable
  behavior, smaller surface area.

## Impact

- **New module**: `tui/src/util/single_slot_task.rs` (~50 lines).
- **Autocomplete controller**: `in_flight: Option<AbortHandle>` →
  `in_flight: SingleSlotTask<()>`. `close`, `Drop`, and the manual
  abort+spawn dance go away.
- **Editor screen**: `autosave_task: Option<JoinHandle<()>>` →
  `autosave_task: SingleSlotTask<AutosaveOutcome>`. `await_or_abort`
  helper subsumed by `await_with_timeout`. `is_finished()` polling →
  `is_in_flight()`.
- **Tests**: the existing autosave / autocomplete cancellation tests
  port to the new shape.

## Performance impact

None. Same `tokio::spawn` and `AbortHandle` mechanics; just centralized.
