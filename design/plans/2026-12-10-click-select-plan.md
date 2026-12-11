# Click selection and edge arrows: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: in the GUI editor, a double-click selects a word and a triple-click selects a line. Only the primary-modifier click follows, and the hand shows only while that modifier is held. Down and Up at the edges of the plain editor go to the end and the start of the note.

Architecture: the word rule, the line rule and the unit drag live in a new shared module `tui/src/logic/editor/click_select.rs`. The shared `Editor` gets one new entry point, `press_with_count`, that the GUI calls with the GPUI `click_count`. `PointerInput` and the TUI conversion do not change. The edge rule sits in the plain key path of `Editor::handle_key` and skips vim. The GUI drops its `ClickRun` and reads the platform count.

Tech stack: Rust, GPUI through `gpui-kit` 0.12, the shared `kimun-notes` logic crate in `tui/`.

Spec: `design/specs/2026-12-10-click-select-design.md` (approved 2026-12-10). The decision numbers below are the spec's numbers.

## Global constraints

- The TUI mouse does not change. `tui/src/app_screen/click_run.rs` and the TUI double-click follow stay as they are.
- Vim keeps its arrow and `j`/`k` behavior in every mode, Insert included.
- One-line fields (find bar, line fields, Ask input) keep their own key rules.
- No fourth-click unit. No link restyle while the modifier is held.
- Run GUI tests with `--bin kimun-gui`, never `--lib`. Run TUI screen tests with `--lib`.
- A random GUI test fails in about one of three full runs under load. Run it again before you debug it.
- No absolute local paths in any file under `design/`.
- The user commits. Each task ends with the work at a commit point, and the developer reports it. The developer does not run `git commit`.

## Decisions this plan settles

The spec left these points to the builder.

1. The click count reaches the shared logic through a separate call, `Editor::press_with_count(pointer, count, tx)`. `PointerInput` keeps its four fields, so the TUI conversion and the 16 literal constructions stay unchanged.
2. The read-only views also move to the GPUI `click_count`. `ReadOnlyClicks::press_after_follow` still runs first, so decision 16 holds. The constant `DOUBLE_CLICK` and the test clock stay, and they move to `read_only.rs`, their last user.
3. The hand cursor reads `window.modifiers()` in `prepaint`. The workspace root gets a listener, `on_modifiers_changed` on the `window-frame` div. When the primary-modifier state flips, it calls `window.refresh()`. A Shift press while typing does not redraw.
4. Some presses are not plain left presses: Cmd+click, Shift+click, a right press, a placeholder button. Each of them starts a new count for the plain presses after it. So a plain press right after a Cmd+click is a single click, not a double. The GUI keeps a `count_base` for this (Task 4).
5. After an edge jump (Down to the end, Up to the start), the goal column is cleared. The next Up or Down aims at the column where the jump landed.
6. Under vim, the edge rule does not run, because vim Insert reaches the same plain key path.

## Review focus

These cases are not in the spec's test list but can reach a user. Each has a test in the task named.

1. A double-click on an empty line selects nothing and does not enter vim Visual. A drag from it grows by characters. (Task 2)
2. A plain press right after a Cmd+click on the same spot places the caret and selects no word. (Task 4)
3. If the last line is empty, a triple-click on it selects nothing visible and does not panic. (Task 1)
4. A word drag that goes past the end of a line selects up to the last word of that line, not into the next line. (Task 1, `word_at` clamps a column past the end to the last char)
5. A note can end in a wrapped line. On that line, Down moves by drawn row first. It jumps to the end only from the last drawn row. (Task 3)

One case has no automated test. The user presses Cmd with no mouse move, and the cursor must change at once. The kit's test window cannot read the cursor. The hand check at the end of Task 6 covers it.

## File map

- Create `tui/src/logic/editor/click_select.rs`: `ClickUnit`, `word_at`, `unit_span`, `drag_span`. Pure functions with unit tests.
- Modify `tui/src/logic/editor/mod.rs`: declare `pub mod click_select;`.
- Modify `tui/src/logic/editor/editor.rs`: the `drag_unit` field, `press_with_count`, the unit branch of the drag, the edge rule in the plain key path.
- Modify `tui/src/logic/editor/vim.rs` and `tui/src/logic/editor/textarea.rs`: `select_span` for `v` and `V` by click.
- Modify `tui/src/logic/editor/rope_buffer.rs`: `move_to_text_edge`.
- Modify `gui/src/editor_view/pointer.rs`, `gui/src/editor_view.rs`, `gui/src/editor_view/keys.rs`, `gui/src/input.rs`: the count, the removal of `ClickRun`, the follow by modifier only.
- Modify `gui/src/editor_view/read_only.rs`: the count, the shared `word_at`, triple-click and unit drag.
- Modify `gui/src/editor_element.rs`, `gui/src/editor_view/painted.rs`, `gui/src/workspace.rs`: the hand rule and the modifier listener.
- Modify the GUI tests that follow by double-click: `gui/src/workspace/follow_tests.rs`, `gui/src/workspace/footnote_peek_tests.rs`, `gui/src/workspace/inline_image_tests.rs`, `gui/src/workspace/remote_image_tests.rs`, `gui/src/workspace/facet_tests.rs`, `gui/src/ui_tests.rs`.
- Modify the user docs: `docs/content/using-kimun/desktop-app.md`, `docs/content/using-kimun/facet-view.md`, `docs/content/using-kimun/tui.md`.

Task order: 1, 2, 3 are shared logic. Task 3 does not depend on 1 or 2. Tasks 4 and 5 need Task 2. Task 6 needs Task 4. Task 7 comes last.

---

### Task 1: The shared word and line rule

Files:
- Create: `tui/src/logic/editor/click_select.rs`
- Modify: `tui/src/logic/editor/mod.rs`
- Modify: `gui/src/editor_view/read_only.rs` (delete its `word_at` and its test, and call the shared one)

Interfaces:
- Produces, all `pub` in `kimun_notes::logic::editor::click_select`. `Pos` is `(usize, usize)`, row and char column, as `RopeBuffer::cursor` gives it.
  - `pub enum ClickUnit { Word, Line }` with `#[derive(Debug, Clone, Copy, PartialEq, Eq)]`.
  - `pub fn from_count(count: usize) -> Option<ClickUnit>` as an associated fn of `ClickUnit`: `None` for 0 and 1, `Word` for 2, `Line` for 3 and more (decision 3).
  - `pub fn word_at(line: &str, col: usize) -> Option<Range<usize>>`: moved without change from `read_only.rs`.
  - `pub fn unit_span(buf: &RopeBuffer, unit: ClickUnit, at: Pos) -> (Pos, Pos)`: the half-open span of the unit at `at`. `Word`: `word_at` on row `at.0`, or the empty span `(at, at)` on an empty row. `Line`: `(row, 0)` to `(row + 1, 0)`, or to `(row, row_len)` on the last row (decision 2).
  - `pub fn drag_span(first: (Pos, Pos), now: (Pos, Pos)) -> (Pos, Pos)`: returns `(anchor, cursor)`. When `now.0 < first.0`, the anchor is `first.1` and the cursor is `now.0`. Otherwise the anchor is `first.0` and the cursor is `max(first.1, now.1)` (decision 9).

- [ ] Step 1: Write the failing tests in `click_select.rs`.

```rust
#[test]
fn a_word_is_a_run_of_one_kind_of_char() { /* the moved read_only.rs cases, unchanged */ }

#[test]
fn the_count_picks_the_unit() {
    assert_eq!(ClickUnit::from_count(1), None);
    assert_eq!(ClickUnit::from_count(2), Some(ClickUnit::Word));
    assert_eq!(ClickUnit::from_count(3), Some(ClickUnit::Line));
    assert_eq!(ClickUnit::from_count(4), Some(ClickUnit::Line));
}

#[test]
fn a_line_span_holds_its_line_break_except_on_the_last_line() {
    let buf = RopeBuffer::new(Text::from("one\ntwo"));
    assert_eq!(unit_span(&buf, ClickUnit::Line, (0, 1)), ((0, 0), (1, 0)));
    assert_eq!(unit_span(&buf, ClickUnit::Line, (1, 1)), ((1, 0), (1, 3)));
    let trailing = RopeBuffer::new(Text::from("one\n"));
    assert_eq!(unit_span(&trailing, ClickUnit::Line, (1, 0)), ((1, 0), (1, 0)), "empty last line");
}

#[test]
fn a_word_span_on_an_empty_row_is_empty() {
    let buf = RopeBuffer::new(Text::from("a\n\nb"));
    assert_eq!(unit_span(&buf, ClickUnit::Word, (1, 0)), ((1, 0), (1, 0)));
    assert_eq!(unit_span(&buf, ClickUnit::Word, (0, 9)), ((0, 0), (0, 1)), "past the end");
}

#[test]
fn a_drag_keeps_the_first_unit_in_both_directions() {
    let first = ((0, 4), (0, 8));
    assert_eq!(drag_span(first, ((0, 10), (0, 14))), ((0, 4), (0, 14)));
    assert_eq!(drag_span(first, ((0, 0), (0, 3))), ((0, 8), (0, 0)));
    assert_eq!(drag_span(first, first), ((0, 4), (0, 8)));
}
```

If `RopeBuffer::new(Text::from(..))` is not the constructor the buffer tests use, use theirs.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib click_select`. Expected: the build fails, because the module does not exist.
- [ ] Step 3: Write the module and declare it in `mod.rs`. In `read_only.rs`, delete `word_at` and its test, and import `click_select::word_at`.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-notes --lib click_select`, then `rtk proxy cargo test -p kimun-gui --bin kimun-gui read_only`. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat: shared word and line rule for click selection`.

### Task 2: The click count in the shared editor

Files:
- Modify: `tui/src/logic/editor/editor.rs` (field, `press_with_count`, drag branch, tests in its `tests` module)
- Modify: `tui/src/logic/editor/vim.rs` (`select_span`)
- Modify: `tui/src/logic/editor/textarea.rs` (wrapper)

Interfaces:
- Consumes: Task 1's `ClickUnit`, `unit_span`, `drag_span`.
- Produces:
  - `Editor` field `drag_unit: Option<(ClickUnit, (Pos, Pos))>`: the unit and the first span of a multi-click press. `handle_pointer` clears it on every `Down` and every `Up`.
  - `pub fn press_with_count(&mut self, pointer: &PointerInput, count: usize, tx: &AppTx) -> Handled` on `Editor`. The GUI calls it for a plain left press in place of `handle_pointer` plus `settle_pointer(true)`.
  - `pub fn select_span(&mut self, ta: &mut RopeBuffer, anchor: Pos, cursor: Pos, linewise: bool) -> bool` on `VimEngine`, and the same name without `ta` on `TextareaBackend` (returns `false` for the direct interpreter).

Behavior of `press_with_count`:
- With `ClickUnit::from_count(count) == None`, it does what the GUI does today: `handle_pointer(pointer, tx)`, then `settle_pointer(true)`.
- With a unit and a press on the frontmatter top row (`display.frontmatter_top_at(row)`), it does nothing and returns `Handled::Consumed` (decision 8).
- Otherwise it calls `handle_pointer` and `settle_pointer(true)` to place the caret, then takes `unit_span` at the caret. An empty span leaves no selection. A span that is not empty becomes the selection, with the cursor at its end. It sets `drag_unit`, then `sync_highlight`.
- Under vim, the selection goes through `select_span` with `linewise` true for `Line` (decision 17). If `select_span` returns `false` (Insert, Replace), it sets a plain selection (decision 18).

Behavior of the drag: in the `PointerKind::Drag` branch of `handle_pointer`, before the vim `select_dragged` check, a set `drag_unit` wins. Map the pointer with `click_at_screen`, take `unit_span` there, and take `(anchor, cursor) = drag_span(first, now)`. Select from `anchor` to `cursor` through `select_span`, else as a plain selection (`cancel_selection`, `jump_to(anchor)`, `start_selection`, `jump_to(cursor)`). Return `Handled::Consumed`.

Behavior of `select_span`: it returns `false` outside Normal, Visual and Visual-line. With `anchor == cursor` it cancels the selection and goes to Normal. Charwise, it selects the chars between the half-open ends with `select_inclusive` and the private `char_before`. The cursor goes on the dragged side, and the mode becomes Visual. Linewise, it selects the rows of the span and goes to Visual-line. An end at column 0 of a row after the start row stands for the row above it. It calls `track_visual` before it returns.

- [ ] Step 1: Write the failing tests in the `tests` module of `editor.rs`. Use the helpers there: `lay_out`, `pointer(kind, col, row)`, `tx()`.

```rust
#[test]
fn a_double_press_selects_the_word_and_a_triple_press_the_line() {
    let mut ed = Editor::new(false);
    ed.set_text("see #idea now\nnext".to_string());
    lay_out(&mut ed, 40, 10);
    let down = pointer(PointerKind::Down(Button::Left), 6, 0);
    ed.press_with_count(&down, 1, &tx());
    ed.press_with_count(&down, 2, &tx());
    assert_eq!(ed.buffer().selection_text().as_deref(), Some("idea"));
    ed.press_with_count(&down, 3, &tx());
    assert_eq!(ed.buffer().selection_text().as_deref(), Some("see #idea now\n"));
    ed.press_with_count(&down, 4, &tx());
    assert_eq!(ed.buffer().selection_text().as_deref(), Some("see #idea now\n"));
}

#[test]
fn a_triple_press_on_the_last_line_ends_at_the_text_end() { /* "a\nlast", row 1 -> "last" */ }

#[test]
fn a_double_press_on_an_empty_line_selects_nothing() {
    // "a\n\nb", press row 1 with count 2: selection() is None or empty.
    // Under vim (Editor::new(true)), mode_label() stays Some("NORMAL").
}

#[test]
fn a_word_drag_grows_by_words_both_ways() {
    // "one two three four", count 2 on "two" (col 5), then Drag to col 15 ("four"):
    //   selection_text == "two three four".
    // Drag back to col 1 ("one"): selection_text == "one two".
    // Drag to col 5 again: selection_text == "two".
}

#[test]
fn a_line_drag_grows_by_lines_both_ways() {
    // "a\nb\nc\nd", count 3 on row 1, Drag to row 2: "b\nc\n"; Drag to row 0: "a\nb\n".
}

#[test]
fn a_repeated_press_on_the_frontmatter_row_toggles_the_pin_once() {
    // A note with a folded frontmatter block. Count 1 on its top row pins it.
    // Count 2 and count 3 on the same row leave it pinned.
}

#[test]
fn vim_double_press_enters_visual_and_triple_press_visual_line() {
    // Editor::new(true), "see #idea now": count 2 on "idea" -> mode_label "VISUAL",
    //   painted_selection covers "idea" (visual_range end is the char after 'a').
    // count 3 -> mode_label "VISUAL LINE".
}

#[test]
fn vim_insert_keeps_a_plain_selection_on_double_press() {
    // Editor::new(true), press `i`, then count 2 on a word:
    //   mode_label stays "INSERT", selection_text is the word.
}
```

If `mode_label()` returns other labels than the ones above, use its labels.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib logic::editor::editor`. Expected: the build fails, because `press_with_count` does not exist.
- [ ] Step 3: Add the field, `press_with_count`, the drag branch, `VimEngine::select_span` and the `TextareaBackend` wrapper.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-notes --lib logic::editor`. Expected: the new tests and all existing editor and vim tests pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat: word and line selection by click count in the shared editor`.

### Task 3: Down and Up at the edges of the plain editor

Files:
- Modify: `tui/src/logic/editor/rope_buffer.rs` (`move_to_text_edge`)
- Modify: `tui/src/logic/editor/editor.rs` (the plain key path near the `vertical` match, about line 1490)
- Test: the `tests` module of `editor.rs`, `tui/src/logic/editor/vim_tests.rs`, and a screen test in `tui/src/app_screen/editor.rs`

Interfaces:
- Produces: `pub fn move_to_text_edge(&mut self, end: bool, extend: bool)` on `RopeBuffer`. If `extend` is true and there is no selection, it starts one. If `extend` is false, it cancels the selection. Then it jumps to `(0, 0)`. If `end` is true, it jumps to `(last_row, row_len(last_row))` instead.

Rule (decisions 19, 20, 21, 23): in `handle_key`, read `buf.is_vim()` before the `let Editor { .. } = self` split. For an Up or Down operation, record `ta.cursor()` before the move. After the move, look at the editor and the cursor. If the editor is not vim and the cursor did not move, call `ta.move_to_text_edge(down, extend)` and `session.display.clear_visual_goal()`. A cursor that stays put on Up or Down is on the first or the last drawn row, because `visual_vertical` and `vertical` saturate only there. This covers both the visual move and the stale-layout fallback.

- [ ] Step 1: Write the failing tests.

```rust
#[test]
fn down_on_the_last_row_goes_to_the_end_and_up_on_the_first_to_the_start() {
    let mut ed = Editor::new(false);
    ed.set_text("first line\nlast line".to_string());
    lay_out(&mut ed, 40, 10);
    // Caret at (1, 2) by a press, then Down.
    ed.handle_key(KeyInput::plain(Key::Down), &tx());
    assert_eq!(ed.cursor(), (1, 9));
    // Caret at (0, 3), then Up.
    assert_eq!(ed.cursor(), (0, 0));
}

#[test]
fn shift_down_and_shift_up_at_the_edges_extend_the_selection() {
    // Caret (1, 2), Shift+Down: selection_text == "st line".
    // Caret (0, 3), Shift+Up: selection_text == "fir".
}

#[test]
fn an_edge_key_without_shift_drops_the_selection() {
    // Select "last" by Shift+Right from (1, 0), then Down: selection() is None or empty,
    // cursor == (1, 9).
}

#[test]
fn down_on_a_wrapped_last_line_moves_by_drawn_row_first() {
    // Width 10, text "short\n" + a 25-char line. From row 1 col 0, the first Down
    // stays on row 1 at a later column. Down again until the last drawn row,
    // then one more Down gives (1, 25).
}
```

In `vim_tests.rs`, add `vim_arrows_and_jk_at_the_edges_do_not_jump`: in Normal, `j` and Down on the last row leave the column. In Insert, Down on the last row leaves the column. In Normal, `k` and Up on the first row leave the column. Follow the style of the test near `vim_tests.rs:2881`.

In `tui/src/app_screen/editor.rs`, add a screen test `down_on_the_last_row_goes_to_the_note_end` in the style of the tests near line 5115.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib edge`. Expected: the plain tests fail, and the vim test passes.
- [ ] Step 3: Add `move_to_text_edge` and the rule.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-notes --lib logic::editor app_screen::editor`. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat: Down on the last row and Up on the first row go to the note edges`.

### Task 4: The GUI editor counts clicks and follows on the modifier only

Files:
- Modify: `gui/src/editor_view/pointer.rs`: `pointer_down`, `follow_at_caret`. Delete `ClickRun`, its tests and the editable use of `self.clock`.
- Modify: `gui/src/editor_view.rs`: delete the field `clicks`, add `count_base: usize`, and fix the module doc near line 21.
- Modify: `gui/src/editor_view/keys.rs:194`: delete `self.clicks.end()`.
- Modify: `gui/src/input.rs:198-230`: the comments say that the count is read by the editor view from the raw event, not by the conversion.
- Test: `gui/src/workspace/follow_tests.rs`, `gui/src/workspace/footnote_peek_tests.rs`, `gui/src/workspace/inline_image_tests.rs`, `gui/src/workspace/remote_image_tests.rs`

Interfaces:
- Consumes: Task 2's `Editor::press_with_count`.
- Produces: `EditorView::plain_count(&mut self, click_count: usize, plain: bool) -> usize` in `pointer.rs` (decision 4 of this plan). For a press that is not plain, it sets `count_base = click_count` and returns `click_count`. For a plain press with `click_count > count_base`, it returns `click_count - count_base`. Otherwise it sets `count_base = 0` and returns `click_count`.

Changes to `pointer_down` for the editable path:
- Every early return that ends the run today (`self.clicks.end()`) calls `self.plain_count(event.click_count, false)` instead.
- The primary-modifier press does not change (decision 7). It ignores the count.
- A plain left press (`pointer.mods == Mods::NONE`) calls `self.editor.press_with_count(&pointer, self.plain_count(event.click_count, true), &self.tx)`, sets `dragging = true` and settles. It never follows (decision 10).
- Any other left press (Shift, Alt) keeps `feed_pointer` and calls `plain_count(.., false)`.
- `follow_at_caret` keeps its image, remote image and footnote branches. Only the primary press reaches it now.

- [ ] Step 1: Write the failing tests. Add a helper `fn clicks(&self, at: Point<Pixels>, count: usize, mods: Modifiers, cx: &mut TestAppContext)` to `impl Started` in `follow_tests.rs`. It dispatches, for `n` in `1..=count`, a `MouseDownEvent` and a `MouseUpEvent` with `click_count: n`, as `files_tests.rs:509` does.

```rust
#[gpui_kit::test]
fn a_double_click_on_a_link_selects_a_word_and_follows_nothing(cx: &mut TestAppContext) {
    // "see [[bravo]] now", clicks(on_link at col 7, 2, none):
    // active note stays "a.md", the editor's selection_text is Some("bravo").
}

#[gpui_kit::test]
fn a_triple_click_selects_the_line(cx: &mut TestAppContext) {
    // "one two\nthree", clicks(col 2 row 0, 3, none): selection_text == "one two\n".
}

#[gpui_kit::test]
fn two_fast_modifier_clicks_follow_once_each_and_select_nothing(cx: &mut TestAppContext) {
    // clicks(on_link, 2, primary): one follow per press; selection_text is None.
}

#[gpui_kit::test]
fn a_plain_press_right_after_a_modifier_click_is_a_single_click(cx: &mut TestAppContext) {
    // A note "alpha [[bravo]]" with bravo missing (no follow leaves the note):
    // a press with primary and click_count 1, then a plain press with
    // click_count 2 on "alpha": selection_text is None.
}

#[gpui_kit::test]
fn a_double_click_on_the_frontmatter_row_pins_it_once(cx: &mut TestAppContext) {
    // A note with frontmatter. clicks(summary row, 2, none): the block is pinned open.
}

#[gpui_kit::test]
fn vim_double_click_enters_visual(cx: &mut TestAppContext) {
    // started_on(.., vim = true): clicks(word, 2, none): mode label "VISUAL".
    // clicks(word, 3, none): "VISUAL LINE".
}
```

Change the existing tests:
- `follow_tests.rs`: rename `a_double_click_on_a_link_follows_it` to `a_modifier_click_on_a_link_follows_it_with_no_first_press`, or delete it when `a_modifier_click_on_a_link_follows_it` already covers it. Delete the `set_clock` call in `started_on`.
- `footnote_peek_tests.rs`: `double_click` and `double_click_on` become `modifier_click` and `modifier_click_on`. They call `click_with(s, at, primary_modifiers(), cx)`, where `primary_modifiers()` returns `Modifiers::secondary_key()`, or the kit's name for Cmd on macOS and Ctrl elsewhere. Rename `a_double_click_on_a_marker_opens_the_peek_with_the_definition` to `a_modifier_click_on_a_marker_opens_the_peek_with_the_definition`. Delete `freeze`.
- `inline_image_tests.rs`: `a_double_click_on_an_image_follows_its_link` becomes `a_modifier_click_on_an_image_shows_it`, with `window.click_with_modifiers`. `a_double_click_on_a_bare_embed_shows_the_file_it_draws` becomes `a_modifier_click_on_a_bare_embed_shows_the_file_it_draws`. Add `a_double_click_on_an_image_line_shows_nothing`: `window.double_click(image_hover_id(1))`, and no attachment is shown (decision 5).
- `remote_image_tests.rs:786`: the double-click step becomes a modifier click, labeled "the modifier click". Add a check that `window.double_click` opens nothing.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui workspace::follow_tests`. Expected: the new tests fail.
- [ ] Step 3: Change `pointer_down`, add `plain_count`, delete `ClickRun` and its uses.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui follow_tests footnote_peek_tests inline_image_tests remote_image_tests`. Expected: all pass. If one test fails, run it again alone before you debug it.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat(gui): double-click selects a word, Cmd+click follows`.

### Task 5: The read-only views count clicks

Files:
- Modify: `gui/src/editor_view/read_only.rs`: `read_only_press`, `select_word_at_caret` (delete it), and move `DOUBLE_CLICK` here from `pointer.rs`
- Modify: `gui/src/editor_view/pointer.rs`: the read-only placeholder branch calls `plain_count(.., false)` instead of `clicks.end()`
- Test: `gui/src/workspace/facet_tests.rs`, `gui/src/ui_tests.rs`

Interfaces:
- Consumes: Task 2's `press_with_count`, Task 4's `plain_count`.

Changes to `read_only_press`:
- The `press_after_follow` check stays first and keeps its plain press (decision 16).
- A plain left press calls `press_with_count` with `plain_count(event.click_count, true)`. `read_only_press` gets the raw count as a new parameter `click_count: usize`. With a count of 2 or more, no follow is armed.
- A primary press keeps its follow and calls `plain_count(.., false)`.
- `dragging` stays true after a multi-click press, so the drag grows by words or lines (decision 15).

- [ ] Step 1: Write the failing tests in `facet_tests.rs`, with a local helper that presses with a given `click_count`.

```rust
#[gpui_kit::test]
fn a_triple_click_on_plain_text_selects_the_line(cx: &mut TestAppContext) {
    // "plain words #idea\n", count 3 at col 2: selected_text == "plain words #idea\n"
    // or "plain words #idea" when the chunk has no final line break.
}

#[gpui_kit::test]
fn a_word_drag_in_a_chunk_grows_by_words(cx: &mut TestAppContext) {
    // "one two three\n", count 2 on "two", drag to "three": selected_text == "two three".
}
```

Change the existing tests:
- `a_double_click_on_plain_text_selects_the_word` presses with counts 1 and 2. Delete its `set_clock`.
- `a_double_click_on_a_tag_follows_on_the_first_click_only` keeps `set_clock` (the follow guard still reads the clock), and presses with counts 1, 2 and 3.
- `ui_tests.rs:2226` `a_read_only_double_click_on_a_tag_follows_once` presses with counts 1 and 2.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui facet_tests`. Expected: the new tests fail.
- [ ] Step 3: Change `read_only_press` and pass the count from `pointer_down`.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui facet_tests ui_tests`. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat(gui): triple-click and unit drag in read-only views`.

### Task 6: The hand cursor follows the modifier

Files:
- Modify: `gui/src/editor_element.rs`: `prepaint` near line 1140, which inserts `target_hitboxes`
- Modify: `gui/src/editor_view/painted.rs`: a `hand: bool` field on the painted frame
- Modify: `gui/src/workspace.rs`: the `window-frame` div in `impl Render for Workspace`, and a `primary_held: Rc<Cell<bool>>` field

Interfaces:
- Produces: `pub(crate) fn hand_over_targets(read_only: bool, primary_held: bool, find_bar_open: bool) -> bool` in `editor_element.rs`. It returns `read_only || (primary_held && !find_bar_open)` (decisions 11, 12, 13).

Rules:
- `primary_held` is `input::mods(&window.modifiers()) == keymap::primary(cx)`, the same test as `pointer_down`.
- `prepaint` inserts the target hitboxes only when `hand_over_targets(..)` is true, and records the result in the painted frame's `hand`. The remote placeholder buttons keep the hand always (decision 14), so `show_hand_over` does not change.
- The workspace root div gets `.on_modifiers_changed(..)`. It computes `primary_held` from the event's modifiers and calls `window.refresh()` only when the value differs from the one in the `Rc<Cell<bool>>`.

- [ ] Step 1: Write the failing tests.

```rust
#[test]
fn the_hand_shows_over_a_target_only_when_a_click_there_follows() {
    assert!(!hand_over_targets(false, false, false), "editable, no modifier");
    assert!(hand_over_targets(false, true, false), "editable, modifier held");
    assert!(!hand_over_targets(false, true, true), "find bar open");
    assert!(hand_over_targets(true, false, false), "read-only");
}
```

In `follow_tests.rs`, add `holding_the_modifier_turns_on_the_hand_with_no_mouse_move`: render a frame, and `painted.hand` is false. Call `window.change_modifiers(primary)`, and `painted.hand` is true. Release the modifier, and it is false again.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui hand`. Expected: the build fails.
- [ ] Step 3: Add `hand_over_targets`, the `hand` field, the hitbox condition and the root listener.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui hand follow_tests`. Expected: all pass.
- [ ] Step 5: Hand check. Run the GUI on a note with a link. Hover the link: the I-beam shows. Press Cmd (Ctrl on Linux) without moving: the hand shows. Release it: the I-beam comes back. Open the find bar and hold Cmd over the link: no hand. Report the result. If you cannot run the GUI, say so, and leave the check to the user.
- [ ] Step 6: Stop at a commit point and report it. Suggested message: `feat(gui): the hand shows over a link only while Cmd is held`.

### Task 7: User docs and the full gate set

Files:
- Modify: `docs/content/using-kimun/desktop-app.md`: line 111 (links), line 118 (footnote peek), line 198 (remote image). Add a short passage on double-click and triple-click selection, and on Down on the last row and Up on the first row.
- Modify: `docs/content/using-kimun/facet-view.md` line 74: add the triple-click and the drag by words and lines.
- Modify: `docs/content/using-kimun/tui.md`: near line 71, add that Down on the last row goes to the end of the note and Up on the first row goes to the start, outside vim mode.

Copy to use, in the docs' own style:
- desktop-app.md, links: "Hold `Ctrl` (`Cmd` on macOS) and click a link to open it. A double-click selects a word, and a triple-click selects the whole line."
- desktop-app.md, peek: "Open it as you follow a link: hold `Ctrl` (`Cmd` on macOS) and click the marker, or put the cursor on it and press `Ctrl+Enter` (`Cmd+Enter` on macOS)."
- desktop-app.md, remote image: "Hold `Ctrl` (`Cmd` on macOS) and click a remote image, or press `Ctrl+Enter` on its line, to open the address in your browser."
- desktop-app.md, pointer: "The mouse pointer over a link is a pointing hand only while you hold `Ctrl` (`Cmd` on macOS)."
- Edges, both apps: "Outside vim mode, `Down` on the last line moves the cursor to the end of the note, and `Up` on the first line moves it to the start. With `Shift`, the selection grows to the same place."

- [ ] Step 1: Edit the three doc files with this copy.
- [ ] Step 2: Search the docs for a double-click follow in the GUI: `rtk proxy grep -rn -i "double-click" docs/content`. Each hit that describes the GUI editor must now describe selection. The TUI hits stay.
- [ ] Step 3: Run the full gate set from `.github/workflows/check.yml`. Read the file again first, because the list can change. At this date it is: `cargo fmt --all -- --check`, `rtk proxy cargo clippy --workspace --all-targets -- -D warnings`, `rtk proxy cargo clippy -p kimun-notes --features embeddings --all-targets -- -D warnings`, `cargo check --profile bench --workspace --all-targets`, `cargo doc --no-deps --workspace`, `rtk proxy cargo nextest run --workspace --no-fail-fast`, `bash .github/scripts/check-logic-layer.sh`, `python3 .github/scripts/check-host-fs.py`, `python3 .github/scripts/check-design-records.py`, `python3 .github/scripts/check-agent-guidance.py`, `python3 -m unittest discover -s .github/scripts`, and the zola build of `docs/`. Expected: all pass. If one GUI test fails, run it again alone before you debug it.
- [ ] Step 4: Stop at a commit point and report it, with the gate results. Suggested message: `docs: click selection, Cmd+click follow and edge arrows`.

## Self-review record

- Spec coverage: goals 1 and 2 are in Tasks 1, 2, 4 and 5. Goal 3 is in Task 4. Goal 4 is in Task 6. Goal 5 is in Task 3. Decisions 1 to 5 are in Tasks 1, 2 and 4. Decisions 6 to 8 are in Tasks 2 and 4. Decision 9 is in Tasks 1 and 2. Decisions 10 to 14 are in Tasks 4 and 6. Decisions 15 and 16 are in Task 5. Decisions 17 and 18 are in Task 2. Decisions 19 to 23 are in Tasks 1 and 3. Decisions 24 and 25 were done in the spec step. Decision 26 is in Task 7.
- Names used across tasks: `ClickUnit`, `unit_span`, `drag_span`, `word_at`, `press_with_count`, `select_span`, `move_to_text_edge`, `plain_count`, `count_base`, `hand_over_targets`.

## Amendment, 2026-12-10: how Task 3 finds the edge line

Task 3 said that a cursor that stays put on Up or Down is on the edge line. That test is not exact. A goal column left from an earlier Up or Down can move the cursor along the edge line, and then the rule misses the edge. The build tests the drawn line instead. Before the move, the editor reads the drawn line of the cursor through the new `EditorDisplay::cursor_drawn_row`. If the cursor is on the same logical row and the same drawn line after the move, it was on the edge line. The logical row is needed too, because Up into a folded frontmatter block lands on a hidden row, and a hidden row reports the drawn line below it. With a stale layout, the editor compares the logical row alone. The rule, the vim skip and the cleared goal column do not change.

The vim edge test is in the `tests` module of `tui/src/logic/editor/editor.rs`, not in `vim_tests.rs`. The tests in `vim_tests.rs` drive `VimEngine` alone, and the edge rule lives in `Editor`.

## Amendment, 2026-12-10: Task 4 leaves `ClickRun` to Task 5

Task 4 said to delete `ClickRun`, its tests and the field `clicks`. The read-only press still uses them until Task 5 moves it to the platform count. So Task 4 removes only the editable uses. Task 5 deletes `ClickRun`, its tests, the field and the `clicks.end()` call in `keys.rs`.

The test helper for the primary modifier is `follow_tests::primary()`, which returns Ctrl. The test harness installs the Linux keymap on every OS, so `Modifiers::secondary_key` would give the wrong key on macOS.

## Amendment, 2026-12-10: Task 6 reads the hand from `hand_areas`

Task 6 said to add a `hand: bool` field to the painted frame. The painted frame already keeps `hand_areas` for tests, and `Painted::hand_at` reads it. So `prepaint` drops the target cells from both `hand_areas` and the target hitboxes when `hand_over_targets` is false, and the tests call `hand_at`. No `hand` field is added. The remote placeholder buttons stay in `hand_areas` always.
