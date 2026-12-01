# GUI Motion, Slice Two: The Rail, the Tab Strip and the Tab Labels

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Three more things animate with the rules of slice one. They are hiding or showing the rail, the tab strip appearing and leaving, and each tab label entering and leaving.

**Architecture:** Slice one gave each slot two kit values, a frame and a content. This slice keys the same store by `MotionKey` (slot, rail, tab strip, tab) so the rail, the strip and each pill get the same pair. A key that appears for the first time can start from zero. A leaving element is drawn non-interactive until its frame reaches 0.

**Tech Stack:** Rust, `gpui-kit` 0.9.1 motion (`TransitionState`), the headless window tests of slice one.

**Spec:** `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md` and the "GUI motion" terms in `CONTEXT.md`. Slice one is `design/plans/2026-11-14-gui-motion-slice-1.md`. Read the code in `gui/src/motion.rs`, `gui/src/workspace/motion.rs` and `gui/src/workspace/motion_tests.rs` first.

## Global Constraints

- Motion is presentation only. Nothing under `tui/src/logic` or `core` changes.
- Speeds: the rail and the tab strip use standard (200 ms). A tab label uses quick (120 ms). No call site passes a raw duration or curve, and none reads `reduce_motion`.
- Only `gui/src/workspace/motion.rs` names the kit's motion types.
- Content is pinned to its final size only while its own element moves. At rest it fills its cell or box exactly. A fixed width from layout math at rest cut the right border of a slot in slice one.
- The reveal order is fixed. On enter the frame moves first. On exit the content fades first.
- Snap list: first frame, window size changed, divider drag, zoom starts or ends, a restore landing, and now a rail position change. Reduced motion is the kit's.
- A leaving element is drawn from a snapshot and takes no input: no focus, no click, no hover.
- The user commits. Do not run `git commit`. End each task by reporting that its tests pass.
- Before the work is called done, run the seven gates in the `ci-gates-before-push` memory.

## Review Focus

- A rail toggle reversed in mid-motion must not jump. The tree's width on the reversal frame equals its width on the frame before.
- A leaving rail, strip or pill is still drawn but must not take a click. Focus and the model change on the toggle frame.
- Opening with the rail hidden, or with several restored tabs, draws everything in place on the first frame. A restore that lands later does not animate.
- At rest, at any display scale, the strip and each pill fill their boxes exactly. Nothing is clipped.
- Changing the rail position (left, right, top, bottom) is instant, and so is a rail position set by a preset.

---

## File Structure

- Modify `gui/src/motion.rs`: add `rail_moved` to `SnapFacts`.
- Modify `gui/src/workspace/motion.rs`: `SlotMotion` becomes `Motion`, keyed by `MotionKey`. Add enter-from-zero, labels, `snap_next_frame`.
- Modify `gui/src/workspace.rs`: `render_body`, `render_rail`, `tree_area`, `toggle_rail`.
- Modify `gui/src/workspace/tree_view.rs`: the drawn tree area.
- Modify `gui/src/workspace/tab_strip.rs`: the strip wrapper and the pills.
- Modify `gui/src/workspace/session.rs`: a restore landing snaps.
- Modify `gui/src/workspace/motion_tests.rs`, and add `gui/src/workspace/motion_chrome_tests.rs` for the new tests.

---

### Task 1: Key the store by what moves

**Files:**
- Modify: `gui/src/motion.rs`, `gui/src/workspace/motion.rs`, `gui/src/workspace.rs` (the field type), `gui/src/workspace/tree_view.rs` (call sites), `gui/src/workspace/motion_tests.rs`

**Interfaces:**
- Produces, in `gui/src/workspace/motion.rs`:
  - `pub(super) enum MotionKey { Slot(SlotId), Rail, TabStrip, Tab(TabId) }`, deriving `Debug, Clone, Copy, PartialEq, Eq, Hash`.
  - `pub(super) enum Enter { AtRest, FromZero }`.
  - `SlotMotion` is renamed `Motion`. `sample(&mut self, key: MotionKey, present: bool, speed: Speed, enter: Enter, window: &mut Window, cx: &mut App) -> Presence`. With `FromZero`, a key that has no entry yet starts from 0. On a frame that does not snap, it is sampled once toward 0 and then toward the target. With `AtRest` a new key adopts its target.
  - `presence(&self, key: MotionKey) -> Presence`.
  - `remember_label(&mut self, tab: TabId, label: SharedString, at: usize)` and `label(&self, tab: TabId) -> Option<(SharedString, usize)>`: what a leaving pill is drawn from.
  - `snap_next_frame(&mut self)`: the next `begin_frame` snaps whatever the facts say.
  - `retain_slots(&mut self, keep: &[SlotId])` and `retain_tabs(&mut self, keep: &[TabId])`. A tab entry that is gone from `keep` stays until its frame is 0.
  - `frame_facts(viewport, zoom, divider_drag, rail: RailPosition) -> SnapFacts`.
- Produces, in `gui/src/motion.rs`: `SnapFacts.rail_moved: bool`, included in `must_snap`.
- The existing slot calls pass `MotionKey::Slot(slot)`, `Speed::Standard`, `Enter::AtRest`.

- [ ] **Step 1: Write the failing tests.** In `motion_tests.rs`, update the `Rig` probe to the new signature. Add unit and probe tests:
  - `a_new_key_can_start_from_zero`: `Enter::FromZero` on a new `MotionKey::Tab` returns frame 0 on its first frame and then moves toward 1 after `wait(60)`. `Enter::AtRest` returns 1 at once.
  - `a_snapping_frame_ignores_from_zero`: with `viewport_changed`, `FromZero` returns the target at once.
  - `snap_next_frame_snaps_once`: after `snap_next_frame()` and a `begin_frame` with default facts, a changed target is adopted at once. On the following frame it moves again.
  - `a_gone_tab_stays_until_its_frame_is_zero`: `retain_tabs(&[])` keeps an entry whose frame is above 0, and drops it once the frame is 0.
  - `the_frame_facts_include_a_rail_move`: a changed `RailPosition` sets `rail_moved`.
  - In `gui/src/motion.rs`: `a_rail_move_snaps`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion`. Expected: FAIL, the new items do not exist.
- [ ] **Step 3: Implement** the interfaces above. `frame_facts` keeps the last rail position beside the last viewport and zoom.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 2: The rail hides and shows over time

**Files:**
- Modify: `gui/src/workspace.rs` (`render_body`, `render_rail`, `tree_area`), `gui/src/workspace/tree_view.rs` (the render calls), `gui/src/workspace/motion.rs` (`motion_frame`)
- Test: `gui/src/workspace/motion_chrome_tests.rs`

**Interfaces:**
- Consumes: Task 1's `Motion`, `MotionKey::Rail`.
- Produces:
  - `motion_frame` samples `MotionKey::Rail` toward `!self.rail_hidden` with `Speed::Standard` and `Enter::AtRest`, and passes `self.rail` to `frame_facts`.
  - `fn rail_thickness(&self, rem: f64) -> f64` in `workspace.rs`: `RAIL_REMS * rem * presence(Rail).frame`.
  - `tree_area` stays the model's area, the room once every motion ended (it feeds `fit_area`). A new `drawn_tree_area(&self, window: &Window) -> (f64, f64)` takes the thickness from `rail_thickness`. `render_tree` and `render_zoomed` pass `drawn_tree_area` as the size and `tree_area` as `fin`.
  - The rail is drawn while `!rail_hidden` or its frame is above 0. It sits in a frame with `.overflow_hidden()`. The frame's thickness along the rail's axis is `rail_thickness`. While the rail moves, it keeps its full thickness (`pin`, as in `render_slot`). At rest it fills the frame. Content opacity is the content value. A leaving rail (`rail_hidden`) has no `track_focus`, no cell listeners, and an `.occlude()` overlay.
  - A rail position change snaps, through `rail_moved`.

- [ ] **Step 1: Write the failing tests** in `motion_chrome_tests.rs`, with `open_shell_motion` and motion on:
  - `the_rail_closes_over_time_and_the_tree_follows`: toggle the rail. At 0 ms the rail is still 48 px wide. At 100 ms its width is strictly between 0 and 48. At 400 ms it is not drawn and `layout-tree` is as wide as the window.
  - `the_rail_opens_over_time`: from hidden, the rail grows to 48 px at 400 ms and the tree shrinks with it.
  - `the_model_changes_on_the_toggle_frame`: when the rail holds the keyboard and is hidden, the layout focus is a leaf at once and `rail_hidden` is true.
  - `a_leaving_rail_takes_no_click`: during the close, a click on a rail cell does not show its view.
  - `a_reversed_rail_toggle_does_not_jump`: toggle, wait 150 ms, note the tree width, toggle again, and on the next frame the tree width differs by less than 1 px.
  - `a_resting_rail_fills_its_box_at_any_scale`: at scales 1, 1.25, 1.5 and 2, at rest the rail's bounds equal its frame's.
  - `the_rail_position_change_is_instant`: set the rail to the right, and on the next frame the rail is at the right edge at full thickness.
  - `a_window_that_opens_with_the_rail_hidden_draws_it_hidden`: on the first frame there is no rail.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_chrome`. Expected: FAIL.
- [ ] **Step 3: Implement** the interfaces above. A rail of `Horizontal` position (top or bottom) animates its height, and the others its width.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 3: The tab strip opens and closes over time

**Files:**
- Modify: `gui/src/workspace/tab_strip.rs` (`render_tab_strip`), `gui/src/workspace/motion.rs` (`motion_frame`)
- Test: `gui/src/workspace/motion_chrome_tests.rs`

**Interfaces:**
- Consumes: Task 1's store.
- Produces:
  - `motion_frame` samples `MotionKey::TabStrip` toward `tabs.len() >= 2 || dragged`, with `Speed::Standard` and `Enter::AtRest`. It samples before the tabs of Task 4.
  - `fn strip_height(rem: f32) -> Pixels` in `tab_strip.rs`: the strip's natural height, `PILL_HEIGHT_REMS` plus its vertical padding and border. The strip sets `.h(strip_height(rem))` itself so its natural height is known.
  - `render_tab_strip` returns the strip while the target holds or its frame is above 0. The strip sits in a wrapper of height `strip_height * frame`, `.overflow_hidden()` and `.flex_none()`. The strip is pinned at its natural height only while its frame is below 1, and otherwise fills the wrapper. Content opacity is the content value. A leaving strip has no listeners and an `.occlude()` overlay, and draws only the tabs that remain.
  - A zoom still draws no strip. The zoom change snaps.

- [ ] **Step 1: Write the failing tests** in `motion_chrome_tests.rs`:
  - `the_second_tab_opens_the_strip_over_time`: call `new_tab`. At 0 ms the strip is not tall. At 30 ms its height is strictly between 0 and the rest height. At 400 ms it equals `strip_height`.
  - `closing_to_one_tab_closes_the_strip_over_time`: with two tabs, close one. At 100 ms the strip is still drawn and shorter than at rest. At 400 ms it is gone.
  - `a_leaving_strip_takes_no_click`: during that close, a click on the plus button leaves one tab.
  - `a_resting_strip_fills_its_box_at_any_scale`: at scales 1, 1.25, 1.5 and 2, the strip's bounds height equals its wrapper's.
  - `a_window_with_one_tab_draws_no_strip`: on the first frame `TAB_STRIP_ID` is not found.
  - `a_group_drag_opens_the_strip`: while a group header is dragged with one tab, the strip is drawn (animated, but present within 400 ms).
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_chrome`. Expected: the new tests FAIL.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 4: Tab labels enter and leave

**Files:**
- Modify: `gui/src/workspace/tab_strip.rs` (`render_tab`, `render_tab_strip`), `gui/src/workspace/motion.rs` (`motion_frame`), `gui/src/workspace/session.rs` (`session_restored`, `session_restore_failed`)
- Test: `gui/src/workspace/motion_chrome_tests.rs`

**Interfaces:**
- Consumes: Tasks 1 and 3.
- Produces:
  - `motion_frame` samples `MotionKey::Tab(tab)` for each tab of the region toward true with `Speed::Quick`. `Enter::FromZero` applies only while the strip's frame is 1, so the pills of a strip that is itself opening do not also grow. It samples each remembered tab no longer in the region toward false. It calls `retain_tabs`. It records each tab's label and position with `remember_label` while the tab is present.
  - A pill sits in a box whose `max_w` is `LABEL_MAX_REMS * frame` and `.overflow_hidden()`. Its content opacity is the content value. A leaving pill is drawn at its remembered position, from its remembered label, with no listeners and an `.occlude()` overlay. Element ids and indexed ids (`tab_label_id`, `TAB_CLOSE_ID`) use the position in the drawn list. At rest the drawn list equals the region's, so existing ids do not change.
  - While the strip itself is leaving, no leaving pill is drawn.
  - `session_restored` and `session_restore_failed` call `snap_next_frame()`.

- [ ] **Step 1: Write the failing tests** in `motion_chrome_tests.rs`:
  - `a_new_tab_label_grows_in`: with two tabs at rest, call `new_tab`. At 0 ms the new pill is not wide. At 30 ms its width is between 0 and the rest width. At 400 ms it equals the rest width.
  - `the_first_pills_do_not_animate_when_the_strip_opens`: from one tab, call `new_tab`. At 30 ms both pills already have their rest widths.
  - `a_closed_tab_label_leaves_over_time`: with three tabs, close the middle one. At 30 ms three pills are still drawn. At 400 ms two are drawn.
  - `a_leaving_label_takes_no_click`: during that close, a click on the leaving pill leaves the shown tab unchanged.
  - `a_restored_session_is_drawn_in_place`: after a restore lands with three tabs, the pills are at their rest widths on the next frame.
  - `resting_pills_fill_their_boxes_at_any_scale`: at scales 1, 1.25, 1.5 and 2, each pill's bounds width equals its box's.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_chrome`. Expected: FAIL.
- [ ] **Step 3: Implement** the interfaces above. Use the session tests' existing helpers for a restore with three tabs.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 5: Gates, the manual feel check, and the ADR

**Files:**
- Modify: `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`

- [ ] **Step 1: Run the seven gates** from the `ci-gates-before-push` memory, with the cold clippy run. Expected: all pass.
- [ ] **Step 2: Make sure that** `git diff --stat -- tui core` shows no change.
- [ ] **Step 3: Run the app** with `cargo run -p kimun-gui`. Try the rail toggle (the footer button or `ToggleRail`), a second tab (`NewTab`), closing tabs, and a rail position change in Preferences. Report to the user what feels wrong. Tests cannot judge feel.
- [ ] **Step 4: Amend ADR-0060.** Record that the store is keyed by `MotionKey` and that a new key starts from zero. Record that the tab strip and a pill are not pinned at rest. Record that a restore landing and a rail position change snap.
- [ ] **Step 5: Report** to the user that the slice is green. Name the tuning values changed and the findings left open.
