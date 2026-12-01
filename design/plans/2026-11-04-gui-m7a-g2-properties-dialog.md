# M7a — G2: Properties dialog (GUI) — HIGH RISK (data-shaped writes to the open note)

Spec: plans/m7/inventory.md §G2 (authoritative; also §0-§5, "User rulings", decisions 8 and 11) +
plans/m7/task-d2-report.md (exact `logic::properties` API: PropertyForm, plan_write, load/load_keys/run_write/
run_delete, messages sent, busy/refusal rules, TUI wording). Reuse: modal host (`gui/src/workspace/modal.rs`,
ONE modal slot, `ModalKind`), the G3 file-op pipeline (`gui/src/workspace/file_ops.rs`, `file_dialogs.rs`:
flush-before / refuse-on-failure, `file_task` serialisation, OpStatus pattern, AlertDialog delete), the finder/
create dialogs (`create.rs`, `picker.rs`), note lifecycle (`note.rs` session begin/finish_reload), FILES
context menu / editor context menu (G3), route performer (`route.rs`: `NoteDialog::Properties` is NOT_YET at
line ~195), footer (`status_row.rs` properties count), theme.rs (kit theme already mapped: tabs, inputs, focus
is a border not a ring), ChordLabels/chord_label.

Build what the inventory G2 section says. Clarifications / rulings:
1. `ModalKind::Properties`. Kit Dialog titled with the note name: table of key / type / value rows (virtualised
   if long; stable ElementIds from the key), buttons Add… / Edit… / Delete… / Close; keyboard: Up/Down select,
   Enter edits, A/E/D (only when the table has focus and no text input is focused), Escape: form -> list -> close.
2. Form (one dialog switching between list and form, decision 8): key Input (with known-keys suggestions from
   `load_keys`: kit Combobox or a filtered list — verify the real kit API), value Input (comma-separated for
   lists as the TUI), type Select (auto, text, number, bool, date, date-time, list — `KIND_CHOICES`), error row
   (TUI wording from the D2 report) + `Store as <kind> anyway`. Delete = kit AlertDialog `Delete "key"?`,
   danger Delete, Cancel. All validation/no-op rules come from `plan_write` (do NOT re-implement).
3. Doors: leader `n p` / palette (route `NoteDialog(Properties)`, lift the NOT_YET), footer properties count
   click (status_row.rs), editor context menu item `Properties…` (G3's menu), and the F2 file-ops menu is NOT
   changed. No open note -> "No note open".
4. WRITE SAFETY (MUST):
   a. Before opening on the open note: stop autosave, block editor input, FLUSH (G3 pipeline); if the flush fails
      or another flush/op is pending, REFUSE to open with the TUI wording ("save failed — properties not opened"
      parity; check the D2 report for exact text); restore tick/input.
   b. While a write runs: buttons show loading, Escape/backdrop/Cancel/Close wait (TUI `busy`), other file ops on
      that note wait (share G3's `file_task` serialisation / one-op-at-a-time), autosave/save wait.
   c. `NoteReloadFromDisk` is handled in `on_app_message` (NOT in the dialog entity, so closing the dialog during
      a write still reloads): `session.begin_reload`/`finish_reload` -> KeptDirty / Failed flashes as the TUI
      (editor.rs:1518-1543 equivalents), then refresh note properties/footer counts. The editor reloads CLEAN
      (buffer text has the new frontmatter, not dirty) and autosave must NOT revert it.
   d. `OverlayData::{PropertiesLoaded, PropertyWritten, PropertyKeysLoaded}` are routed to the open properties
      modal and IGNORED when the path differs or no properties modal is open (stale result).
   e. A FileOp closing modals (file_op_closes_modals) must not drop a pending reload (separate message; test it).
   f. Never write while the buffer has unsaved edits (the pre-open flush guarantees it; also guard at write time:
      if the editor became dirty after open (modal blocks input, so this should not happen) refuse and say so).
5. All FS mutation through core via `logic::properties` (GUI only reads; check-host-fs.py). No `.md`/`/`
   hardcoding. Performance: no per-frame allocation of rows beyond the visible ones; chord hints cached.

Tests (GPUI + real temp vault, current-thread runtime like file_ops_tests.rs): per inventory G2 "Tests" list —
open -> rows load; add/edit/rename/delete write the file (read back with `get_property`); unchanged edit writes
nothing (text identical); malformed frontmatter -> read-only with the message; type mismatch -> store-anyway
forces the kind; open note reloads clean after a write (not dirty, autosave does not revert); dirty buffer +
unsaved edit at open -> flushed first; flush failure refuses; closing during a write still reloads; result for
another path ignored; footer click and leader `n p` open it; count updates; Escape layering; one modal only;
TOML and YAML frontmatter both.

Report plans/m7/task-g2-report.md: every data-safety decision, caveats, ~16 step manual checklist (TOML + YAML
notes, add number/date/list, rename key, delete, editor updates in place with no unsaved flicker, edits saved
first (cat the file), malformed block read-only, keyboard-only path, light/dark).
