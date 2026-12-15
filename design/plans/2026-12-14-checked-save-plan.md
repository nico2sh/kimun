# A person's save checks the note version: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: another program can change or delete a note that is open in the TUI or the GUI. In that case, the next save refuses and the person chooses what happens. Before this plan, the save overwrote the outside change with no message.

Architecture: core gets an opaque `NoteVersion` and a read that gives it. Core also gets a checked save. If the note on disk has another version, that save refuses. `NoteSession` keeps the version of the open note and uses the checked save for every save. A refusal pauses autosave for that note and goes to the app as a typed conflict. The TUI shows the choice in a dialog, and the GUI shows it in a modal.

Tech stack: Rust 2021 workspace (`core`, `tui`, `gui`), tokio, xxhash (already in core).

Spec: `design/adr/0091-a-persons-save-checks-the-note-version.md`. Read it with this plan. The terms Note version, Overwrite and Workspace are in `CONTEXT.md`.

## Global constraints

- The existing core methods do not change: `get_note_text`, `load_note`, `save_note` and `create_note_avoiding_conflicts` keep their signatures and their behavior.
- The version is the hash of the bytes on disk, from `nfs::hash_text`. For a CRLF note, the version from a read equals the hash that the index stores for that note.
- Core makes the check and the write under the per-note lock (`NoteVault::lock_note`).
- The conflict copy path comes from `VaultPath::conflict_copy`. No frontend builds a note name or adds an extension.
- The CLI, the MCP server and Ask do not change. `tui/src/cli/commands/note_ops.rs` keeps the plain `save_note`.
- The owner commits. Each task ends at a commit point: stop there, report the result, and give the suggested message.
- Run tests as `rtk proxy cargo test …` and clippy as `rtk proxy cargo clippy …`, and read the summary line. TUI tests run with `-p kimun-notes --lib`. GUI tests run with `-p kimun-gui --bin kimun-gui`, never `--lib`.

## Review focus

1. Two checked saves from the same version run at the same time: one writes and the other refuses with `NoteChanged`. Task 1 pins this with `two_checked_saves_from_one_version_write_once`.
2. A conflict never writes. After a refusal, the file on disk holds the outside text, and the buffer holds the person's text. Task 2 pins this with `an_outside_change_refuses_the_autosave_and_keeps_both_texts`.
3. Autosave stays paused while a conflict is open: a tick, the Save chord and nvim's `:w` write nothing. Task 2 pins this with `a_conflict_pauses_every_save_until_a_choice`.
4. A refused flush stops a switch. The open note stays open with the person's text. Task 3 and Task 4 pin this for each app.
5. In the TUI, deleting the open note no longer creates it again. Task 3 pins this with `deleting_the_open_dirty_note_does_not_recreate_it`.

---

### Task 1: the checked save in core

Files:
- Create: `core/src/note_version.rs` (the type), registered in `core/src/lib.rs`
- Modify: `core/src/lib.rs` (two methods on `NoteVault`, the re-export of `NoteVersion`)
- Modify: `core/src/error.rs` (`VaultError::NoteGone`)
- Modify: `core/src/note/mod.rs` (`NoteContentData::version`)
- Modify: `core/src/nfs/vault_path.rs` (`VaultPath::conflict_copy`)
- Test: `core/src/tests/checked_save.rs` (new, add to `core/src/tests/mod.rs`)
- Modify: `core/README.md` (one short section after the section on saving notes)

Interfaces:

```rust
/// The version of a note's text: the hash of its bytes on disk.
/// Only core makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NoteVersion(u64);
impl NoteVersion {
    pub(crate) fn of_text(text: &str) -> Self; // nfs::hash_text
    pub(crate) fn from_hash(hash: u64) -> Self;
}

impl NoteVault {
    /// The raw text of `path` and its version. Missing file: as `get_note_text`.
    pub async fn load_note_versioned(&self, path: &VaultPath)
        -> Result<(String, NoteVersion), VaultError>;
    /// Under the per-note lock: reads the note, compares its version with
    /// `version`, and writes `text` only when they are equal. Gives the new version.
    /// Refuses with `NoteChanged` (other version) or `NoteGone` (no file), writing nothing.
    pub async fn save_note_checked<S: AsRef<str>>(&self, path: &VaultPath, text: S, version: NoteVersion)
        -> Result<NoteVersion, VaultError>;
}

impl NoteContentData { pub fn version(&self) -> NoteVersion; }

impl VaultPath {
    /// `todo.md` -> `todo-conflict.md`, in the same folder. For a taken name,
    /// pass the result to `create_note_avoiding_conflicts`.
    pub fn conflict_copy(&self) -> VaultPath;
}

// VaultError
/// A checked save found no note at the path: it was deleted or moved after
/// the caller read it. Nothing was written.
#[error("{path} was deleted or moved after it was read.")]
NoteGone { path: VaultPath },
```

- [ ] Step 1: write the failing tests in `core/src/tests/checked_save.rs`:
  - `a_checked_save_with_the_read_version_writes_and_gives_the_new_one`: the new version equals the version that `load_note_versioned` gives after the save.
  - `a_checked_save_after_an_outside_write_refuses_with_note_changed`: write the file with `save_note` between the read and the checked save. The disk keeps the outside text.
  - `a_checked_save_of_a_deleted_note_refuses_with_note_gone`: no file exists after the refusal.
  - `a_crlf_note_keeps_one_version_through_a_checked_save`: write a CRLF file, read it, save LF text with the check, read again. The second checked save also succeeds.
  - `the_version_of_a_plain_save_matches_the_next_read`: `NoteContentData::version` equals `load_note_versioned`'s version.
  - `two_checked_saves_from_one_version_write_once`: `tokio::join!` two checked saves with different texts. Exactly one is `Ok`, and the other is `NoteChanged`.
  - `the_conflict_copy_sits_beside_the_note`: `notes/todo.md` gives `notes/todo-conflict.md`. A second copy through `create_note_avoiding_conflicts` lands at a free numbered name in the same folder.
- [ ] Step 2: run `rtk proxy cargo test -p kimun_core checked_save`. Expected: the tests do not compile.
- [ ] Step 3: build the type, the error variant, the path rule and the two methods. `save_note_checked` takes the lock, reads with `nfs::load_note`, maps `VaultPathNotFound` to `NoteGone`, compares, and then calls `save_note_unlocked`. The new version comes from the returned `NoteContentData`, so it is the hash of the written bytes. Add `NoteGone` next to `NoteChanged` in every `match` on `VaultError` in core, for example the one near `error.rs:222`.
- [ ] Step 4: run the core tests again. Expected: they pass. Then run `rtk proxy cargo test -p kimun_core` and `rtk proxy cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] Step 5: commit point. Suggested message: `feat(core): a checked save that refuses an outside change`.

### Task 2: the session keeps the version and refuses on a conflict

Files:
- Modify: `tui/src/logic/session/mod.rs`
- Modify: `tui/src/logic/message.rs` (`AppMessage::AutosaveCompleted` carries the conflict)
- Test: `tui/src/logic/session/tests.rs`

Interfaces:

```rust
/// Why a checked save refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveConflict { Changed, Gone }

/// The person's answer to a conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice { Reload, Overwrite, KeepBoth, SaveAgain, Discard }

// NoteSession gains:
//   version: Option<NoteVersion>   // the version of the open note
//   conflict: Option<SaveConflict> // set by a refused save, cleared by a choice
pub fn conflict(&self) -> Option<SaveConflict>;
pub fn begin_resolve(&mut self, choice: ConflictChoice, buf: &dyn NoteBuffer) -> Option<ResolveRequest>;
impl ResolveRequest { pub async fn run(self) -> Resolved; }   // Send + 'static
pub fn finish_resolve(&mut self, done: Resolved, buf: &mut dyn NoteBuffer) -> ResolveOutcome;

pub enum ResolveOutcome {
    Reloaded,                     // Reload, and Keep both after its copy
    Overwritten,
    KeptBoth { copy: VaultPath }, // the host names the copy to the person
    Discarded { parent: VaultPath },
    Failed(String),               // conflict stays open
}
// SaveOutcome gains Conflict(SaveConflict). SaveCompleted gains conflict: Option<SaveConflict>.
```

Behavior:
- `ReadRequest` uses `load_note_versioned`, and `NoteRead` carries the version. `finish_open`, `finish_rename` and `finish_reload` store it. A failed open clears the version and any conflict.
- `SaveRequest` and `FlushRequest` carry the version and call `save_note_checked`. A save that writes gives the new version, and `on_autosave_completed` and `apply_flush` store it for the open path.
- A save that refuses sets `conflict` and keeps the buffer dirty. While `conflict` is set, `prepare_save` gives `None`, and a flush writes nothing and gives `SaveOutcome::Conflict`.
- Reload reads with the version, then calls `set_text` and `mark_saved`. Overwrite calls the plain `save_note` with the buffer text and stores `NoteContentData::version`. Keep both calls `create_note_avoiding_conflicts(path.conflict_copy(), text)` and then reloads. Save again calls the plain `save_note` at the old path. Discard calls `close_note` and gives the parent folder.
- Each choice except a failure clears `conflict` and restarts the autosave tick.
- `begin_reload` with a dirty buffer still gives `KeptDirty`. Task 3 and Task 4 change what the apps do with it.
- `on_removed` no longer flushes. It stops the tick, aborts the background save and discards the buffer, as the GUI already does on a removal. Task 3 moves the TUI flush in front of the operation.
- Replace "There is no disk-conflict detection" in the module doc with a short account of the check. Remove the "Flush after delete/move" hazard, which no longer exists.

- [ ] Step 1: write the failing tests. Change the disk with `vault.save_note` or remove the file, as the existing tests near `tests.rs:459` do.
  - `an_outside_change_refuses_the_autosave_and_keeps_both_texts`
  - `a_deleted_note_refuses_the_autosave_with_gone`
  - `a_conflict_pauses_every_save_until_a_choice`: a second `spawn_autosave` declines, and `save_now` gives `SaveOutcome::Conflict`.
  - `a_refused_flush_writes_nothing`
  - one test for each choice: `reload_takes_the_disk_text_and_its_version`, `overwrite_writes_the_buffer_and_saves_again_after`, `keep_both_writes_the_copy_and_loads_the_disk_text`, `save_again_writes_a_gone_note_at_its_old_path`, `discard_closes_the_note_without_a_save`. Each test ends with one more edit and an autosave that writes, which proves that the session holds the right version.
  - `a_save_after_a_rename_uses_the_new_version`
  - `removing_the_open_note_discards_without_a_write`: this replaces `removing_the_open_note_flushes…` near `tests.rs:507`.
  - Extend `the_run_futures_are_send_and_static` with `ResolveRequest::run`.
- [ ] Step 2: run `rtk proxy cargo test -p kimun-notes --lib session`. Expected: the new tests fail.
- [ ] Step 3: build the behavior above.
- [ ] Step 4: run `rtk proxy cargo test -p kimun-notes --lib` and `rtk proxy cargo test -p kimun-gui --bin kimun-gui`. The GUI tests must stay green, because the GUI calls the same session. Fix any GUI caller that breaks on the new enum variants with the smallest change, and leave the GUI behavior for Task 4.
- [ ] Step 5: commit point. Suggested message: `feat(session): every save checks the note version`.

### Task 3: the TUI shows the conflict

Files:
- Create: `tui/src/components/dialogs/save_conflict_dialog.rs`
- Modify: `tui/src/components/dialogs/mod.rs` (an `ActiveDialog::SaveConflict` variant and its constructor)
- Modify: `tui/src/app_screen/editor.rs`
- Test: the screen tests in `tui/src/app_screen/editor.rs`, and a render test for the dialog

Behavior:
- The dialog follows `DeleteConfirmDialog` for its frame and `ButtonRow` for the choices. For `Changed`, the title is "This note changed on disk" and the buttons are Reload, Overwrite and Keep both. For `Gone`, the title is "This note was deleted or moved" and the buttons are Save again and Discard. Esc closes the dialog and leaves the conflict open. The next save attempt opens the dialog again.
- A choice runs `begin_resolve`, `run` and `finish_resolve`. After Keep both, the footer flashes the copy's path and the sidebar refreshes. After Discard, the screen browses the parent folder. After `Failed`, the footer flashes the error and the conflict stays open.
- If `conflict` is set, the `AutosaveCompleted` handler opens the dialog. Other save errors flash in the footer, which fixes the dropped errors in `try_save` and in this handler.
- `try_save` reports a conflict. `open_path`, `open_attachment`, `on_exit` and `FileOp::ShowProperties` stop on a conflict and open the dialog. The open note stays open.
- Delete and move of the open note, or of a folder that holds it, flush first, as `ShowProperties` does. If the buffer is still dirty or a conflict is open, the operation does not run.
- The `KeptDirty` arm of `NoteReloadFromDisk` no longer flashes. It spawns an autosave at once, so the dialog opens within one save.

- [ ] Step 1: write the failing screen tests, with `screen_on_note` and `pump_until`:
  - `an_outside_change_opens_the_conflict_dialog_on_autosave`
  - `a_conflict_stops_a_switch_and_keeps_the_note_open`
  - `keep_both_names_the_copy_and_keeps_the_disk_text_open`
  - `deleting_the_open_dirty_note_does_not_recreate_it`
  - `a_property_write_under_unsaved_typing_opens_the_dialog`: this replaces the `KeptDirty` flash test near `editor.rs:2892`.
  - `a_failed_save_flashes_its_error`
- [ ] Step 2: run the tests. Expected: they fail.
- [ ] Step 3: build the dialog and the screen changes.
- [ ] Step 4: run `rtk proxy cargo test -p kimun-notes --lib`, `rtk proxy cargo clippy --workspace --all-targets -- -D warnings` and `.github/scripts/check-logic-layer.sh`.
- [ ] Step 5: commit point. Suggested message: `feat(tui): ask before a save overwrites an outside change`.

### Task 4: the GUI shows the conflict

Files:
- Modify: `gui/src/workspace/modal.rs` (a `ModalKind::SaveConflict` variant)
- Create: `gui/src/workspace/note/conflict.rs` (the modal and the choice handlers)
- Modify: `gui/src/workspace/note/save.rs`, `gui/src/workspace/note_flush.rs`, `gui/src/workspace/note/switch.rs`, `gui/src/workspace/note/close.rs`, `gui/src/workspace/file_ops.rs`, `gui/src/workspace/properties.rs`
- Test: `gui/src/workspace/note_tests.rs`

Behavior:
- The modal has the same titles and choices as the TUI dialog. Build it with `show_modal`, and use the footer of `file_dialogs.rs` for the buttons. Cancel closes the modal and leaves the conflict open.
- `autosave_completed` opens the modal for a conflict, and flashes other errors as it does now.
- `flush_failure_in` gives the conflict to its caller. Switch, close, leave, file operations and every other `begin_note_flush_in` caller stop and open the modal instead of their flash. A close with a conflict does not arm the discard. The modal's Discard does that job.
- `reloaded` with `KeptDirty` spawns an autosave instead of `flash_error(KEPT_DIRTY)`. If nothing uses the constant after that, remove it.
- The choice handlers drive `begin_resolve`, `run` on `tokio::spawn` and `finish_resolve`, as `switch.rs` drives a flush. After Keep both, the GUI flashes the copy's path. After Discard, the group shows its empty state, as `empty_group` does.

- [ ] Step 1: write the failing tests with `started_on`, `drive` and `disk`:
  - `an_outside_change_opens_the_conflict_modal`
  - `a_conflict_keeps_the_open_note_on_a_switch`
  - `each_conflict_choice_leaves_the_expected_text_on_disk`
  - `a_property_write_under_unsaved_typing_opens_the_modal`
- [ ] Step 2: run `rtk proxy cargo test -p kimun-gui --bin kimun-gui note_tests`. Expected: the tests fail. A random GUI test fails in about one of three full runs, so run a failure again before you debug it.
- [ ] Step 3: build the modal and the changes.
- [ ] Step 4: run the full GUI tests, `rtk proxy cargo test --workspace`, clippy with `-D warnings`, `cargo fmt --check`, and the scripts in `.github/workflows/check.yml`.
- [ ] Step 5: commit point. Suggested message: `feat(gui): ask before a save overwrites an outside change`.

### Task 5: documents

Files:
- Modify: `docs/content/getting-started/configuration.md` (one paragraph next to the autosave interval)
- Modify: `core/README.md` (only if Task 1 did not cover the conflict copy)

- [ ] Step 1: in the user documentation, tell the reader what the dialog means and what each choice does. Follow the simple-english rules.
- [ ] Step 2: run the Zola build and `.github/scripts/check-design-records.py`, as the workflows run them.
- [ ] Step 3: commit point. Suggested message: `docs: the save conflict dialog`.

## Hand checks for the owner

1. Open a note in the TUI and type. Change the same note in another editor, then wait 5 seconds. The dialog opens. Try each of the three choices on a fresh note.
2. Repeat check 1 with the nvim backend and `:w`.
3. Repeat check 1 in the GUI.
4. Delete an open, edited note from a shell. On the next save, the dialog offers Save again and Discard.
5. In the TUI, type in a note, then delete it from the sidebar. The note stays deleted.
6. With a conflict open, try to switch to another note. The switch stops and the dialog opens.
