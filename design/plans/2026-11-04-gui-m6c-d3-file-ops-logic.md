# M6 slice C — D3: file-op logic and open-note safety (core + TUI, behaviour unchanged)

Spec: plans/m6/inventory.md §6 "D3" (authoritative) and the TUI dialogs it names
(tui/src/components/dialogs/{rename,move,delete,quick_note,file_ops_menu}_dialog.rs, app/mod.rs journal
at ~679-690, app_screen/editor.rs handling of FileOp/open note). G3 (GUI dialogs + repointing the open
note) comes NEXT and consumes this; do NOT write GUI code here.

Goal: move the toolkit-free file-operation logic out of the TUI dialogs into `tui/src/logic/file_ops.rs`
(+ core addition) so the GUI dialogs can share it. TUI behaviour and every existing TUI test unchanged.

1. Core (`core/`): `VaultPath::is_ancestor_of` (or `contains`; pick the name matching neighbouring
   VaultPath API) — slice-based, case-insensitive consistent with VaultPath, never splits on `/` by hand,
   strict ancestor (a path is not its own ancestor; add `is_like`-style helper only if needed). Public API
   uses VaultPath. Unit tests (root, siblings with common prefix `a/bc` vs `a/b`, deep, equal, note vs dir).
   Keep minimal: it is permanent API. All FS mutation stays in core (check-host-fs.py).
2. `logic/file_ops.rs`: `rename_target(from, input) -> Result<VaultPath, String>`,
   `move_target(from, dest_dir)`, `availability(vault, candidate)` (taken / free / invalid, same state the
   dialogs show), `delete / rename / move (vault, ...) -> Result<FileOp, String>` (the existing
   `logic::message::FileOp` result type), `create_note(vault, path, content)`, `quick_note(vault, text)`,
   `open_journal(vault, tx)`, `list_directories` + fuzzy filter (move_dialog ~105-180, use
   `logic::list::fuzzy_rank`), `ValidationState` moved to logic. Dialogs become thin: they call these.
3. Session: `NoteSession::affects_open_note(from)` -> true when the open note `is_like(from)` or `from` is
   an ancestor of the open note's path (delete/move/rename of a parent directory). TUI keeps its current
   `is_like`-only checks (unchanged behaviour); the new method is for the GUI.
4. Constraints: `tui/src/logic` names no UI crates nor crate::{components,app,app_screen}
   (check-logic-layer.sh). No `.md` / `/` hardcoding — use core path helpers. Temp-vault tests per op: note,
   directory, attachment; taken name; create with content avoids conflicts; quick note; journal created vs
   existing; ancestor predicate; `affects_open_note` (note, ancestor dir, unrelated sibling, case).
5. Report: plans/m6/task-d3-report.md including the exact API G3 should call and any behaviour you noticed
   in the TUI dialogs that G3 must mirror (error wording, disabled conditions).
