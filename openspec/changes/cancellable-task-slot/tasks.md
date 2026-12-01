## 1. New module `single_slot_task`

- [x] 1.1 Create `tui/src/util/single_slot_task.rs` (and `tui/src/util/mod.rs` if absent).
- [x] 1.2 Implement `SingleSlotTask<T>` per the design.md API.
- [x] 1.3 Unit tests:
    - Drop aborts the in-flight task.
    - `spawn` aborts the previous task.
    - `await_with_timeout` returns `None` on deadline expiry without consuming the handle.
    - `is_in_flight` returns false after natural completion.

## 2. Migrate `AutocompleteController`

- [x] 2.1 Replace `in_flight: Option<AbortHandle>` (actually `Option<JoinHandle<()>>`) with `in_flight: SingleSlotTask<()>`.
- [x] 2.2 `fire_query` calls `self.in_flight.spawn(async { … });` and drops the manual abort+respawn block.
- [x] 2.3 `close` calls `self.in_flight.abort()`.
- [x] 2.4 Delete the manual `Drop for AutocompleteController` — `SingleSlotTask`'s drop handles it.
- [x] 2.5 Ensure existing tests still pass (no `aborting_close_drops_in_flight_query` / `drop_aborts_in_flight_query` test by those exact names existed; the broader suite stays green).

## 3. Migrate `EditorScreen::autosave_task`

- [x] 3.1 Result routed through `AppEvent::AutosaveCompleted` channel as before. Slot keeps `T = ()` because the channel carries the result. No `AutosaveOutcome` enum needed.
- [x] 3.2 Replace `autosave_task: Option<JoinHandle<()>>` with `autosave_task: SingleSlotTask<()>`.
- [x] 3.3 Rewrite `spawn_autosave` to call `self.autosave_task.spawn(…)`.
- [x] 3.4 Replace `try_save`'s `await_or_abort` with `self.autosave_task.await_with_timeout(SAVE_TIMEOUT)`. The 5s literal extracted to a `SAVE_TIMEOUT` const used by both the in-flight await and our own `tokio::time::timeout` on `save_note`.
- [x] 3.5 Replace the `is_some_and(|h| h.is_finished())` cleanup in `AutosaveCompleted` with the slot's self-clearing on `await_with_timeout` completion — the bespoke cleanup goes away entirely.
- [x] 3.6 Full test suite passes (1484 / 18 ignored across 17 suites). `await_or_abort` free function and its two unit tests removed; coverage moved to `single_slot_task::tests`.

## 4. Audit other spawn-and-forget sites

- [x] 4.1 Grep ran. Remaining `tokio::spawn` sites:
    - `app_screen/settings.rs`, `app_screen/start.rs`, `app_screen/browse.rs`: use a different `work + ticker` overlay pattern tied to `Overlay::IndexingProgress` — not single-slot semantics.
    - `app_screen/editor.rs:173, 285, 339`: image-paste / async-save-attachment paths — true fire-and-forget, no "one at a time" need.
    No further migrations indicated by this audit.
- [x] 4.2 The "when to use" guidance is embedded in the module doc-comment of `single_slot_task.rs`: "one task at a time; aborting an old one cancels its spawned future".
