# GUI Motion, Slice Three: Cells That Change Size, and Views That Move

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A layout change that is not a slot opening or closing also animates. These changes are adding a column, a neighbor taking the room of a closed slot, a keyboard resize, and a view moving to another slot.

**Architecture:** The store gets a second kind of key, a weight, that tweens one number from its old value to its new one. The layout pass draws each split child with its tweened weight, so a neighbor whose weight changed moves smoothly. A view that moved leaves a blank closing frame in its old slot, so the view is never drawn twice. The deferred minors of the earlier reviews are folded in where this plan touches the same code.

**Tech Stack:** Rust, `gpui-kit` 0.9.1 motion, the headless window tests of slices one and two.

**Spec:** `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`. Read `gui/src/workspace/motion.rs` (its module doc has the recipe), `motion_box.rs`, and `render_node` and `render_slot` in `tree_view.rs` first.

## Global Constraints

- Motion is presentation only. Nothing under `tui/src/logic` or `core` changes. The layout tree, the focus and the saved layout change at once.
- Speed for a weight tween: standard (200 ms), with the kit's ease-out. No call site passes a raw duration or curve.
- Only `gui/src/workspace/motion.rs` names the kit's motion types.
- Snap list stays and grows by nothing: first frame, window size change, divider drag, zoom, a restore landing, a rail position change. A divider drag must follow the pointer exactly, with no lag.
- Applying a preset and resetting the layout stay instant. Their trees can differ in structure, so no cell has an old size to move from.
- Editor groups are out of scope. A split or a close inside a tab stays instant in this slice.
- A leaving element is drawn without input: no focus, no click, a cover over it.
- The user commits. Do not run `git commit`. End each task by reporting that its tests pass.
- Before the work is called done, run the seven gates in the `ci-gates-before-push` memory.

## Review Focus

- A divider drag by the mouse follows the pointer on every frame, and releasing it does not move the divider.
- A window resize moves no weight: the layout reflows at once.
- Two nested split children that share a last leaf do not share one weight key.
- A slot closed from the tree lets its neighbor grow into the room over time, and the closed slot is not drawn.
- A view moved to another slot is drawn once: one element id, one view entity.
- Applying a preset draws the new layout at once, with no weight moving from the old layout.

---

## File Structure

- Modify `gui/src/workspace/motion.rs`: the weight key, `ValueSpec`, `sample_values`, `value`, and the recipe.
- Modify `gui/src/workspace/tree_view.rs`: `render_node` and `render_slot`.
- Modify `gui/src/workspace.rs`: `replace_layout` forgets weights too.
- Modify `gui/src/workspace/tab_strip.rs`: the region index in a label snapshot.
- Modify `gui/src/workspace/motion_box.rs`: the doc.
- Create `gui/src/workspace/motion_cells_tests.rs` for the new integration tests, and update the tests named below.

---

### Task 1: A weight key in the store

**Files:**
- Modify: `gui/src/workspace/motion.rs`, `gui/src/workspace.rs`
- Test: `gui/src/workspace/motion_tests.rs`

**Interfaces:**
- Produces, in `gui/src/workspace/motion.rs`:
  - `MotionKey::Weight(Leaf, u8)`: the weight of the split child whose last leaf is `Leaf`, at nesting depth `u8`. The depth keeps a subtree and its own last leaf apart. `lingers` is false for it.
  - `pub(super) struct ValueSpec { pub key: MotionKey, pub target: f32, pub speed: Speed }`.
  - `Motion::sample_values(&mut self, specs: &[ValueSpec], window: &mut Window, cx: &mut App)`: each key moves toward its target over its speed's duration, with the kit's ease-out and the retarget rule of slice one. A key with no state adopts its target. A snapping frame adopts every target at once. A `Weight` key that is not in `specs` is dropped.
  - `Motion::value(&self, key: MotionKey) -> Option<f32>`: what was sampled in this frame.
  - `Entry` holds `value: TransitionState<f32>` and the sampled number.
- `replace_layout` forgets `Weight` keys as well as `Slot` keys.

- [ ] **Step 1: Write the failing tests** in `motion_tests.rs`, with a probe that calls `sample_values`:
  - `a_weight_adopts_its_first_target`: the first sample returns the target.
  - `a_weight_moves_over_the_standard_duration`: after a changed target and `wait(100)` the value is strictly between the old and the new target. After `wait(300)` more it is the new target.
  - `a_snapping_frame_adopts_every_weight`: with `divider_drag: true` a changed target is adopted at once.
  - `an_unspecified_weight_is_dropped`: after a frame without the key, `keys()` does not hold it.
  - `a_subtree_and_its_last_leaf_have_separate_weights`: keys `Weight(leaf, 1)` and `Weight(leaf, 2)` hold different values.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion`. Expected: FAIL, the new items do not exist.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 2: The layout pass draws tweened weights

**Files:**
- Modify: `gui/src/workspace/motion.rs` (`motion_frame`), `gui/src/workspace/tree_view.rs` (`render_node`)
- Test: `gui/src/workspace/motion_cells_tests.rs`

**Interfaces:**
- Consumes: Task 1's `ValueSpec`, `sample_values`, `value`.
- Produces:
  - `Workspace::weight_specs(&self) -> Vec<ValueSpec>` in `motion.rs`: walk `self.layout.shape()`. For every child of every split, one spec with key `Weight(last_leaf(child), depth)` and target the child's model weight. `motion_frame` calls `sample_values` with it after `sample_all`.
  - In the `Split` arm of `render_node`, each child's drawn weight is its tweened value. If the store has none, the drawn weight is the model weight. The `resting` cells and the `finals` keep the model weights. A slot that is opening then pins its content at the size it will have.
  - While zoomed, nothing is sampled (the zoomed path draws one leaf).

- [ ] **Step 1: Write the failing tests** in `motion_cells_tests.rs`, with motion on and a layout of FILES, the editor and OUTLINE:
  - `a_keyboard_resize_moves_the_divider_over_time`: focus the FILES slot and call `step_focused_leaf(true, ..)`. At 0 ms the FILES cell has its old width. At 100 ms its width is strictly between the old and the new. At 400 ms it equals the new width, which is greater than the old.
  - `a_divider_drag_follows_the_pointer_on_every_frame`: call `on_divider_drag(at, pixel, ..)` with a new pixel and draw one frame. The cell's width is already the width the drag asks for, with no wait.
  - `a_window_resize_moves_no_weight`: resize the window and draw one frame. The slot widths are the final widths for the new size, with no wait.
  - `a_new_column_does_not_make_its_neighbor_jump`: call `place_new_slot` for FIND beside the FILES slot, toward the right, and draw a frame. The FILES cell's width on that frame differs from its width before by less than 1 px. At 400 ms the FILES and FIND cells share the old FILES width.
  - `a_closed_slots_neighbor_grows_into_its_room`: close a slot beside another and draw frames. The neighbor's width at 100 ms is strictly between the old and the new, and the closed slot is not drawn.
  - `applying_a_preset_is_drawn_at_once`: run `PresetCommand::ResetDefault` from a changed layout. On the next frame the cell widths are the default layout's, with no wait.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_cells`. Expected: FAIL for the keyboard resize, the new column and the closed-slot tests.
- [ ] **Step 3: Implement** the interfaces above. A divider drag, a window resize, a zoom and a preset snap through the facts and through `replace_layout`.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 3: A moved view leaves a blank frame

**Files:**
- Modify: `gui/src/workspace/tree_view.rs` (`slot_leaving`, `render_node`, `render_slot`, `render_slot_body`)
- Test: `gui/src/workspace/motion_cells_tests.rs`, `gui/src/workspace/motion_tests.rs`

**Interfaces:**
- Produces:
  - `slot_leaving` is true for a slot that left the model. This holds even if its view is shown in another slot now. `SlotPaint` gains `gone: bool`, true for such a slot.
  - A `gone` slot is drawn with the element id `slot-gone-<view>` and no `slot-content` id. Its body is blank: the view's entity is not drawn. Its header and surface close over time like a leaving slot's. It takes no input.
- The test `a_moved_view_is_not_drawn_in_its_old_slot_too` in `motion_tests.rs` changes to its new meaning: the old slot is drawn while it closes, but the view's element and its id appear once.

- [ ] **Step 1: Write the failing tests:**
  - `a_moved_views_old_frame_closes_over_time`: with FILES shown left, OUTLINE hidden right, call `move_into(Files, right)`. At 40 ms the old slot is drawn as `slot-gone-files` with a width above 0. At 400 ms it is not drawn.
  - `a_moved_view_is_drawn_once`: at 40 ms exactly one element has the id `slot-files`, and it is the right slot. The `slot-content-files` id also appears once.
  - Update `a_moved_view_is_not_drawn_in_its_old_slot_too` as described above.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion`. Expected: FAIL.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 4: Fold in the deferred minors

**Files:**
- Modify: `gui/src/workspace/tab_strip.rs`, `gui/src/workspace/motion_box.rs`, `gui/src/workspace/motion.rs` (module doc)
- Test: `gui/src/workspace/motion_chrome_tests.rs`

**Interfaces:**
- `LabelSnapshot.at` is the tab's index in `region.tabs()`, not its position in the drawn list. `drawn_tabs` returns the region index with each live tab, and `render_tab` receives it.
- The `MotionBox` doc says what is true: the strip and the label clip only while moving, and the rail and slot frames clip always and size themselves.
- The recipe in the module doc of `motion.rs` also says five more things. A neighbor sized in pixels must read the frame. To draw a lingering key, list `keys()` and accept `None` from `recall`. A closing key that does not linger stays in the specs with `present: false`. An instant change needs a `SnapFacts` field. Reused ids need a `forget`. It also names the weight key for a cell that changes size.

- [ ] **Step 1: Write the failing test** `two_closed_labels_leave_in_order`: with four tabs, close the second and then, 60 ms later, the third. At 100 ms the drawn labels read in the order of the original tabs.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_chrome`. Expected: FAIL.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 5: Gates, the manual feel check, and the ADR

**Files:**
- Modify: `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`

- [ ] **Step 1: Run the seven gates** from the `ci-gates-before-push` memory, with the cold clippy run. Expected: all pass.
- [ ] **Step 2: Make sure that** `git diff --stat -- tui core` shows no change.
- [ ] **Step 3: Run the app** with `cargo run -p kimun-gui`. Add a column from the move chooser, close a slot, move a view to another slot, and resize with the leader keys. Drag a divider with the mouse, and make sure that it follows the pointer. Report what feels wrong. Tests cannot judge feel.
- [ ] **Step 4: Amend ADR-0060.** Decision 2: a weight key tweens a cell's size, with the nesting depth in its key. Decision 8: a divider drag snaps weights. Decision 9: a moved view's old frame closes blank, and the view is drawn once.
- [ ] **Step 5: Report** to the user that the slice is green, and name the tuning values changed and any finding left open.
