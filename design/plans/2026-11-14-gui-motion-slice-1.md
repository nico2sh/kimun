# GUI Motion, Slice One: The Slot Toggle

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Showing and hiding a slot (the sidebar toggle) animates: the frame opens or closes first, the content appears or leaves second, and the neighbors follow.

**Architecture:** Each slot has a presence value from 0 to 1, owned by the workspace and sampled once per frame with the kit's `TransitionState<f32>`. The layout pass scales each slot's weight and minimum by a function of that value, so every neighbor moves with it. The model (layout tree, focus, saved session) changes at once. A leaving slot is drawn from the last view it showed until its presence reaches 0.

**Tech Stack:** Rust, `gpui-kit` 0.9.1 (`gpui_kit::base::motion::{TransitionState, Transition}`), the existing `TestAppContext` window tests.

**Spec:** `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md` and the "GUI motion" terms in `CONTEXT.md`.

## Global Constraints

- Motion is presentation only. Nothing under `tui/src/logic` or `core` changes. The TUI is untouched.
- Speeds: quick 120 ms, standard 200 ms, slow 320 ms. One curve: the kit's default ease-out (`ease_out_cubic`). A slot toggle uses standard.
- No call site passes a raw duration or curve, and no call site reads `reduce_motion`. When `cx.reduce_motion()` is set, the kit adopts the end state.
- Only `gui/src/workspace/motion.rs` names the kit's motion types.
- A change during a motion starts a new motion from the value on screen. It runs the full duration. Nothing queues.
- A slot is pinned: its content is laid out once at its final size and the moving frame clips it.
- The reveal order is fixed. Frame first on enter, content first on exit.
- Snap list: first frame, window size changed, divider drag, zoom starts or ends, reduced motion.
- The user commits. Do not run `git commit`. End each task by reporting that its tests pass.
- Before the work is called done, run the seven gates in the `ci-gates-before-push` memory.

## Review Focus

- A toggle reversed in mid-motion must not jump. The editor width on the reversal frame equals its width on the frame before.
- A leaving slot is still drawn but must not take the keyboard or a click. Focus and the layout change on the toggle frame.
- A narrow window where the slot is collapsed must show no motion, and a window resize during a motion must end it.
- A workspace that opens with the slot hidden or shown must draw it in place on the first frame, with no motion.
- With reduced motion on, the end state is drawn on the first frame after the toggle.

---

## File Structure

- Create `gui/src/motion.rs`: the toolkit-free half. Speeds, reveal functions, snap rule, resize policy. Names no GPUI type.
- Create `gui/src/workspace/motion.rs`: the GPUI half. The per-slot store and the only use of the kit's motion types.
- Modify `gui/src/main.rs`: declare `mod motion;`.
- Modify `gui/src/workspace.rs`: add the `motion` field, call the frame step in `render_body`, declare `mod motion;`.
- Modify `gui/src/workspace/tree_view.rs`: the layout pass (`render_node`, `render_split`, `render_slot`, `min_px`, `shape_visible`).
- Modify `gui/src/workspace/tests.rs`: `open_shell` turns reduced motion on. Add `open_shell_animated`.
- Create `gui/src/workspace/motion_tests.rs`: integration tests.

---

### Task 1: The toolkit-free motion language

**Files:**
- Create: `gui/src/motion.rs`
- Modify: `gui/src/main.rs` (add `mod motion;`)

**Interfaces:**
- Produces:
  - `pub enum Speed { Quick, Standard, Slow }` with `pub const fn duration(self) -> std::time::Duration`.
  - `pub const REVEAL_AT: f32 = 0.6`.
  - `pub fn frame_share(presence: f32) -> f32`: how much of its final size the frame has. `clamp(presence / REVEAL_AT, 0, 1)`.
  - `pub fn content_alpha(presence: f32) -> f32`: `clamp((presence - REVEAL_AT) / (1 - REVEAL_AT), 0, 1)`.
  - `pub enum ResizePolicy { Pinned, Live }`.
  - `pub struct SnapFacts { pub first_frame: bool, pub viewport_changed: bool, pub divider_drag: bool, pub zoom_changed: bool }` (derive `Default`, `Clone`, `Copy`).
  - `pub fn must_snap(facts: SnapFacts) -> bool`: if any field is true, the result is true.

One pair of functions of one presence value gives both orders. On enter the presence rises, so the frame fills first. On exit it falls, so the content fades first. No direction flag exists.

- [ ] **Step 1: Write the failing tests** in `gui/src/motion.rs` under `#[cfg(test)]`:
  - `speeds_are_120_200_and_320_ms`: `Speed::Quick.duration() == 120 ms`, `Standard == 200 ms`, `Slow == 320 ms`.
  - `the_frame_is_full_before_the_content_starts`: `frame_share(REVEAL_AT) == 1.0` and `content_alpha(REVEAL_AT) == 0.0`.
  - `the_content_is_gone_before_the_frame_starts_to_close`: `content_alpha(p) == 0.0` for every `p <= REVEAL_AT`, and `frame_share(p) < 1.0` for every `p < REVEAL_AT`.
  - `both_ends_are_exact`: `frame_share(0.0) == 0.0`, `content_alpha(1.0) == 1.0`, and inputs outside 0 to 1 clamp.
  - `any_snap_fact_snaps_and_none_does_not`: `must_snap(SnapFacts::default()) == false`, and each field alone gives true.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion::`. Expected: FAIL, the module does not exist.
- [ ] **Step 3: Implement** the interfaces above in `gui/src/motion.rs`. Add a module doc that points to ADR-0060 and says the tuning constants are `Speed::duration` and `REVEAL_AT`.
- [ ] **Step 4: Run** the same command. Expected: PASS.

---

### Task 2: The per-slot store and the test helper

**Files:**
- Create: `gui/src/workspace/motion.rs`
- Modify: `gui/src/workspace.rs` (field `motion: RefCell<SlotMotion>`, `mod motion;`)
- Modify: `gui/src/workspace/tests.rs` (`open_shell`, new `open_shell_animated`)
- Test: `gui/src/workspace/motion_tests.rs` (add `#[cfg(test)] mod motion_tests;` beside the other test modules)

**Interfaces:**
- Consumes: Task 1's `Speed`, `SnapFacts`, `must_snap`.
- Produces, all `pub(super)` in `gui/src/workspace/motion.rs`:
  - `pub(super) struct SlotMotion`, with `Default`. It holds one entry per `SlotId`: a `TransitionState<f32>`, the last `DrawerView` the slot showed, and the last width in px.
  - `fn begin_frame(&mut self, facts: SnapFacts)`: remembers whether this frame snaps. A snapping frame resets every entry's `TransitionState` to a new handle, which adopts the target on its next sample.
  - `fn sample(&mut self, slot: SlotId, present: bool, window: &mut Window, cx: &mut App) -> f32`: the presence, using `Speed::Standard`. Requests the next frame while the value moves.
  - `fn factor(&self, slot: SlotId) -> f32`: the presence sampled this frame, 0 for an unknown slot.
  - `fn remember(&mut self, slot: SlotId, view: DrawerView, width: f64)`.
  - `fn last(&self, slot: SlotId) -> Option<(DrawerView, f64)>`.
- `open_shell` in `tests.rs` calls `cx.update(|cx| cx.set_reduce_motion(true))` before it opens the window, so every existing test sees instant layouts. `open_shell_animated` has the same signature and leaves motion on.

- [ ] **Step 1: Write the failing tests** in `motion_tests.rs`. Use a headless window from `open_shell_animated` and call the store through `shell.workspace`:
  - `a_new_slot_adopts_its_target_on_the_first_sample`: first `sample(slot, true, ..)` returns `1.0`, first `sample(slot2, false, ..)` returns `0.0`.
  - `presence_moves_over_the_standard_duration`: sample with `true` after a sample with `false`. After `cx.executor().advance_clock(100 ms)` the value is strictly between 0 and 1. After `advance_clock(300 ms)` more it is `1.0`.
  - `reduced_motion_adopts_the_end_state_at_once`: with `set_reduce_motion(true)`, a changed target returns the target on that sample.
  - `a_snapping_frame_adopts_the_target_at_once`: `begin_frame` with `viewport_changed: true`, then a changed target returns the target on that sample.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_tests`. Expected: FAIL, the store does not exist.
- [ ] **Step 3: Implement** the store. Keep every use of `gpui_kit::base::motion` in this file. Build the transition as `Transition::new(Speed::Standard.duration())`.
- [ ] **Step 4: Add the field and the test helper change.** `Workspace` gets `motion: RefCell<SlotMotion>` because `render_tree` takes `&self`. Initialize it with `Default::default()` where `divider_cells` is initialized.
- [ ] **Step 5: Run** `cargo test -p kimun-gui`. Expected: all tests pass, including the 1302 that existed before (2 ignored, as before).

---

### Task 3: The layout pass draws a presence-scaled tree

**Files:**
- Modify: `gui/src/workspace.rs` (`render_body`)
- Modify: `gui/src/workspace/tree_view.rs` (`render_node`, `render_split`, `render_slot`, `min_px`, new `leaf_present` and `shape_present`)
- Modify: `gui/src/workspace/motion.rs` (add `fn motion_frame`)
- Test: `gui/src/workspace/motion_tests.rs`

**Interfaces:**
- Consumes: Task 2's store.
- Produces:
  - `Workspace::motion_frame(&self, window: &mut Window, cx: &mut Context<Self>)`: called in `render_body` after `refit` and before `render_tree`. For each slot, it samples `present = self.leaf_visible(Leaf::Slot(slot))`, using the store, and records `last` for every slot that shows a view.
  - `fn leaf_present(&self, leaf: Leaf) -> bool`: `leaf_visible(leaf)`, or a slot whose `factor > 0` and that has a `last` view. `shape_present` is `shape_visible` over `leaf_present`.
  - `render_node`, `render_split` and `min_px` use `leaf_present` and `shape_present`. Every other caller (focus, `fit`, `resize_after_visible`, the divider lookups) keeps `leaf_visible` and `shape_visible`.
  - A split child's factor is `frame_share(presence)` for a slot, 1.0 for the editor, and the largest factor among its leaves for a nested split. `render_split` scales each child's weight and minimum by it. The split of editor groups passes 1.0, so it does not change.
  - `render_split`'s render callback receives a second pair: the child's final size in px, from a second `distribute` call that gives a leaving child zero and every other child its unscaled weight. A slot draws its content at `final` while its model state is visible, and at the stored last width while it leaves.
  - `render_slot` takes a `leaving: bool`. A leaving slot draws the stored view, adds no `track_focus`, adds no mouse-down listener, and gets no zone layer. Its content is inside a div of the final width, with `overflow_hidden` on the cell, anchored to the edge nearer the slot's side. That div has the element id `slot-content`. Its `opacity` is `content_alpha(presence)`.

- [ ] **Step 1: Write the failing tests** in `motion_tests.rs`, with `open_shell_animated` and a default layout where the left slot is hidden:
  - `a_slot_opens_over_time_and_the_editor_follows`: toggle the left side. At 0 ms the editor width equals the width before the toggle. At 100 ms it is strictly between the start and the end. At 400 ms it equals the width a reduced-motion shell has after the same toggle.
  - `a_slot_closing_is_drawn_until_its_motion_ends`: with the slot shown, toggle it off. At 100 ms `window.find` still finds the slot's element. At 400 ms it does not.
  - `the_model_changes_on_the_toggle_frame`: toggle off a slot that holds the keyboard. On that same frame, the layout shows no view in the slot. The focus is the editor.
  - `a_pinned_slot_keeps_its_content_width_while_it_opens`: the bounds width of `slot-content` is equal at 100 ms and at 400 ms.
  - `a_leaving_slot_takes_no_click`: at 100 ms into an exit, a left mouse down on the leaving slot leaves the focus on the editor.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_tests`. Expected: the five new tests FAIL.
- [ ] **Step 3: Implement** the interfaces above. Pass the slot's pinned width to `push_slot_context` as the context width, so a view lays out once.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 4: The snap list

**Files:**
- Modify: `gui/src/workspace/motion.rs` (`motion_frame` builds `SnapFacts`)
- Test: `gui/src/workspace/motion_tests.rs`

**Interfaces:**
- Consumes: Task 1's `SnapFacts` and `must_snap`, Task 3's `motion_frame`.
- `motion_frame` fills `SnapFacts` from: the store's own frame count (first frame), the window viewport against the last frame's, `self.resizing`, and `self.layout.zoomed()` against the last frame's. The store keeps the last viewport and the last zoom.

- [ ] **Step 1: Write the failing tests** in `motion_tests.rs`:
  - `a_reversed_toggle_does_not_jump`: toggle on, advance 100 ms, render and note the editor width, toggle off, render. The width differs from the noted one by less than 1 px.
  - `a_restored_layout_is_drawn_in_place_on_the_first_frame`: open with the left slot shown. On the first frame `slot-content` exists at its full width. Open with it hidden. On the first frame the slot is not found.
  - `a_window_resize_during_a_motion_ends_it`: toggle on, advance 50 ms, resize the window. On the next frame the editor width equals the reduced-motion end state for the new size.
  - `zoom_is_instant`: zoom a slot. On the next frame the zoomed slot fills the tree area.
  - `a_narrow_window_shows_no_motion_for_a_collapsed_slot`: at a width where the slot collapses, toggling it on changes no bounds at 0 ms, 100 ms or 400 ms.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_tests`. Expected: FAIL for the snap tests.
- [ ] **Step 3: Implement** the facts and call `begin_frame(facts)` at the start of `motion_frame`.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 5: Gates, the manual feel check, and the ADR wording

**Files:**
- Modify: `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md` (decision 2)

- [ ] **Step 1: Run the seven gates** from the `ci-gates-before-push` memory, including the cold clippy run. Expected: all pass.
- [ ] **Step 2: Make sure that** `git diff --stat -- tui core` shows no change.
- [ ] **Step 3: Run the app** with `cargo run -p kimun-gui` on a real vault and toggle the left side (Ctrl+T or the footer button) ten times, fast and slow. Tune `Speed::Standard` and `REVEAL_AT` in `gui/src/motion.rs` until it feels right. Tests cannot judge this. Report the final values to the user.
- [ ] **Step 4: Amend ADR-0060 decision 2.** It says the renderer compares each frame's rectangles with the last drawn ones. Replace that with what slice one built. Each slot has a presence. The layout pass scales weights and minimums by it. Neighbors move because sizes come from the weights on every frame. Keep the rest of the decision.
- [ ] **Step 5: Report** to the user that the slice is green and name any tuning values changed.
