# Zoom return and zoom motion: implementation plan

> For agentic workers: use superpowers:subagent-driven-development or superpowers:executing-plans to build this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking. Do not commit, stage or push. The owner commits.

Goal: when an open in the editor ends a zoom on ASK, the GUI footer shows a `Back to Ask` button. Zoom enter and exit are drawn as a motion.

Architecture: slice 1 adds one session-only record, `ZoomReturn`, owned by the workspace zoom code. One method sets it at the place where a zoom ends because the keyboard went to the editor region. A check on each frame clears it. Slice 2 adds a presence key, `MotionKey::Zoom`, to the motion module. Its frame value moves the zoomed leaf's rectangle, and its content value fades the wide content. The arrangement is drawn under a layer while the motion runs.

Tech stack: Rust, GPUI through `gpui_kit`, the `kimun_notes` logic crate (read only).

Spec: `design/specs/2026-12-06-zoom-return-and-motion-design.md`. Read it with this plan. The amendments are at the end of `design/adr/0053-ask-is-one-view-and-zoom-replaces-taking-over-the-editor.md` and `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`.

## Planner decisions

The owner settled these questions on 2026-12-06, after the spec was approved. They take the place of the spec's text where the two differ.

1. The zoom rectangle uses a presence key, `MotionKey::Zoom`, and not `ValueSpec`. The spec names `sample_values` in `gui/src/workspace/motion/weights.rs`, but that function does not exist, and `ValueSpec` is keyed by layout cells only. A presence key is the recipe in the module doc of `gui/src/workspace/motion.rs`. It gives the reveal order, the reverse from the value on screen and reduced motion with no new code in the store.
2. `Back to Ask` shows whenever the keyboard goes to the editor region and that ends a zoom on ASK. That includes `FocusEditor` and the leader's focus-editor route, which open nothing. The rule lives in one place.
3. "A slot opens or closes" means that the set of drawn slots changes, or that the tree's slots change. A rail click that only changes the view in a slot that is already drawn keeps the button (spec item 8). A rail click or a side toggle that draws a hidden slot removes it.

The developer records decisions 1 and 2 in a dated `As built` note under the matching ADR amendment (tasks 4 and 8).

## Global constraints

- Only the GUI crate (`gui/`) changes. The logic crate (`tui/src/logic/`) and the TUI do not change.
- The `Back to Ask` label is `Back to Ask`. Its accessible name is `Zoom Ask again`. Its element id is its own constant.
- Colors come from the theme (`theme::accent`, `theme::foreground`). Sizes come from shared constants.
- No chord and no palette entry are added. `ToggleZoom` keeps its meaning.
- The zoom motion uses `Speed::Standard` and the reveal order of `crate::motion::timing`.
- Do not change the presence store (`Motion::sample`, `sample_all`, the entry logic) or the ghost cells (`Weights`). If the work needs that, stop and report to the owner.
- ADR text and doc comments: plain English, short sentences, active voice, no semicolons, no em-dashes. No absolute local path in a record.
- Agent reports, task briefs and diffs go to `.superpowers/`, never to `design/`.

## Rules for workers

These rules come from the leader's brief, word for word.

- Do not commit, stage or push. The owner commits. When the work is green, report it.
- Put agent reports, task briefs and diffs in `.superpowers/`, never in `design/`.
- After each fix, run the affected tests at once, and report what you ran for each item.
- Run the full gate set at the end of each slice. Use `rtk proxy` for clippy and tests, because the rtk hook hides their output:

```bash
cargo fmt --all -- --check
python3 .github/scripts/check-host-fs.py
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
rtk proxy cargo test --workspace
```

- Clippy and rustdoc cache their results. Before you trust a green run, touch the sources with `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +`.
- Run `cargo fmt --all -- --check` again last, because a late fix can reflow a line.
- A GUI test sometimes fails under load, and a different test fails each time. If a test fails that has no relation to the change, run it again before you debug it.
- Write ADR text and doc comments in plain English: short sentences, active voice, no semicolons, no em-dashes.
- Write no absolute local path such as `/home/...` into a record.

## Review and report

These rules come from the leader's brief, word for word.

After each slice, have a fresh worker review it against this brief and the two amendments. Give the reviewer the code and the brief, not your conclusions. For each finding, report four parts:

- Likelihood: how often a user meets the case.
- Impact: what the user loses or sees.
- Cost: the surfaces that the fix touches and the rough line count with tests.
- Verdict: fix, document or skip, from the user's point of view.

Fix the findings with a "fix" verdict, and run the affected tests after each one.

Your final report to the owner lists: what you built in each slice, the gate results, the findings and what you did with each, and whether you took the fallback. It also lists the hand checks the owner still needs, because headless tests cannot show motion feel:

1. Zoom ASK and the editor, from a left slot, a right slot and a bottom slot. Look at enter, exit and a quick double toggle.
2. Open a source from a zoomed ASK, then use `Back to Ask`.
3. Watch the ASK sources pane change from drill-in to side pane only at the end of the motion.
4. Turn on reduced motion, and make sure that zoom snaps.

"This brief" means the spec, this plan and its planner decisions.

## Review focus

These cases follow from the spec, but no line of the spec tests them. Each has a test in the task that owns the code.

1. The turn list got the keyboard by a click, not by a key, before the open. `Back to Ask` must give the keyboard back to the turn list (task 3, test `back_to_ask_returns_to_a_clicked_turn_list`).
2. A divider drag, or a window resize that collapses another slot, happens after the open. The button stays, because no slot opened, closed or moved (task 2, test `a_divider_drag_keeps_back_to_ask`).
3. The user opens a second note while the button shows. The button stays and still zooms ASK (task 2, test `a_second_open_keeps_back_to_ask`).
4. `ToggleZoom` on the editor while the button shows. A zoom starts, so the button goes. When that zoom ends, the button does not come back (task 2, test `a_zoom_elsewhere_removes_back_to_ask_for_good`).
5. A quick double `ToggleZoom` during the enter motion. The exit starts from the rectangle on screen, and the view is never drawn twice (task 7, test `a_reverse_mid_motion_starts_from_the_rectangle_on_screen`).

---

## File map

| File | Change |
|---|---|
| `gui/src/workspace/zoom_return.rs` | New. `ZoomReturn` record, `Workspace::end_zoom_for_editor`, `Workspace::back_to_ask`, `Workspace::settle_zoom_return`. |
| `gui/src/workspace/zoom_return_tests.rs` | New. Slice 1 tests. |
| `gui/src/workspace.rs` | Field `zoom_return: Option<ZoomReturn>`, `mod` lines, footer wiring in `render_footer`, `FocusEditor` path unchanged. |
| `gui/src/workspace/tree_view.rs` | `settle_zoom` calls `end_zoom_for_editor`. Slice 2: `refit`, `leaf_visible`, `render_tree`, `render_zoomed`, `render_node_cell`, `SlotContext.zoomed`, cell bounds record. |
| `gui/src/workspace/group.rs` | `focus_group` calls `end_zoom_for_editor`. |
| `gui/src/workspace/note/open.rs` | `open_note_in_new_tab` calls `end_zoom_for_editor`. |
| `gui/src/workspace/reopen.rs` | `leave_vault` clears `zoom_return`. |
| `gui/src/status_row.rs` | `BackToAskSegment`, constants, `Leading.back_to_ask`. |
| `docs/content/using-kimun/desktop-app.md` | One sentence. |
| `gui/src/motion.rs` | Remove `zoom_changed`. |
| `gui/src/workspace/motion.rs` | `MotionKey::Zoom`, `FrameFacts`, `ZoomSnapshot`, zoom spec, per-key snap, weight specs during zoom. |
| `gui/src/workspace/zoom_motion.rs` | New. `ZoomDraw`, `Workspace::zoom_draw`, `Workspace::zoom_as_drawn`, `render_zoom_motion`. |
| `gui/src/workspace/zoom_motion_tests.rs` | New. Slice 2 tests. |
| `gui/src/workspace/motion_tests.rs`, `motion_focus_tests.rs` | Update the tests that rely on the zoom snap. |

---

## Slice 1: Back to Ask

### Task 1: the footer segment

Files:
- Modify: `gui/src/status_row.rs` (constants near line 58, `Leading` near line 166, `render` near line 224, a new `back_to_ask_segment` next to `zoom_segment`)
- Test: `gui/src/workspace/footer_tests.rs`

Interfaces:
- Produces:
  - `pub(crate) const BACK_TO_ASK_ID: &str = "status-back-to-ask";`
  - `pub(crate) const BACK_TO_ASK: &str = "Back to Ask";`
  - `pub(crate) const BACK_TO_ASK_NAME: &str = "Zoom Ask again";`
  - `pub(crate) struct BackToAskSegment<F> { pub(crate) on_click: F }`
  - `Leading<Z, R, B>` gets `pub(crate) back_to_ask: Option<BackToAskSegment<B>>`. `render` takes the third closure type.

- [ ] Step 1: write the failing test `the_back_to_ask_segment_has_its_label_and_name` in `footer_tests.rs`. Render a footer with `zoom: None` and `back_to_ask: Some(..)`. Assert that `BACK_TO_ASK_ID` is drawn, its text is `Back to Ask`, its accessible name is `Zoom Ask again`, and `ZOOM_RESTORE_ID` is not drawn. Render it again with `zoom: Some(..)` and `back_to_ask: None`, and assert the reverse.
- [ ] Step 2: run `rtk proxy cargo test -p kimun-gui --lib footer_tests::the_back_to_ask_segment` and make sure that it fails to compile.
- [ ] Step 3: add the constants, the struct and the field. Draw `back_to_ask_segment` in the same place as `zoom_segment`, with the restore button's style: `theme::accent` text, `theme::foreground` on hover, `Role::Button`, a tooltip `Zoom Ask again`, `.test_support()`. If `zoom` is `Some`, `render` draws the zoom segment. If `zoom` is `None` and `back_to_ask` is `Some`, it draws the `Back to Ask` segment. Update the one caller, `Workspace::render_footer`, with `back_to_ask: None` for now.
- [ ] Step 4: run the test again and make sure that it passes. Run `footer_tests` and `zoom_tests` as a whole.

### Task 2: the `ZoomReturn` record, where it is set and where it is cleared

Files:
- Create: `gui/src/workspace/zoom_return.rs`
- Create: `gui/src/workspace/zoom_return_tests.rs`
- Modify: `gui/src/workspace.rs` (the field, the two `mod` lines and `render_footer`)
- Modify: `gui/src/workspace/tree_view.rs` (`settle_zoom` near line 622, `refit` near line 601)
- Modify: `gui/src/workspace/group.rs` (`focus_group` near line 293)
- Modify: `gui/src/workspace/note/open.rs` (`open_note_in_new_tab` near line 97)
- Modify: `gui/src/workspace/reopen.rs` (`leave_vault`)

Interfaces:
- Consumes: `BackToAskSegment` from task 1.
- Produces:

```rust
/// Session only. Set when the keyboard went to the editor region and that
/// ended a zoom on ASK.
pub(super) struct ZoomReturn {
    /// ASK's slot when the zoom ended.
    pub slot: SlotId,
    /// The tab shown right after the open (the open may switch tabs).
    pub tab: TabId,
    /// The drawn slots, in reading order, right after the open.
    pub drawn: Vec<SlotId>,
    /// The tree's shape without weights, right after the open.
    pub skeleton: Skeleton,
}

/// A `TreeShape` without its weights: what tells a slot move from a resize.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Skeleton { Leaf(Leaf), Split(Axis, Vec<Skeleton>) }
pub(super) fn skeleton(shape: &TreeShape) -> Skeleton;

impl Workspace {
    /// End the zoom because the keyboard goes to the editor region. If ASK
    /// was the zoomed leaf, record a `ZoomReturn`. Call it after any tab
    /// switch that the open makes.
    pub(super) fn end_zoom_for_editor(&mut self);
    /// Clear `zoom_return` when it no longer holds: a zoom is on, the tab,
    /// the drawn slots or the skeleton changed, ASK moved or is hidden.
    pub(super) fn settle_zoom_return(&mut self);
}
```

- [ ] Step 1: write the failing tests in `zoom_return_tests.rs`. Use the ASK test start (`ready`, `ask`, `leader`, `press` from `ask_tests.rs`). Make the helpers you need `pub(super)`. Zoom ASK with `alt-m` before each open. Each test asserts `BACK_TO_ASK_ID` drawn or not drawn in a fresh frame.
  - `a_source_open_from_zoomed_ask_shows_back_to_ask`: `leader(AskSource)`, `press("o")`. Zoom is `None`, the button is drawn, `ZOOM_RESTORE_ID` is not.
  - `save_as_note_with_open_shows_back_to_ask`: follow `save_to_the_wiki_makes_a_wiki_page_and_opens_it` (line 1779) with Open checked.
  - `a_picker_open_from_zoomed_ask_shows_back_to_ask`: open the note picker, choose a note.
  - `an_open_of_a_note_in_a_hidden_tab_keeps_back_to_ask`: the note is open in a second tab first. The open shows that tab, and the button is drawn.
  - `focus_editor_from_zoomed_ask_shows_back_to_ask`: the `FocusEditor` chord (planner decision 2).
  - `an_open_from_a_zoomed_editor_shows_no_button` and `an_open_from_another_zoomed_slot_shows_no_button` (zoom FILES, open a note from it).
  - `a_focus_change_keeps_back_to_ask`, `a_new_thread_keeps_back_to_ask`, `a_rail_click_into_a_drawn_slot_keeps_back_to_ask`, `a_divider_drag_keeps_back_to_ask`, `a_second_open_keeps_back_to_ask`.
  - One test per removal event, each named `…_removes_back_to_ask`. The events are a zoom on the editor, a new slot, a hidden slot drawn, a slot close and a slot move. They also include ASK hidden from the rail, ASK moved to another slot, another tab shown after the open, and `leave_vault`.
  - `a_zoom_elsewhere_removes_back_to_ask_for_good`: zoom the editor, leave zoom, the button stays gone.
- [ ] Step 2: run `rtk proxy cargo test -p kimun-gui --lib zoom_return_tests` and make sure that the tests fail.
- [ ] Step 3: build `zoom_return.rs`. `end_zoom_for_editor` reads `self.layout.zoomed()`. If it is `Some(Leaf::Slot(s))` and `self.layout.view_slot(&DrawerView::Ask) == Some(s)`, it sets `self.zoom_return`. Then it calls `self.layout.zoom(None)`.
- [ ] Step 4: route the three zoom ends to it.
  - `settle_zoom`: if the zoom ends and the focused leaf is `Leaf::Editor`, call `end_zoom_for_editor`. Other ends keep `self.layout.zoom(None)`.
  - `focus_group`: replace `self.layout.zoom(None)` with `self.end_zoom_for_editor()`. `set_active_group` runs before it, so the tab is already the new one.
  - `open_note_in_new_tab`: replace `self.layout.zoom(None)` after `new_tab()` with `self.end_zoom_for_editor()`.
  - Do not change `focus_slot_ending_zoom`, `activate_rail_view` or `close_if_vacated`. Those ends are not the editor region.
- [ ] Step 5: call `settle_zoom_return` from `refit`, after `settle_zoom`. In `leave_vault`, set `self.zoom_return = None`. If `zoom` is `None` and `self.zoom_return` is set, `render_footer` passes `back_to_ask: Some(..)`. Its closure calls `back_to_ask` from task 3. Until task 3 lands in this slice, the closure can be empty.
- [ ] Step 6: run the tests again and make sure that they pass. Run `zoom_tests`, `ask_tests` and `ask_sources_tests`.

### Task 3: the click

Files:
- Modify: `gui/src/workspace/zoom_return.rs`
- Test: `gui/src/workspace/zoom_return_tests.rs`

Interfaces:
- Consumes: `ZoomReturn` from task 2.
- Produces: `pub(crate) fn back_to_ask(&mut self, window: &mut Window, cx: &mut Context<Self>)`.

- [ ] Step 1: write the failing tests.
  - `back_to_ask_zooms_ask_and_keeps_turn_scroll_and_reader`: ask two questions, select the first turn, scroll, open the reader with `leader(AskSource)`, open the source with `o`, click `BACK_TO_ASK_ID`. Assert zoom is ASK's slot, the selected turn and the scroll offset are as before, `READER_ID` is drawn, and the button is gone.
  - `back_to_ask_returns_to_the_sources_list_on_the_same_row`: move to the second source row before `o`. After the click, the sources list has the keyboard and the second row is selected.
  - `back_to_ask_returns_to_the_composer` and `back_to_ask_returns_to_the_turn_list`: the part that had the keyboard before a picker open.
  - `back_to_ask_returns_to_a_clicked_turn_list`: the turn list gets the keyboard by a click on a turn, then a picker open.
  - `back_to_ask_falls_back_to_the_turn_list`: the sources part is closed after the open, then the click. The turn list has the keyboard.
- [ ] Step 2: run them and make sure that they fail.
- [ ] Step 3: build `back_to_ask`. Take `self.zoom_return`. Focus `Focus::Leaf(Leaf::Slot(slot))` first, then `self.layout.zoom(Some(Leaf::Slot(slot)))`, because `settle_zoom` ends a zoom whose leaf lacks the keyboard. Then `apply_focus` and `cx.notify()`. `AskView::focus_handle` picks the part from its `want` field, with the fallback to the turn list. If `back_to_ask_returns_to_a_clicked_turn_list` fails, set `want = Want::Turns` where the turn list takes a mouse down in `gui/src/workspace/ask.rs`.
- [ ] Step 4: run the tests and make sure that they pass. Run all of `zoom_return_tests`.

### Task 4: user doc, ADR note and gates

Files:
- Modify: `docs/content/using-kimun/desktop-app.md` (the zoom item near line 22)
- Modify: `design/adr/0053-ask-is-one-view-and-zoom-replaces-taking-over-the-editor.md` (after the amendment)

- [ ] Step 1: add this sentence after the zoom item's text on line 22: "If you open a note from a zoomed Ask view, the zoom ends and the footer shows `Back to Ask`: click it to zoom Ask again." The docs style can refuse the colon. In that case, use two sentences. Do not change `Alt+M` (out of scope).
- [ ] Step 2: add a dated section under the 0053 amendment: `### As built, YYYY-MM-DD`. It says that `FocusEditor` also shows the button. The reason: the button shows whenever the keyboard goes to the editor region and that ends a zoom on ASK.
- [ ] Step 3: run the full gate set from "Rules for workers". Then run the slice 1 review from "Review and report".

---

## Slice 2: zoom motion

Read the module doc of `gui/src/workspace/motion.rs` first. It is the recipe for a new widget that moves.

### Task 5: the zoom presence key and its snaps

Files:
- Modify: `gui/src/motion.rs` (`SnapFacts`, `must_snap`, its tests)
- Modify: `gui/src/workspace/motion.rs` (`MotionKey`, `Motion::frame_facts`, `last_zoom`, `motion_frame`, `motion_specs`, `weight_specs`)
- Modify: `gui/src/workspace/tree_view.rs` (`refit`, `leaf_visible`)
- Modify: `gui/src/workspace/motion_tests.rs` (`the_frame_facts_name_what_changed`, `leaving_zoom_draws_the_other_slots_in_place`)
- Modify: `gui/src/workspace/motion_focus_tests.rs` (`a_zoom_changes_the_marker_at_once`)

Interfaces:
- Produces:
  - `MotionKey::Zoom`. It is staged and does not linger.
  - `#[derive(Clone, Copy)] pub(super) struct ZoomSnapshot { pub leaf: Leaf }`, remembered on `MotionKey::Zoom` while a leaf is zoomed.
  - `pub(super) struct FrameFacts { pub snap: SnapFacts, pub tab_changed: bool }`, returned by `Motion::frame_facts(viewport, divider_drag, rail, tab: TabId)`.
  - `pub(super) fn arrangement_visible(&self, leaf: Leaf) -> bool` in `tree_view.rs`: drawn and not collapsed, zoom aside.

- [ ] Step 1: update the tests first.
  - In `gui/src/motion.rs`, drop the `zoom_changed` case from `any_snap_fact_snaps_and_none_does_not`.
  - In `the_frame_facts_name_what_changed`, drop the zoom lines. If the tab argument changes, assert `tab_changed`.
  - `a_zoom_changes_the_marker_at_once` becomes `a_zoom_takes_the_marker_off_by_the_end_of_its_motion`: wait 400 ms before the `None` assertion.
  - `leaving_zoom_draws_the_other_slots_in_place`: wait 400 ms after `leave_zoom`, then compare the heights.
  - New test in `zoom_motion_tests.rs`: `zoom_presence_moves_over_the_standard_speed`. With `open_animated`, zoom FILES. At 0 ms the `MotionKey::Zoom` frame is under 1. At 400 ms frame and content are 1.
- [ ] Step 2: run them and make sure that the new and changed tests fail.
- [ ] Step 3: remove `zoom_changed` and `last_zoom`. Add `last_tab: Option<TabId>` beside `last_rail` for `tab_changed`. This changes the facts tracker, not the presence logic.
- [ ] Step 4: in `motion_specs`, add a spec before the slots: `MotionKey::Zoom`, `present: self.layout.zoomed().is_some()`, `Speed::Standard`, `Enter::AtRest`. The slot spec's `present` becomes `self.arrangement_visible(Leaf::Slot(slot))`, so a zoom does not close the other slots.
- [ ] Step 5: in `motion_frame`, before `sample_all`, snap the zoom key alone with `motion.forget(|key| *key == MotionKey::Zoom)`. Do it in two cases: `tab_changed`, or a zoomed leaf that is not `arrangement_visible`. The zoomed leaf is the model's, else the remembered `ZoomSnapshot`. With `Enter::AtRest`, the key then adopts its target at once. The global snaps (first frame, viewport, divider drag, rail move) and reduced motion still apply through the store.
- [ ] Step 6: `weight_specs` walks the shape during a zoom too: remove the `zoomed().is_none()` guard. In `refit`, keep `self.collapsed` from `fit` during a zoom. If nothing is zoomed, move the keyboard off a collapsed leaf as today. During a zoom, do not. `leaf_visible`'s unzoomed arm calls `arrangement_visible`. Before you change `collapsed`, search its readers with `rtk proxy grep -n collapsed gui/src/workspace`. Make sure that no reader expects it to be empty during a zoom. The clear in `presets.rs` stays right.
- [ ] Step 7: run the tests and make sure that they pass. Run `motion_tests`, `motion_focus_tests`, `motion_cells_tests`, `motion_chrome_tests` and `zoom_tests`. Zoom still draws at rest only, so `zoom_tests` must stay green.

### Task 6: the zoom as drawn, and the layer

Files:
- Create: `gui/src/workspace/zoom_motion.rs`
- Create: `gui/src/workspace/zoom_motion_tests.rs`
- Modify: `gui/src/workspace/tree_view.rs` (`render_tree`, `render_zoomed`, `render_node_cell`, `render_slot` near line 1796)
- Modify: `gui/src/workspace.rs` (`render_editor` near line 3459, `render_footer` near line 3533)

Interfaces:
- Consumes: `MotionKey::Zoom`, `ZoomSnapshot`, `arrangement_visible` from task 5.
- Produces:

```rust
pub(super) enum ZoomDraw {
    /// No zoom, and no zoom motion.
    None,
    /// The zoomed leaf alone, as today.
    Rest(Leaf),
    /// A zoom enters or leaves: `frame` and `content` from `MotionKey::Zoom`.
    Moving { leaf: Leaf, frame: f32, content: f32 },
}
impl Workspace {
    pub(super) fn zoom_draw(&self) -> ZoomDraw;
    /// The leaf the drawing code treats as zoomed: the zoom's leaf while
    /// its content value is above 0. Views pick their layout by it.
    pub(super) fn zoom_as_drawn(&self) -> Option<Leaf>;
    pub(super) fn zoom_blank_id(leaf: Leaf) -> ElementId;
}
```

The rectangle is `lerp(cell, area, frame)`, where `cell` is the zoomed leaf's cell bounds as last painted and `area` is the tree frame's bounds. For a zoomed slot, `area` includes the footer row. If `content > 0`, the content uses the wide layout at opacity `content`. Otherwise it uses the cell-size layout at opacity 1. This rule gives the enter order (narrow frame, then wide fade in) and the exit order (wide fade out, then narrow frame).

- [ ] Step 1: write the failing tests in `zoom_motion_tests.rs` with `open_animated` or `open_shell_motion`. Sample at 0 ms, in the frame stage (about 60 ms), in the content stage (about 150 ms) and at rest (400 ms).
  - `zoom_enters_and_leaves_from_a_left_slot`, `…_right_slot`, `…_bottom_slot`, `…_for_the_editor`. The view's bounds grow from the cell to the area on enter and shrink back on exit. At rest the result equals today's zoom.
  - `the_arrangement_fades_under_the_layer`: during the motion the editor panel (or another slot) is drawn at its true size, and the layer's element is above it.
  - `the_view_is_drawn_once_per_frame`: during the motion `zoom_blank_id(leaf)` is drawn at the cell, and the view's own id is found at the layer's rectangle.
  - `ask_keeps_the_narrow_layout_in_the_frame_stage`: zoom ASK with the sources open in a narrow slot. In the frame stage `SOURCES_PART_ID` replaces the Thread (drill-in). At rest it is a pane at the view's right.
  - `a_zoomed_slot_footer_fades_with_the_content`: in the frame stage of an enter the zoomed slot's footer is not drawn or is transparent. At rest it is drawn with the zoom hint.
- [ ] Step 2: run them and make sure that they fail.
- [ ] Step 3: record each leaf's painted bounds in a `Rc<RefCell<HashMap<Leaf, Bounds<Pixels>>>>` on the workspace. Use a prepaint callback that does not change the layout, as `divider_cells` does near line 1247 of `tree_view.rs`. The blank frame records under the zoomed leaf's key during a motion.
- [ ] Step 4: build `zoom_draw` and `zoom_as_drawn`. In `render_tree`, `ZoomDraw::Rest` calls `render_zoomed`. `ZoomDraw::Moving` draws the arrangement as it is drawn with no zoom. A wrapper gives it opacity `1 - frame` and takes the pointer input (`occlude`). On top, it draws an absolutely positioned layer at the rectangle.
- [ ] Step 5: in `render_node_cell`, during `Moving` the zoomed leaf's cell draws a blank leaf surface with `zoom_blank_id(leaf)`. The layer draws the view: `render_slot` with `pin: true` and the pinned size from the rule above, or `render_editor` with that size, clipped. For a slot in the wide layout, the layer draws `render_footer` under it at opacity `content`.
- [ ] Step 6: replace the drawing reads of `self.layout.zoomed()` with `zoom_as_drawn()`: `SlotContext.zoomed` in `render_slot`, the group-alone check in `render_editor`, and the zoom segment in `render_footer`. Keep the model reads in commands.
- [ ] Step 7: run the tests and make sure that they pass. Run `zoom_tests`, `ask_tests`, `motion_tests` and `footer_tests`.

### Task 7: reverse, snaps and an exit that runs with a slot motion

Files:
- Modify: `gui/src/workspace/zoom_motion.rs`. Change `gui/src/workspace/motion.rs` only for a gap that a test shows.
- Test: `gui/src/workspace/zoom_motion_tests.rs`

- [ ] Step 1: write the failing tests.
  - `a_reverse_mid_motion_starts_from_the_rectangle_on_screen`: zoom, wait 60 ms, toggle again. The first frame after the toggle has the same view bounds as the frame before it, within 1 px, and the view is drawn once.
  - One snap test per case of spec item 8, each named `a_zoom_snaps_when_…`. Each asserts the end state on the first frame. The cases are another tab, a changed window size and reduced motion (`open_shell_motion` with `reduce: true`). They also include Close slot during a zoom and ASK hidden through the rail during a zoom. The last case is a zoomed cell that collapsed in a small window before the exit.
  - `an_exit_runs_with_a_slot_that_opens`: zoom ASK, then a rail click shows a view in a hidden slot. The zoom ends, the new slot's width grows over time, and the layer's rectangle ends on ASK's cell as drawn.
- [ ] Step 2: run them. Fix what fails in `zoom_motion.rs`. If a fix needs a change to the presence store or the ghost cells, stop and report to the owner.
- [ ] Step 3: run all of `zoom_motion_tests`, `motion_tests`, `motion_cells_tests` and `zoom_tests`.

Fallback. The exit can fail to draw the arrangement with the current layout pass. In that case, keep the frame snap, and fade in only the content of the zoomed view. Tell the owner before you take it, and record it in a dated `As built` note under the 0060 amendment.

Planner note, not a task. Hand check 1 can show that the editor's blink in the narrow-to-wide dip is bad. In that case, a second fallback lets the editor reflow during the frame stage with no fade. Decide it only after hand check 1.

### Task 8: ADR note and gates

Files:
- Modify: `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md` (after the amendment)
- Modify: the module doc of `gui/src/workspace/motion.rs` and `tree_view.rs` (the zoom paragraph near line 38)

- [ ] Step 1: add `### As built, YYYY-MM-DD` under the 0060 amendment. It says that the rectangle uses the presence key `MotionKey::Zoom` and not `ValueSpec`, and why. It also says whether the fallback was taken.
- [ ] Step 2: update the zoom paragraph of the `tree_view.rs` module doc: zoom now moves, the arrangement draws under a layer while it moves. If the `motion.rs` module doc lists the keys, add `MotionKey::Zoom` to the list.
- [ ] Step 3: run the full gate set from "Rules for workers". Then run the slice 2 review from "Review and report", and write the final report.
