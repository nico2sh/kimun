# M0d — GUI-readiness of the logic Editor

Spec: design/adr/0049 (GPUI amendment), memory gui-egui-effort (8-item list). Item 8 (runtime) is DONE in gui/src/main.rs (option A).
Files: tui/src/logic/editor/{editor.rs,session.rs,request.rs,revisions.rs}, TUI call sites in tui/src/components/text_editor/ and tui/src/app_screen/editor.rs.

## Global constraints
- NEVER run git write commands (no commit/add/stash/checkout/reset). Leave changes in the working tree.
- tui/src/logic must not name ratatui/crossterm/egui/eframe/gpui and must not use crate::components|app|app_screen (.github/scripts/check-logic-layer.sh).
- Behaviour of the TUI must not change; the existing suite stays green. Prefer moving host-side glue INTO the logic Editor, then make the TUI call it.
- TDD: failing test first, in the logic layer where possible.
- Verify per task: `cargo nextest run -p kimun-notes` (or the relevant filter), `cargo clippy -p kimun-notes --all-targets -- -D warnings`, `cargo fmt --check`, `bash .github/scripts/check-logic-layer.sh`.
- Write full report to the report path given; return only status + one-line test summary + concerns.

## Task 1 — EditorRequest::OpenPalette (item 6) + EditorSession.revs public type (item 7)
- OpenPalette currently reaches the host as an AppMessage tying logic editor code to crate::keys::leader::LeaderAction. Add `EditorRequest::OpenPalette`, emit it where the editor currently sends the AppMessage, and make the TUI host drain it and send the same AppMessage it sent before. Remove the LeaderAction dependency from the logic editor if that is the only reason it exists.
- `EditorSession.revs` is `pub` but its type `Revisions` is `pub(crate)`: make `Revisions` (and whatever its public methods expose) properly `pub` and re-exported so a downstream crate can name it. Check with `cargo doc -p kimun-notes --no-deps` under `RUSTDOCFLAGS="-D warnings"` (no private-in-public / unreachable-pub fallout).
- Test: editor emits OpenPalette for the same key path that formerly sent the message; TUI path still opens the palette (existing test or new).

## Task 2 — prepare_frame, follow_cursor in handle_key, mode accessors (items 1,2,3)
- `Editor::prepare_frame(width, height)` convenience: today hosts rebuild `FrameInput` by hand: `ed.session_mut().prepare_frame(FrameInput{snapshot: ed.view_snapshot(), width, height, selection: ed.selection(), preview:None, preview_overlays:vec![], matches:vec![]})`. Provide the method; TUI wrapper may keep using the lower-level call where it passes preview/matches.
- `display.follow_cursor()` is called before each key in the TUI wrapper, not in `Editor::handle_key`. Move it inside `handle_key` so any host gets it; remove the TUI duplicate; confirm no double-scroll.
- Public accessors on `Editor`: `mode_label()`, `pending_input_hint()`, `modal_is_insert()`, `is_vim()` (names as given; derive semantics from how the TUI wrapper currently obtains them — reuse that code, do not duplicate).
- Tests per item.

## Task 3 — settle_pointer, settled undo/redo (items 4,5)
- Pointer settle: after a left-down the TUI wrapper calls `sync_mouse_selection(false)` and a trailing `sync_highlight`; without them vim stays in Visual after a GUI click. Add `Editor::settle_pointer(left_down: bool)` doing that, make the TUI wrapper call it.
- `undo_grouped/redo_grouped` are pub but do not drain the edit outcome (no revision bump -> wrong dirty/autosave). Add settled `Editor::undo()` / `redo()` that do (mirror how handle_key settles an edit), switch TUI callers to them, make the raw ones `pub(crate)`.
- Tests: undo then revision bumped / dirty; click in vim visual mode returns to normal.
