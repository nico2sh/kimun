# M6 slice D — G3: file operations in the GUI + the open note (HIGHEST RISK: data-loss shaped)

Spec: plans/m6/inventory.md §6 "G3" (authoritative) + plans/m6/task-d3-report.md (exact `logic::file_ops` API and
the TUI behaviour to mirror) + the HAZARDS in the module docs of `tui/src/logic/session/mod.rs`. Done before this:
D3 (logic), palette, leader, modal host (`gui/src/workspace/modal.rs`, one modal slot), route performer
(`gui/src/workspace/route.rs`), note lifecycle (`gui/src/workspace/note.rs`: switch/flush/autosave/guard_close),
FILES drawer (`workspace/files.rs`).

## Behaviour (rulings; all data-safety rules are MUST)
1. Entry points: (a) leader/palette `FileOperations` (chord F2 per ActionShortcuts) opens the file-ops menu for
   the OPEN note — a small kit dialog/menu with Rename (R), Move (M), Delete (D), Esc closes (TUI parity,
   file_ops_menu.rs); (b) FILES row context menu (right-click, kit PopupMenu/ContextMenu — verify the real kit
   API) with Rename… / Move… / Delete… for the row's entry (note or directory); (c) editor right-click WITHOUT a
   selection (`EditorRequest::ContextMenu`, today dropped in editor_view.rs:295) opens the same menu for the open
   note. With a selection nothing opens (the editor keeps its own behaviour). Leader/palette leaves for these ops
   become runnable (remove their NOT_YET blocks in route.rs; route blocked with NO_NOTE when no note is open for the
   chord path, FILES rows work without an open note).
2. Dialogs (kit Dialog through the modal host; extend `ModalKind` with Rename/Move/Delete/FileOps; single slot,
   Escape closes and restores focus): 
   - Rename: Input prefilled with the full filename, path shown, availability hint (Idle/Pending "Checking…"/
     Available/"Already exists"), latest-check-wins, confirm "Rename" disabled unless Available (TUI rules in the
     D3 report). Use `rename_target` (validating) not `rename_candidate`.
   - Move: filter Input + list over `list_directories` (run OFF the UI thread) + `filter_directories`; root row
     "/ (vault root)"; "(loading...)", "(no matches)"; first row auto-selected; confirm "Move here" blocked only
     when Taken; `move_target`.
   - Delete: kit AlertDialog: `Delete "name"?`, body "This cannot be undone.", danger `Delete`, `Cancel`.
   - Errors from the op stay in the dialog (error row) and the dialog stays open; success closes the modal then
     acts. Copy per design guides (object + verb).
3. DATA SAFETY around the open note (use `NoteSession::affects_open_note(from)`):
   a. BEFORE the op, if it affects the open note: stop the autosave tick, block editor input, FLUSH the buffer
      (prepare_flush/apply_flush). If the flush fails or another flush is pending: REFUSE the op, keep the dialog
      open with the error, restore the tick and input. Never run the op on top of unsaved edits. (Unlike the TUI,
      which flushes after removing.)
   b. AFTER success:
      - Rename of the open note (is_like): retarget via the session's begin_rename/finish_rename (reload clean at
        the new path, rename may rewrite self-links); keep the editor, caret reset is fine; update title/footer/
        FILES marker/counts. Rename/Move of an ANCESTOR directory of the open note: retarget to the same relative
        position under the new location (add/compute the new open path with VaultPath helpers — in core if a
        helper is missing, never by string splitting) and reload clean, OR if that is not safely doable, treat as
        "moved away" (c). State your choice in the report.
      - Delete/Move of the open note itself, or Delete of an ancestor: abort the autosave task, discard the
        buffer WITHOUT saving (the file is gone/moved), show the empty state "<name> was deleted" / "was moved",
        FILES drawer on the parent directory. A stale autosave tick must NEVER recreate the old file.
      - Otherwise: refresh the FILES listing of the parent (existing mechanism); close any modal (file ops under an
        open modal already close it via the host).
   c. Race rule: ops are serialised — while one is in flight the modal's confirm is disabled; a second op request
      is ignored.
4. All FS mutation is in core via `logic::file_ops` (GUI reads only; check-host-fs.py). Never hardcode `.md`/`/`.
5. Slot-header DropdownMenu (move/split/unsplit mouse path) is OPTIONAL — skip unless trivial; list as follow-up.

## Tests (GPUI `#[gpui_kit::test]` + real temp vault, current-thread runtime as in existing tests)
- rename the open note while DIRTY -> disk has the edits under the NEW name, buffer clean at the new path,
  autosave afterwards writes the new path, old path absent;
- rename refused when the flush fails (inject/force failure as existing flush tests do) -> nothing renamed, dialog
  shows the error;
- delete the open note -> no file recreated after an autosave tick (advance the timer), empty state, FILES on parent;
- delete its parent directory -> same; move open note -> same + new location listed; move/rename of an ancestor dir;
- unrelated rename/delete/move leaves the open note and its dirty buffer untouched;
- name taken -> confirm disabled; Escape closes and restores focus; delete via AlertDialog; error stays in dialog;
- FILES row menu opens for a directory and a note; editor right-click opens the menu only without a selection;
- only one modal; palette/leader leaves run the same flows.

Report: plans/m6/task-g3-report.md with (a) every data-safety decision (esp. ancestor handling, flush-failure
behaviour), (b) a ~16 step manual checklist including checking the vault on disk and in the TUI after each op,
(c) caveats.
