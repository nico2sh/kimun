# Ask view layout implementation plan

> For agentic workers: REQUIRED SUB-SKILL: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: move the commands of the desktop Ask view next to the objects that they change, and make the answers easier to read.

Architecture: the change is in the desktop app (`gui/`) only. The slot menu is the `⋯` in a slot header. It gets a hook for items of the view, and a shared Zoom item for every view. The Ask view loses its actions row. Each answered turn gets a footer, and the view commands move to the slot header and its menu.

Tech stack: Rust, GPUI and gpui-kit 0.12 (`gpui_kit::component`), the shared Ask logic in `kimun_notes::ask` (crate `tui`).

Spec: `design/specs/2026-12-01-ask-view-layout-design.md`. Read it before you start. Its decision numbers are quoted below as "spec 1" to "spec 10".

## Global constraints

- Do not change the terminal app (`tui/`). Do not change the shared Ask strings in `kimun_notes::ask`. New desktop strings live in `gui/src/workspace/ask.rs` as `pub(crate) const`.
- Colors come from `crate::theme`, never from literals. Sizes come from rem helpers.
- Every new interactive element has a stable element id, `.test_support()`, a role and an accessible name, as the present code does.
- Button variants: footer and empty-state buttons are `.ghost().small()`. The header button is `.ghost().xsmall()`, like the `⋯` beside it. Only Send and the card's apply button are `.primary()`.
- Exact copy, from the spec:
  - Footer: `Copy`, `Save as note`, `Regenerate`, `{n} sources` (and `1 source`).
  - Answer menu: `Copy selection`, `Copy answer`, `Save as note`, `Regenerate`.
  - Slot menu: `New conversation`, `Ingest…`, `Lint wiki`, `Zoom`, `Leave zoom`, `Move view…`, `Close slot`.
  - Empty thread: `Ask a question about your notes. Answers cite the notes they come from.`, buttons `Ingest a page or note` and `Lint wiki`.
  - Pending: `Thinking…`. Retry button: `Retry`. Back button: `Back to answers`.
  - Composer placeholder: `Ask a question, or type ingest and a URL`. No server: `Ask needs a server with a model. Set one up in Preferences, Server.`
  - Card: `Apply {n} changes`, `Apply 1 change`, `Applying…`, `Dismiss`, heading `Proposed changes`.
  - Undo toast: `Conversation cleared`, button `Undo`.
- Undo lifetime is `update::ACTION_TOAST_LIFETIME` (10 seconds), the lifetime that action toasts already use.
- Run the seven CI gates from `.github/workflows/check.yml` before you report a task done. The commands are in the last task.

## Decisions this plan adds to the spec

- The editor groups stay out of the shared Zoom item (spec open item). Their header menu is the note menu, which has its own layout items, and the zoom chord works there.
- The `N sources` button needs a per-turn id, so the id becomes `ask-sources-toggle-{id}` (`sources_toggle_id(id)`). The spec asked to keep `ask-sources-toggle`. That is not possible with one button per turn.
- The header button tooltip says `New conversation` only. Leader chords show in the palette, and the slot header has no format for a key sequence.
- The no-server text is fixed. The Send tooltip keeps the exact reason from `rag_caps::ask_unavailable_message`, as now.
- A selection copied from a list line copies the item text without its marker. `Copy answer` keeps copying the raw answer, markers included.

## Review focus

1. A slot menu opened on a view with no items of its own must look the same as before, plus the Zoom item. Test: `files_slot_menu_is_zoom_move_close`.
2. A footer click on a turn that is not selected must act on that turn, not on the selected one. Test: `footer_copy_copies_its_own_turn`.
3. Undo after the user sent a new question must do nothing, and must not mix two threads. Test: `undo_after_a_new_question_does_nothing`.
4. New on an empty thread must not show an undo toast. Test: `new_on_an_empty_thread_offers_no_undo`.
5. A line that starts with `*` for emphasis (`*really* good`) must not become a bullet. Test: `emphasis_at_line_start_is_not_a_bullet`.

---

### Task 1: The slot menu hook and the shared Zoom item

Files:
- Create: `gui/src/workspace/view_menu.rs`
- Create: `gui/src/workspace/view_menu_tests.rs`
- Modify: `gui/src/workspace/tree_view.rs:1990-2025` (the `dropdown_menu_with_anchor` builder)
- Modify: `gui/src/workspace.rs` (declare the two modules)
- Modify: `gui/src/workspace/drop_tests.rs:698-709` (`close_from_menu`)

Interfaces:
- Produces, in `view_menu.rs`:
  - `pub(crate) const ZOOM_ITEM: &str = "Zoom";` and `pub(crate) const LEAVE_ZOOM_ITEM: &str = "Leave zoom";`
  - `pub(crate) type SlotMenuRun = Rc<dyn Fn(&mut Workspace, SlotId, &mut Window, &mut Context<Workspace>)>;`
  - `pub(crate) struct SlotMenuItem { pub(crate) label: SharedString, pub(crate) enabled: bool, pub(crate) chord: Option<SharedString>, pub(crate) run: SlotMenuRun }`
  - `pub(crate) enum SlotMenuEntry { Item(SlotMenuItem), Separator }`
  - `impl Workspace { pub(crate) fn slot_menu_entries(&self, slot: SlotId, view: DrawerView, cx: &App) -> Vec<SlotMenuEntry> }`
  - `impl Workspace { pub(crate) fn view_menu_items(&self, view: DrawerView, cx: &App) -> Vec<SlotMenuItem> }`, which returns an empty list for every view in this task. Task 3 fills it for Ask.

Order of `slot_menu_entries`: first the items of `view_menu_items`. If that list is not empty, a `Separator` follows. Then come Zoom, `Move view…` and `Close slot`. If `self.layout.zoomed() == Some(Leaf::Slot(slot))`, the Zoom label is `Leave zoom`. Else it is `Zoom`. Its chord is `keymap::active(cx).chord_for(&ActionShortcuts::ToggleZoom)`. Its run focuses the slot (`focus_slot`) and then calls `toggle_zoom`. `Close slot` keeps its present enabled rule (`!layout.last_on_side(slot)`).

- [ ] Step 1: Write the failing tests in `view_menu_tests.rs`, with the shell helpers of `drop_tests.rs` (`open_shell`, `stacked_left_and_outline_right`).

```rust
fn labels(entries: &[SlotMenuEntry]) -> Vec<String> // "—" for a Separator

#[gpui_kit::test]
fn files_slot_menu_is_zoom_move_close(cx) {
    // entries for DrawerView::Files
    assert_eq!(labels(&entries), ["Zoom", "Move view…", "Close slot"]);
}

#[gpui_kit::test]
fn the_zoom_item_zooms_its_slot_and_then_reads_leave_zoom(cx) {
    // click the slot ⋯ of Find, press down then enter
    assert_eq!(zoomed, Some(Leaf::Slot(find_slot)));
    assert_eq!(labels(&entries_for_find)[0], "Leave zoom");
    // pick it again
    assert_eq!(zoomed, None);
}
```

- [ ] Step 2: Run `cargo test -p kimun-gui view_menu_tests`. Expected: FAIL, because `slot_menu_entries` does not exist.
- [ ] Step 3: Add `view_menu.rs` with the interfaces above. In `tree_view.rs`, build the dropdown from `slot_menu_entries`: a `Separator` becomes `menu.separator()`. An item becomes a `PopupMenuItem::element`. It draws the label on the left and the chord on the right in `theme::muted`. Give it `.accessibility_label(label)`, `.disabled(!enabled)`, and an `on_click` that calls `run` on the workspace. As in the present code, compute the entries at menu open, not in each frame.
- [ ] Step 4: Change `close_from_menu` in `drop_tests.rs` so that it presses `down` once for each item up to and including `Close slot`. Count the position from `slot_menu_entries`, without separators.
- [ ] Step 5: Run `cargo test -p kimun-gui view_menu_tests drop_tests zoom_tests`. Expected: PASS.
- [ ] Step 6: Commit: `feat(gui): a view can add items to its slot menu, and every slot menu has Zoom`.

### Task 2: The turn footer and the answer menu

Files:
- Create: `gui/src/workspace/ask_footer.rs`
- Modify: `gui/src/workspace/ask.rs` (`render_turn`, `selection_menu`, `render_sources_toggle`, constants at lines 129-245)
- Modify: `gui/src/workspace/ask_tests.rs`, `gui/src/workspace/ask_sources_tests.rs`

Interfaces:
- Consumes: `AskView::select_turn(&mut self, id: u64, cx)`, `AskEvent::{Copy, Save}`, `AskView::regenerate`, `AskView::toggle_sources`.
- Produces, in `ask.rs`:
  - `pub(crate) fn footer_copy_id(id: u64) -> SharedString` (`ask-copy-{id}`), `footer_save_id` (`ask-save-{id}`), `footer_regenerate_id` (`ask-regenerate-{id}`), `sources_toggle_id` (`ask-sources-toggle-{id}`). They replace `COPY_ID`, `SAVE_ID`, `REGENERATE_ID` and `SOURCES_TOGGLE_ID`.
  - `pub(crate) const COPY_SELECTION: &str = "Copy selection";`, `COPY_ANSWER: &str = "Copy answer";`
  - `pub(crate) fn sources_label(n: usize) -> SharedString`: `1 source`, else `{n} sources`.
- Produces, in `ask_footer.rs`: `impl AskView { pub(super) fn render_footer(&self, turn: &Turn, cx: &mut Context<Self>) -> AnyElement }` and `pub(super) fn answer_menu(view: WeakEntity<AskView>, id: u64) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static`.

The footer shows on every turn with `TurnStatus::Done`, under the card. Each button first calls `select_turn(id)` and then runs its command. Regenerate keeps `actions.regenerate` and `regenerate_tip`. If `has_sources(turn)` is false, the sources button does not show. It keeps `aria_expanded(self.sources_open && selected)` and the tooltip `Sources (s)`. The answer menu selects turn `id` first in each handler. If the selection is empty, `Copy selection` is off.

- [ ] Step 1: Write the failing tests in `ask_tests.rs`.

```rust
#[gpui_kit::test]
fn every_answered_turn_has_a_footer(cx) {
    // ask "one?" and "two?"
    for id in turn_ids { assert!(label(&s, footer_copy_id(id), cx).is_some()); }
    assert_eq!(label(&s, sources_toggle_id(first), cx).as_deref(), Some("1 source"));
}

#[gpui_kit::test]
fn footer_copy_copies_its_own_turn(cx) {
    // stub replies "first [1]." then "second [1]."; the second is selected
    click(&s, footer_copy_id(first), cx);
    assert_eq!(selected(&s, cx).as_deref(), Some("one?"));
    assert_eq!(clipboard, "first."); // copy_text strips citations
}

#[gpui_kit::test]
fn the_answer_menu_names_copy_selection_and_the_turn_commands(cx) {
    // right-click the answer of the first turn
    assert_eq!(menu_labels, ["Copy selection", "Copy answer", "Save as note", "Regenerate"]);
    assert_eq!(selected(&s, cx).as_deref(), Some("one?"));
}
```

- [ ] Step 2: Run `cargo test -p kimun-gui ask_tests`. Expected: FAIL, because the footer ids do not exist.
- [ ] Step 3: Add `ask_footer.rs`. Call `render_footer` at the end of `render_turn` for a done turn. Replace `.context_menu(selection_menu)` with `.context_menu(answer_menu(weak, id))`. Delete `render_sources_toggle` and `SOURCES_KEY`. Leave the actions row in place. Task 3 removes it.
- [ ] Step 4: Update the present tests that use `COPY_ID`, `SAVE_ID`, `REGENERATE_ID` or `SOURCES_TOGGLE_ID` to use the footer id of the turn that they meant. That turn was the selected one.
- [ ] Step 5: Run `cargo test -p kimun-gui ask`. Expected: PASS.
- [ ] Step 6: Commit: `feat(gui): each Ask answer has its own Copy, Save, Regenerate and sources buttons`.

### Task 3: The Ask header button and slot menu items, and the actions row removed

Files:
- Modify: `gui/src/workspace/view_menu.rs` (`view_menu_items` for `DrawerView::Ask`)
- Modify: `gui/src/workspace/tree_view.rs` (the slot header strip, beside the `⋯`)
- Modify: `gui/src/workspace/ask.rs` (`render_actions`, `render_back_header`, `render_zoom_button`, `render_thread`, `AskEvent::ToggleZoom`)
- Modify: `gui/src/workspace/ask_tests.rs`, `gui/src/workspace/view_menu_tests.rs`

Interfaces:
- Consumes: `SlotMenuItem` and `view_menu_items` (Task 1). `Workspace::ask_step(AskStep::{New, Ingest, Lint}, window, cx)`. `AskView::actions(cx) -> Actions` with its fields `new`, `new_tip`, `run`, `run_tip`. `AskView::wiki`.
- Produces:
  - `pub(crate) const NEW_ITEM: &str = "New conversation";`, `INGEST_ITEM: &str = "Ingest…";`, `LINT_ITEM: &str = "Lint wiki";` in `view_menu.rs`.
  - `pub(crate) fn wiki(&self) -> bool` on `AskView`.
  - `impl Workspace { pub(super) fn view_header_button(&self, view: DrawerView, cx: &mut Context<Self>) -> Option<AnyElement> }` in `view_menu.rs`. It returns the New button for Ask and `None` for every other view.

The New button keeps the element id `ask-new` (`NEW_ID`). It is `Button::new(NEW_ID).ghost().xsmall().icon(IconName::Plus)` with the tooltip `New conversation`. If it is off, the tooltip is `new_tip`. Ask items in the menu, each with its enabled flag:

- `New conversation`, `actions.new`
- `Ingest…`, `actions.run`
- `Lint wiki`, `actions.run`. If `wiki()` is false, this item is absent.

- [ ] Step 1: Write the failing tests.

```rust
// view_menu_tests.rs
#[gpui_kit::test]
fn ask_slot_menu_adds_its_items_above_the_shared_ones(cx) {
    // plain vault
    assert_eq!(labels, ["New conversation", "Ingest…", "—", "Zoom", "Move view…", "Close slot"]);
    // wiki vault (ready_with(.., true))
    assert_eq!(labels[..3], ["New conversation", "Ingest…", "Lint wiki"]);
}

// ask_tests.rs
#[gpui_kit::test]
fn the_ask_view_has_no_actions_row(cx) {
    assert!(label(&s, LINT_ID, cx).is_none());
    assert!(label(&s, INGEST_ID, cx).is_none());
    assert!(label(&s, ZOOM_ID, cx).is_none());
    assert!(label(&s, NEW_ID, cx).is_some()); // in the slot header
}
```

- [ ] Step 2: Run `cargo test -p kimun-gui view_menu_tests ask_tests`. Expected: FAIL.
- [ ] Step 3: Fill `view_menu_items` for Ask. Draw `view_header_button` in the slot header strip, left of the `⋯`. Like the `⋯`, its press must not start a header drag (`super::chrome::stop_press`). Delete `render_actions`, `render_zoom_button`, `AskEvent::ToggleZoom` and its handler. The drill-in header keeps only the back button. Delete the constants `LINT_ID`, `INGEST_ID` and `ZOOM_ID` once Task 4 owns the empty-state ids. Until then, keep them for the tests in this step.
- [ ] Step 4: Change the present tests that clicked the row's New, Lint wiki, Ingest or Zoom. New clicks `NEW_ID` in the header. Lint and Ingest use the slot menu. Zoom uses the `alt-m` chord (`ZOOM` in `ask_tests.rs`).
- [ ] Step 5: Run `cargo test -p kimun-gui`. Expected: PASS.
- [ ] Step 6: Commit: `feat(gui): Ask view commands move to the slot header and its menu`.

### Task 4: The empty thread and the copy

Files:
- Modify: `gui/src/workspace/ask.rs` (`render_thread`, `render_turn`, `render_composer`, `render_back_header`, `AskView::new`, `set_client`, constants)
- Modify: `gui/src/workspace/ask_tests.rs`

Interfaces:
- Produces, in `ask.rs`:
  - `pub(crate) const EMPTY_INTRO: &str`, `EMPTY_INGEST_ID: &str = "ask-empty-ingest"`, `EMPTY_LINT_ID: &str = "ask-empty-lint"`, `EMPTY_ID: &str = "ask-empty"`.
  - `pub(crate) const NO_SERVER: &str`, `COMPOSER_PLACEHOLDER: &str`.
  - `pub(crate) const THINKING: &str = "Thinking…";`
  - `pub(crate) fn retry_id(id: u64) -> SharedString` (`ask-retry-{id}`).
  - `AskEvent::Lint` and the present `AskEvent::Ingest`, emitted by the empty-state buttons. The workspace answers them with `ask_step(AskStep::Lint)` and `ask_step(AskStep::Ingest)`.
- Removes: `COMPOSER_LABEL_ID`, `COMPOSER_DISABLED`, `RETRY_HINT`, the `✗ ` prefix. `COMPOSER_TITLE` stays as the accessible name of the input.

If `thread.turns()` is empty, the empty block shows. With a client, it shows `EMPTY_INTRO` in `theme::muted` and the starter buttons. If `wiki` is false, the Lint button is absent. Without a client, it shows `NO_SERVER` and no buttons. The composer placeholder is `COMPOSER_PLACEHOLDER`, set in `InputState::new(..).placeholder(..)`. If the client goes away, set the placeholder to `NO_SERVER` with the placeholder setter of the input state. If the client returns, set it back. If gpui-kit 0.12 has no setter, keep `COMPOSER_PLACEHOLDER` and rely on the empty block and the Send tooltip. The failed turn shows the message in `theme::error`. Under it is a `Retry` ghost button with the tooltip `Retry (r)`. The button selects the turn and calls `regenerate`.

- [ ] Step 1: Write the failing tests.

```rust
#[gpui_kit::test]
fn an_empty_thread_explains_ask_and_offers_ingest(cx) {
    assert_eq!(label(&s, EMPTY_ID, cx).as_deref(), Some(EMPTY_INTRO));
    assert!(label(&s, EMPTY_INGEST_ID, cx).is_some());
    assert!(label(&s, EMPTY_LINT_ID, cx).is_none()); // plain vault
}

#[gpui_kit::test]
fn an_empty_thread_in_a_wiki_offers_lint(cx) { /* ready_with(.., true) */ }

#[gpui_kit::test]
fn an_empty_thread_without_a_server_says_how_to_get_one(cx) {
    status(&s, SEARCH_ONLY, cx);
    assert_eq!(label(&s, EMPTY_ID, cx).as_deref(), Some(NO_SERVER));
    assert!(label(&s, EMPTY_INGEST_ID, cx).is_none());
}

#[gpui_kit::test]
fn a_failed_turn_has_a_retry_button(cx) {
    // as a_failure_shows_and_regenerate_retries, but click retry_id(id)
    assert_eq!(label(&s, turn_status_id(id), cx).as_deref(), Some("the model is asleep"));
}
```

- [ ] Step 2: Run `cargo test -p kimun-gui ask_tests`. Expected: FAIL.
- [ ] Step 3: Build the empty block, the new copy, the Retry button and `Back to answers`. Delete the composer label element. Then delete the `LINT_ID`, `INGEST_ID` and `ZOOM_ID` constants that Task 3 kept.
- [ ] Step 4: Change `a_failure_shows_and_regenerate_retries` and the composer label tests to the new strings.
- [ ] Step 5: Run `cargo test -p kimun-gui ask`. Expected: PASS.
- [ ] Step 6: Commit: `feat(gui): Ask explains itself when empty, and a failed turn has Retry`.

### Task 5: Selection and emphasis

Files:
- Modify: `gui/src/workspace/ask.rs` (`render_turn`, `render_thread`)
- Modify: `gui/src/workspace/ask_tests.rs`

Interfaces:
- Produces: `pub(crate) fn turn_question_id(id: u64) -> SharedString` (`ask-question-{id}`).

The turn block has no fill. If the turn is selected, the question line gets `theme::selected_background`, with `rounded_md`, `px_1` and `-mx_1`. The text then stays in place. The question uses `theme::foreground` and `FontWeight::SEMIBOLD`. The turn list gap grows from `gap_1` to `gap_4`. Inside a turn, keep `gap_1`.

- [ ] Step 1: Write the failing test. Look up the `turn_question_id(id)` element and assert that its background is the selected background, and that the turn element has none. Use the element inspection helpers that `ask_tests.rs` already uses for `bounds`. If the test window exposes no style, assert with `window.find(..).selected()` on the question element and drop the background check.
- [ ] Step 2: Run it. Expected: FAIL.
- [ ] Step 3: Move `aria_selected` and the fill to the question line. Keep `role(Role::ListItem)` on the turn.
- [ ] Step 4: Run `cargo test -p kimun-gui ask`. Expected: PASS.
- [ ] Step 5: Commit: `style(gui): the selected Ask turn marks its question only`.

### Task 6: The Action group card

Files:
- Modify: `gui/src/workspace/ask.rs` (`render_card`)
- Modify: `gui/src/workspace/ask_tests.rs`

Interfaces:
- Consumes: `ActionGroup::items`, `item.ticked`, `GroupState`, `self.turns_focus`.
- Produces: `pub(crate) fn apply_label(ticked: usize) -> SharedString`: `Apply 1 change`, else `Apply {n} changes`. `pub(crate) const APPLYING: &str = "Applying…";`

The apply button keeps the id `card_confirm_id(id)`. If no item is ticked, it is off. In `GroupState::Running`, both buttons draw and are off, and the apply button reads `APPLYING`. The digit hints need `selected && self.turns_focus.is_focused(window)`. Otherwise they do not draw. `render_card` needs `window` for this. Pass it down from `render`, or compute the focus flag once in `render` and pass it as a `bool`.

- [ ] Step 1: Write the failing tests.

```rust
#[test]
fn apply_label_counts_the_ticked_changes() {
    assert_eq!(apply_label(1), "Apply 1 change");
    assert_eq!(apply_label(3), "Apply 3 changes");
}

#[gpui_kit::test]
fn the_apply_button_follows_the_ticks(cx) {
    // Stub::proposing(two creates, 0)
    assert_eq!(label(&s, card_confirm_id(id), cx).as_deref(), Some("Apply 2 changes"));
    click(&s, card_row_id(id, 0), cx);
    assert_eq!(label(&s, card_confirm_id(id), cx).as_deref(), Some("Apply 1 change"));
}

#[gpui_kit::test]
fn digit_hints_show_only_with_the_keyboard_on_the_turns(cx) {
    // composer focused: no "1"; press escape: "1" shows
}
```

- [ ] Step 2: Run them. Expected: FAIL.
- [ ] Step 3: Change `render_card`.
- [ ] Step 4: Change the present card tests that look for `Confirm` or `Running`.
- [ ] Step 5: Run `cargo test -p kimun-gui ask`. Expected: PASS.
- [ ] Step 6: Commit: `feat(gui): the Ask card says how many changes it applies`.

### Task 7: Undo for New conversation

Files:
- Modify: `gui/src/workspace/ask.rs` (`AskView::clear`, `AskView::send`, `Workspace::enter_ask`)
- Modify: `gui/src/workspace.rs` (make `remove_flash` `pub(super)`)
- Modify: `gui/src/workspace/ask_tests.rs`

Interfaces:
- Consumes: `Workspace::flash_with_action(text, ToastAction::new(label, run), cx)`, `Workspace::remove_flash`.
- Produces:
  - `pub(crate) const CLEARED: &str = "Conversation cleared";` and `UNDO: &str = "Undo";`
  - `AskView::clear(&mut self, cx) -> bool`. The result tells whether the thread had turns.
  - `AskView::restore(&mut self, cx) -> bool`. The result tells whether a cleared thread came back.
  - A field `cleared: Option<(Thread, HashMap<u64, DrawnAnswer>)>` on `AskView`.

If the thread has turns, `clear` moves the thread and the drawn answers into `cleared` with `std::mem::take`. If it has none, `clear` does nothing. It replaces any older `cleared`. `send` and every other path that starts a turn (`lint`, `ingest`) set `cleared` to `None`. `restore` swaps `cleared` back, closes the sources part and selects the last turn. In `enter_ask`, `AskThen::New` shows the toast. If `clear` returned false, it shows none. The toast's run calls `restore` and then `remove_flash(CLEARED)`.

- [ ] Step 1: Write the failing tests.

```rust
#[gpui_kit::test]
fn undo_brings_the_cleared_conversation_back(cx) {
    ask(&s, &rt, "why?", cx);
    click(&s, NEW_ID, cx);
    assert!(turn_ids(&s, cx).is_empty());
    run_toast_action(&s, CLEARED, cx); // see the update toast tests for the helper
    assert_eq!(selected(&s, cx).as_deref(), Some("why?"));
}

#[gpui_kit::test]
fn undo_after_a_new_question_does_nothing(cx) {
    // ask, New, ask "other?", then run the toast action
    assert_eq!(questions, ["other?"]);
}

#[gpui_kit::test]
fn new_on_an_empty_thread_offers_no_undo(cx) {
    click(&s, NEW_ID, cx);
    assert!(!toast_shown(&s, CLEARED, cx));
}
```

- [ ] Step 2: Run them. Expected: FAIL.
- [ ] Step 3: Change `clear`, add `restore`, clear `cleared` on every turn start, and show the toast in `enter_ask`.
- [ ] Step 4: Run `cargo test -p kimun-gui ask`. Expected: PASS.
- [ ] Step 5: Commit: `feat(gui): New conversation can be undone`.

### Task 8: Bullets and hanging indents in answers

Files:
- Modify: `gui/src/workspace/ask.rs` (`DrawnLine`, `answer_lines`, `render_answer`)
- Modify: `gui/src/workspace/ask_tests.rs`

Interfaces:
- Produces:
  - `pub(crate) enum ListMarker { Bullet, Number(SharedString) }`. The number keeps its text, for example `3.`.
  - A field `pub(crate) list: Option<(ListMarker, usize)>` on `DrawnLine`. The `usize` is the depth, from 0.
  - `fn list_marker(text: &str) -> Option<(ListMarker, usize, usize)>`: the marker, the depth, and the byte length of the prefix to cut.

Only `LineKind::Normal` lines are checked. A prefix is leading spaces, then `-`, `*` or `+`, or digits and `.` or `)`, then one space. The depth is the leading spaces divided by 2. `answer_lines` cuts the prefix from `text` and moves every range in `runs` and `citations` back by the cut length. A run that starts inside the prefix means that the marker was emphasis, not a list. In that case leave the line as it is. `render_answer` draws a list line as a row of two cells. The first cell has a fixed width and holds the marker: `•` for a bullet, or the number. Its left padding is the depth times one step. The second cell holds the text, with `flex_1` and `min_w_0`. A wrapped line then stays under the text.

- [ ] Step 1: Write the failing tests.

```rust
#[test]
fn a_dash_item_becomes_a_bullet_with_its_ranges_moved() {
    let lines = answer_lines("- In March [4].");
    assert_eq!(lines[0].text.as_ref(), "In March [4].");
    assert_eq!(lines[0].list, Some((ListMarker::Bullet, 0)));
    assert_eq!(lines[0].citations, [(9..12, 4)]);
}

#[test]
fn a_nested_numbered_item_keeps_its_number_and_depth() {
    let lines = answer_lines("1. one\n   2. two");
    assert_eq!(lines[1].list, Some((ListMarker::Number("2.".into()), 1)));
}

#[test]
fn emphasis_at_line_start_is_not_a_bullet() {
    let lines = answer_lines("*really* good");
    assert_eq!(lines[0].list, None);
}
```

- [ ] Step 2: Run `cargo test -p kimun-gui answer_lines a_dash_item a_nested emphasis_at`. Expected: FAIL.
- [ ] Step 3: Add `list_marker`, the field and the drawing.
- [ ] Step 4: Run `cargo test -p kimun-gui ask`. Expected: PASS. Make sure that `an_answer_is_drawn_from_the_editors_markdown_model` still passes, and change it only where it asserted a literal `- `.
- [ ] Step 5: Commit: `feat(gui): Ask answers draw list items with bullets`.

### Task 9: Docs and the full gate

Files:
- Modify: `docs/content/using-kimun/desktop-app.md:199-232` (the Ask actions section)
- `CONTEXT.md`: the plan expects no change. If a term changes, change it there too.

- [ ] Step 1: Rewrite the docs section for the new layout. Each answer has Copy, Save as note, Regenerate and a sources button under it, and the same items in its right-click menu. The `+` in the Ask header starts a new conversation, and `Undo` in the message brings the old one back. The `⋯` menu holds New conversation, Ingest…, Lint wiki and Zoom. The card button now reads `Apply N changes`. Replace "The Ask header has two buttons" with the menu and the empty-thread buttons. Keep the leader chords, the palette rows and the busy message as they are. Follow the plain-English rules of the docs.
- [ ] Step 2: Add one sentence about the shared Zoom item to the zoom paragraph near line 22: every view's `⋯` menu also has Zoom.
- [ ] Step 3: Run the seven gates. All must pass.

```bash
cargo fmt --all -- --check
grep -rn --include='*.rs' -E '\bcrate::' tui/src/ropetext tui/src/server_client \
  | grep -vE '^[^:]+:[0-9]+: *//' | grep -vE '\bcrate::(ropetext|server_client)::'
python3 .github/scripts/check-host-fs.py
cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test --workspace
```

Expected: the boundary grep prints nothing, and every other command exits with 0. A GUI test that fails once under load can be a known flake. Run it again alone before you debug it.

- [ ] Step 4: Commit: `docs: the desktop Ask layout`.

### Hand check (owner)

The tests run headless. The owner checks these by hand in the real app at the default slot width, in light and dark themes:

- The footer reads as quiet and does not compete with the answer.
- The question fill is visible but quiet.
- The `+` in the slot header is clear next to `⋯`.
- The empty thread reads well, and the starter buttons work.
- The undo toast shows and works.
- The list bullets line up, and wrapped items hang under their text.
