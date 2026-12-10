# Copy from the footnote peek: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: in the GUI, a selection in the footnote peek stays, and the copy chord copies it, while the keyboard stays in the editor below.

Architecture: the change stays in the GUI. The peek body is the only `EditorView` with `takes_focus` false, and that flag exempts it from the selection drop. A new selection in the body sends an event to its owner. The workspace then clears the selection of the view that the peek opened from. The workspace's peek key handler copies the peek selection before the shared `PeekRules` see the key. `PeekRules`, `PeekKey` and the TUI do not change.

Tech stack: Rust, GPUI through `gpui-kit` 0.12.

Spec: `design/specs/2026-12-10-click-select-design.md`, the amendment "copy from the footnote peek" (decisions 34 to 40).

## Global constraints

- The TUI does not change. The shared `tui/src/logic/editor/footnote/peek.rs` does not change.
- Facet chunks keep the drop rule (decision 39).
- Only the copy chord gets the new rule (decision 38). Cut, Select all and every other key close the peek as today.
- The copy chord is the one `editor_key` uses today: `KeyInput::new(Key::Char('c'), keymap::primary(cx))`.
- Run GUI tests with `--bin kimun-gui`, never `--lib`.
- A random GUI test fails in about one of three full runs under load. Run it again alone before you debug it.
- No absolute local paths in any file under `design/`.
- The user commits. Each task ends at a commit point, and the developer reports it. The developer does not run `git commit`.

## Decisions this plan settles

1. The flag for decision 34 is the existing `takes_focus`. Only `new_peek_body` sets it to false, and a view that never takes the keyboard is the case the drop rule cannot serve.
2. The copy check runs in the GUI handler `footnote_peek_key`, before the key goes to `PeekRules`. The TUI never has a peek selection, so the shared rules need no new key.
3. The body reports a new selection with a new event, `EditorEvent::SelectionShown`. After a press, a drag step or a release, the selection can go from empty to not empty. The event fires then. It does not fire again while the selection only grows.
4. A `SelectionShown` does not set `footnote_peek_press`. That guard is for a press that acted and closed the peek, and this press closes nothing.
5. The editor below loses its selection through `settle_pointer(true)` after `cancel_selection`. That is the path a left press takes, and it ends vim Visual (decision 35).

## Review focus

These cases can reach a user, and each one has a test in the task named.

1. A double-click on a word in the peek body selects the word, and the peek stays open. The second press must not close the peek or reach the editor below. (Task 1)
2. The user types a letter while the peek has a selection. The peek closes, and the letter goes into the editor below. (Task 3)
3. The editor below is in vim Insert with a selection. A selection in the peek clears it, and the mode stays Insert. (Task 2)
4. The copy chord copies the peek text, not the editor's text, and the editor's clipboard flash does not run. (Task 3)
5. A drag in the peek body that ends outside the peek keeps the selection. (Task 1)

## File map

- Modify `gui/src/editor_view/read_only.rs`: `drop_unreachable_selection` skips a view with `takes_focus` false.
- Modify `gui/src/editor_view.rs`: the event `EditorEvent::SelectionShown`, a field `selection_shown: bool`, and `clear_selection`.
- Modify `gui/src/editor_view/pointer.rs`: emit the event after a pointer action.
- Modify `gui/src/workspace/footnote_peek.rs`: `FootnotePeekEvent::Selected`, its handler, `FootnotePeekView::copy_selection`, and the copy check in `footnote_peek_key`.
- Modify `gui/src/workspace/facet.rs`: `FacetView::clear_selections`.
- Modify `gui/src/workspace.rs` (near line 1027): the editor event match takes the new variant.
- Modify `docs/content/using-kimun/desktop-app.md`: the peek key list.
- Tests: `gui/src/workspace/footnote_peek_tests.rs`.

---

### Task 1: The peek body keeps its selection

Files:
- Modify: `gui/src/editor_view/read_only.rs`
- Test: `gui/src/workspace/footnote_peek_tests.rs`

Rule: if `self.takes_focus` is false, `drop_unreachable_selection` returns early (decision 34). Its doc comment says why: the peek body never takes the keyboard, and the workspace copies for it.

- [ ] Step 1: Write the failing tests. Open a peek on a marker whose definition has several words, as the tests near `press_counted` do. Read the body's selection through `FootnotePeekView::body()`.

```rust
#[gpui_kit::test]
fn a_drag_in_the_peek_keeps_its_selection(cx: &mut TestAppContext) {
    // Drag across two words of the definition: the body's selection_text
    // is those words, and the peek is still open.
}

#[gpui_kit::test]
fn a_drag_that_ends_outside_the_peek_keeps_its_selection(cx: &mut TestAppContext) {
    // Press in the body, move and release below the peek: the selection stays.
}

#[gpui_kit::test]
fn a_double_click_in_the_peek_selects_a_word_and_keeps_it_open(cx: &mut TestAppContext) {
    // press_counted 1 then 2 on a plain word: selection_text is that word,
    // the peek is still open, and the editor's caret did not move.
}

#[gpui_kit::test]
fn a_triple_click_in_the_peek_selects_the_line(cx: &mut TestAppContext) {}
```

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui footnote_peek_tests`. Expected: the new tests fail, because the selection goes away.
- [ ] Step 3: Add the early return.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui footnote_peek_tests facet_tests`. Expected: all pass. The facet tests show that chunks still drop their selection.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `fix(gui): the footnote peek keeps its selection`.

### Task 2: One selection at a time

Files:
- Modify: `gui/src/editor_view.rs`, `gui/src/editor_view/pointer.rs`
- Modify: `gui/src/workspace/footnote_peek.rs`, `gui/src/workspace/facet.rs`, `gui/src/workspace.rs`
- Test: `gui/src/workspace/footnote_peek_tests.rs`

Interfaces:
- Produces:
  - `EditorEvent::SelectionShown`: a view with `takes_focus` false got a selection that is not empty.
  - `EditorView::clear_selection(&mut self, cx: &mut Context<Self>)`: `editor.buffer_mut().cancel_selection()`, then `editor.settle_pointer(true)`, then `cx.notify()`.
  - `FootnotePeekEvent::Selected`: the body forwards `SelectionShown`.
  - `FacetView::clear_selections(&mut self, cx: &mut Context<Self>)`: `clear_selection` on every chunk that has a selection.

Rules:
- At the end of `pointer_down`, `pointer_move` and `pointer_up`, a view with `takes_focus` false compares `has_selection()` with `selection_shown`. When the value goes from false to true, it emits `SelectionShown`. It stores the new value either way.
- `on_footnote_peek_event` handles `Selected` before it sets `footnote_peek_press` (decision 4 of this plan). With `PeekOrigin::Editor`, it calls `clear_selection` on the group's editor. With `PeekOrigin::Facet`, it calls `clear_selections` on the group's facet view. The peek stays open.
- The match in `workspace.rs` near line 1027 ignores `SelectionShown`, as it ignores `ReadOnlyFollow`.

- [ ] Step 1: Write the failing tests.

```rust
#[gpui_kit::test]
fn a_selection_in_the_peek_clears_the_editor_selection(cx: &mut TestAppContext) {
    // Select text in the editor with Shift+Right, open the peek by the
    // modifier click, drag in the body: the editor's selection() is None,
    // and the body keeps its selection.
}

#[gpui_kit::test]
fn a_selection_in_the_peek_ends_vim_visual(cx: &mut TestAppContext) {
    // A vim editor in Visual (press `v`, then `l`), peek open, double-click
    // in the body: the editor's mode label is "NORMAL".
}

#[gpui_kit::test]
fn a_selection_in_the_peek_keeps_vim_insert(cx: &mut TestAppContext) {
    // A vim editor in Insert with a selection made by Shift+Right: after a
    // drag in the peek, the selection is gone and the mode label is "INSERT".
}

#[gpui_kit::test]
fn a_selection_in_a_facet_peek_clears_the_chunk_selection(cx: &mut TestAppContext) {
    // A facet view, a selection in a chunk, a peek opened on a marker in
    // that chunk, a drag in the body: the chunk's selection is None.
}

#[gpui_kit::test]
fn a_selection_in_the_peek_does_not_swallow_the_next_press(cx: &mut TestAppContext) {
    // After a double-click in the body, a press in the editor outside the
    // peek closes the peek and places the caret there.
}
```

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui footnote_peek_tests`. Expected: the build fails, because the event does not exist.
- [ ] Step 3: Add the event, the field, `clear_selection`, `clear_selections` and the handler.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui footnote_peek_tests facet_tests follow_tests`. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat(gui): a selection in the footnote peek clears the one below`.

### Task 3: The copy chord copies the peek selection

Files:
- Modify: `gui/src/workspace/footnote_peek.rs`
- Test: `gui/src/workspace/footnote_peek_tests.rs`

Interfaces:
- Produces: `FootnotePeekView::copy_selection(&self, cx: &mut App) -> bool`. If the body has a selection that is not empty, it writes the text to the clipboard and returns true. Otherwise it returns false.

Rule: in `footnote_peek_key`, after `input::key_down_input`, check the key first. If it is the copy chord and `open.view` copies, call `cx.stop_propagation()` and return. The peek stays open (decision 36). Every other path stays as it is, so a copy chord with no peek selection still closes the peek and goes on to the editor.

- [ ] Step 1: Write the failing tests.

```rust
#[gpui_kit::test]
fn the_copy_chord_copies_the_peek_selection_and_keeps_it_open(cx: &mut TestAppContext) {
    // Editor text "alpha¹ beta", a selection of "alpha" in the editor made
    // before the peek opens. Open the peek, drag over one word of the
    // definition, press the copy chord: the clipboard holds that word, the
    // peek is open, and the editor text is unchanged.
}

#[gpui_kit::test]
fn the_copy_chord_with_no_peek_selection_closes_the_peek(cx: &mut TestAppContext) {
    // No selection in the body: the copy chord closes the peek, as today.
}

#[gpui_kit::test]
fn cut_and_select_all_close_the_peek_with_a_selection(cx: &mut TestAppContext) {
    // With a body selection: the cut chord closes the peek and the editor
    // text does not lose the peek's words. Select all closes it too.
}

#[gpui_kit::test]
fn typing_with_a_peek_selection_closes_it_and_types_below(cx: &mut TestAppContext) {
    // With a body selection, type "x": the peek is closed and "x" is in
    // the editor at its caret.
}
```

Press the chords with the primary modifier of the test platform, as the existing modifier-click helpers do.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui footnote_peek_tests`. Expected: the first test fails.
- [ ] Step 3: Add `copy_selection` and the check.
- [ ] Step 4: Run the same command. Expected: all pass.
- [ ] Step 5: Hand check. Run the GUI, open a peek on a footnote, drag over some words, press Cmd+C (Ctrl+C on Linux), and paste somewhere else. Then double-click a word in the peek and copy it the same way. If you cannot run the GUI, say so, and leave the check to the user.
- [ ] Step 6: Stop at a commit point and report it. Suggested message: `feat(gui): copy from the footnote peek`.

### Task 4: User docs and the full gate set

Files:
- Modify: `docs/content/using-kimun/desktop-app.md`, the list under "While the peek is open, these keys work:" near line 122.

Copy to add as a list item: "`Ctrl+C` (`Cmd+C` on macOS) copies the text you selected in the peek. The peek stays open. Drag or double-click in the peek to select text. If nothing is selected in the peek, the key closes the peek and copies in the editor."

- [ ] Step 1: Add the item.
- [ ] Step 2: Run the full gate set from `.github/workflows/check.yml`. Read the file again first. Use `rtk proxy` for clippy and the tests. Expected: all pass.
- [ ] Step 3: Stop at a commit point and report it, with the gate results. Suggested message: `docs: the copy chord in the footnote peek`.

## Self-review record

- Decision 34 is in Task 1. Decision 35 is in Task 2. Decisions 36 and 38 are in Task 3. Decision 37 needs no code: the body goes with the peek, and a new press already replaces a selection. Task 1 tests the new press. Decision 39 is in the global constraints and the facet tests of Task 1. Decision 40 is in Task 4.
- Names used across tasks: `takes_focus`, `SelectionShown`, `selection_shown`, `clear_selection`, `clear_selections`, `FootnotePeekEvent::Selected`, `FootnotePeekView::copy_selection`.

## Amendment, 2026-12-10: what the build changed from the plan

- The Task 2 tests open the peek with the follow chord (`Ctrl+Enter` with the caret on the marker), not by the modifier click. A click places the caret and drops the editor selection, so the tests would pass without the fix. The chord keeps the selection.
- The facet test of Task 2 lives in the `footnotes` module of `gui/src/workspace/facet_tests.rs`, which has the facet helpers. It sets the chunk selection directly, because a press in the chunk would close the peek.
- `FacetView::clear_selections` lives in `gui/src/workspace/facet/chunks.rs`, the module that owns the chunks.
- `EditorView::clear_selection` and the report of a new selection live in `gui/src/editor_view/pointer.rs`, next to the pointer handlers that call the report.
- The Task 1 test of a drag that ends outside the peek ends below the peek, in the column of "here". Below the last row, a drag takes the same column of the last row. So a drag that ends in the press column selects nothing, whether or not the selection is dropped.
- In `cut_and_select_all_close_the_peek_with_a_selection`, a click on another cell comes before the second modifier click. Without it, the test platform counts the second modifier click as a double-click, and the follow guard makes it a plain press.
- The Task 2 tests failed at run time, not at build time as Step 2 says, because they use no new name.
- Task 3 Step 5, the hand check, is left to the user. The developer cannot run the GUI.

## Amendment, 2026-12-10: final review fixes

The user approved four fixes from the final review, so that one route clears a selection and one rule says whether there is one.

- `Editor::clear_selection()` in `tui/src/logic/editor/editor.rs` drops the selection as a left press does: vim Visual ends in Normal, and Insert stays Insert. It returns `false` and does nothing when no selection shows. It returns `true` when it dropped one, so the GUI repaints only then. An empty selection still goes, so a Visual over an empty row ends too. The three GUI sites call it: `EditorView::clear_selection`, `drop_unreachable_selection` and `FacetView::clear_selections`. Read-only views are never vim, so their drop behaves as before.
- `Editor::has_selection()`: an empty range is no selection. The GUI calls it in place of its own `EditorView::has_selection`, which is gone, and in `copy_selection`.
- The docs line names the triple-click too.
- The test of decision 36 does not check that the editor below copied. The editor's Ctrl+C writes the OS clipboard through the logic seam `logic::clipboard::yank`, not the GPUI clipboard that a test can read. Checking it would write the clipboard of the machine that runs the tests. The test checks that the peek closes, and a comment names the reason.

## Amendment, 2026-12-10: the peek copy froze the next paste

The user's hand check found two faults on Linux with Wayland. A paste after a copy from the peek froze the app, and the copy showed no "copied" notice.

Cause, read from the sources and not from a live window:

- The peek copy and the read-only copy wrote through GPUI (`cx.write_to_clipboard`). GPUI then owns the Wayland selection and sends its text from its main event loop (`gpui-pre-linux` `wayland/clipboard.rs`, `send_bytes` through `calloop`).
- The editing editor pastes through the logic clipboard (`Editor::paste_from_clipboard`, then `logic::clipboard::read_text`, then `arboard` `get_text`). On Wayland, `arboard` asks the owner for the text and reads the pipe to its end with no time limit (`arboard` `platform/linux/wayland.rs`, `handle_clipboard_read`). That runs on the main thread, so the owner, this same process, never writes. The app waits forever.
- The GPUI route flashes nothing, so no notice showed.

The fix gives the read-only copy one route:

- A read-only view no longer writes the clipboard. Its copy chord sends `EditorEvent::Copy { text }`. A facet view passes it on as `FacetEvent::Copy`.
- `Workspace::copy_to_clipboard` writes through `logic::clipboard::yank`, the editing editor's route, and flashes "copied". The peek's copy chord calls it too. `arboard` then serves the text from its own thread, and the editor's paste reads it without waiting on the main thread.
- `logic::clipboard::capture_clipboard_writes` is a test seam behind the `test-support` feature, which the GUI tests enable. While its guard lives, `yank` on that thread writes a list, not the OS clipboard. It is not the planned clipboard seam.
- With the seam, the decision 36 test now checks that the editor below copies its own selection.

The other GPUI clipboard writes are unchanged. Each one, followed by an editor paste on Wayland, freezes the same way. All of them were on main: `link_menu.rs` (copy target and label), `row_menu.rs` (copy path), `route.rs` (leader yank), `remote.rs` (copy image address), `ask.rs` (copy answer), `ask/footer.rs` (copy selection), `workspace.rs` (list row yank), and the copy and cut of the kit text fields. The GPUI reads (`keys.rs` find bar paste, `ask.rs`, `clip_entry.rs`) do not freeze, because GPUI answers its own selection from memory. X11 was not checked.
