# GUI Motion: The Deferred Minors of Slice Three

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the minor findings that the slice-three review left open, and make the weak tests of that slice prove what their names say.

**Architecture:** Each finding gets its own small task with a failing test first. Two findings change the store (a seed for a weight key, a leaving order for tab labels). The others change one function each. One finding, the keyboard resize step that reads lagging cells, is not fixed. The plan records why.

**Tech Stack:** Rust, `gpui-kit` 0.9.1 motion, the headless window tests of slices one to three.

**Spec:** `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`. Read these files first. Inside `gui/src/workspace/motion.rs`, read the store and its module doc. In `tree_view.rs`, read `weight_specs`, `render_node`, `view_moved` and `end_resize`. Then read `drawn_tabs` in `tab_strip.rs` and `replace_layout` in `workspace.rs`.

## Global Constraints

- Motion is presentation only. Nothing under `tui/src/logic` or `core` changes.
- Speeds, curve and snap list stay as they are, except where a task below says otherwise.
- Only `gui/src/workspace/motion.rs` names the kit's motion types.
- A leaving element is drawn without input: no focus, no click, a cover over it.
- Content is pinned to a size only while its own element moves.
- The user commits. Do not run `git commit`. End each task by reporting that its tests pass.
- Before the work is called done, run the seven gates in the `ci-gates-before-push` memory.

## Review Focus

- When the last pointer move and the release arrive between two frames, a drag release does not move the divider.
- A moved view is drawn once. Two cases test this: the view is hidden, or its new slot is closed, while the old frame closes.
- Two adjacent tabs closed in quick succession leave in the order they had, in every process.
- If the window made room for a column placed beside the last leaf of a nested row, the enclosing cell does not jump.
- A failed placement and a drop-zone probe do not cut a motion that is running.
- The editor edge does not dip below its final position while a new column opens.

---

## File Structure

- Modify `gui/src/workspace/tree_view.rs`: `end_resize`, `view_moved`, `render_slot`.
- Modify `gui/src/workspace/motion.rs`: the leaving order, the weight seed, the weight clock, the module doc.
- Modify `gui/src/workspace/tab_strip.rs`: `drawn_tabs`.
- Modify `gui/src/workspace.rs` and `gui/src/workspace/presets.rs`: where a whole new layout forgets and snaps.
- Modify the tests named in each task, in `motion_cells_tests.rs`, `motion_chrome_tests.rs` and `motion_tests.rs`.

---

### Task 1: A drag release snaps

**Files:**
- Modify: `gui/src/workspace/tree_view.rs` (`end_resize`)
- Test: `gui/src/workspace/motion_cells_tests.rs`

**Interfaces:**
- `end_resize` ends a drag and calls `snap_next_frame()`. The last pointer move of the drag then draws in place, even with the release between two frames.

- [ ] **Step 1: Write the failing test** `a_drag_release_does_not_move_the_divider`: with FILES, the editor and OUTLINE, call `on_divider_drag(at, pixel, ..)` for a new pixel and then `end_resize(cx)` without drawing a frame in between. Draw one frame. The FILES width is already the width the drag asked for, with no wait.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_cells`. Expected: FAIL.
- [ ] **Step 3: Implement** the interface above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 2: Strengthen the weak tests of slice three

**Files:**
- Modify: `gui/src/workspace/motion_cells_tests.rs`

**Interfaces:** none. Test code only.

- [ ] **Step 1: Rewrite** these tests so that each fails without the behavior it names:
  - `a_window_resize_moves_no_weight`: first call `step_focused_leaf(true, ..)` and wait 50 ms, so a weight is moving. Then resize the window and draw one frame. The widths are already the final widths for the new size.
  - `applying_a_preset_is_drawn_at_once`: first change the layout (a keyboard resize and a finished wait), then run `PresetCommand::ResetDefault`. On the next frame the widths are the default layout's, with no wait.
  - `a_new_column_does_not_make_its_neighbor_jump`: at 400 ms the sum of the FILES and FIND widths is within 3 px of the old FILES width. Add any room the window made. Measure the real value on a 1200 px window and pin it.
  - `a_moved_views_old_frame_closes_over_time`: also assert the old frame's width is above 0 at 40 ms and 0 or absent at 400 ms.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_cells`. Expected: all tests pass.
- [ ] **Step 3: Mutation check.** For each rewritten test, remove the behavior it names. Remove the snap for a resize and for a reset. Remove the weight seed for the column. Remove the blank frame for the move. Make sure that each test fails. Put each back.

---

### Task 3: A moved view is drawn once, always

**Files:**
- Modify: `gui/src/workspace/tree_view.rs` (`view_moved`, `render_slot`)
- Test: `gui/src/workspace/motion_cells_tests.rs`

**Interfaces:**
- `view_moved(slot, view)` tests the view's placement: `view_slot(&view).is_some_and(|home| home != slot)`. It no longer asks whether the other slot shows the view now.
- A `gone` frame has no `Role::Group` and no accessibility label: it is blank and nothing announces it.

- [ ] **Step 1: Write the failing tests:**
  - `a_moved_view_hidden_while_the_old_frame_closes_is_drawn_once`: move FILES to the right slot, wait 40 ms, hide FILES, draw a frame. At most one element has the id `slot-files` and at most one has `slot-content-files`.
  - `a_moved_views_new_slot_closed_while_the_old_frame_closes_is_drawn_once`: the same, but close the new slot instead of hiding the view.
  - `a_gone_frame_has_no_role_and_no_label`: at 40 ms after a move, the `slot-gone-files` element has no label.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_cells`. Expected: FAIL.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 4: Closed labels leave in order

**Files:**
- Modify: `gui/src/workspace/motion.rs`, `gui/src/workspace/tab_strip.rs` (`drawn_tabs`)
- Test: `gui/src/workspace/motion_chrome_tests.rs`, `gui/src/workspace/motion_tests.rs`

**Interfaces:**
- Produces, in `motion.rs`: `Entry.left: Option<u64>` and `Motion::left_order(&self, key: MotionKey) -> Option<u64>`. A counter in the store gives each lingering key the next number the first time `sample_all` sweeps it. If the key is asked for again, its number is cleared.
- `drawn_tabs` sorts the leaving labels by their remembered place, and, on a tie, puts the one that left earlier first. The earlier label is inserted last at the shared index.

- [ ] **Step 1: Write the failing tests:**
  - `a_lingering_key_gets_its_leaving_order` (store test): two lingering keys swept in two frames get increasing numbers. A key asked for again loses its number.
  - Rewrite `two_closed_labels_leave_in_order` to assert at 100 ms. Both labels are leaving then. Draw the pill widths of the four positions. The order is the first tab, the first leaving label, the second leaving label, the last tab. The second leaving label is wider than the first. It started to leave 60 ms later.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion`. Expected: FAIL.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass. Run the label tests ten times in a loop. Expected: the same result each time.

---

### Task 5: A column wrapped after a nested last leaf does not make its cell jump

**Files:**
- Modify: `gui/src/workspace/motion.rs` (`ValueSpec`, `weight_specs`, `sample_values`)
- Test: `gui/src/workspace/motion_tests.rs`, `gui/src/workspace/motion_cells_tests.rs`

**Interfaces:**
- `ValueSpec` gains `seed_from: Vec<MotionKey>`: keys whose value a new key can start from.
- `weight_specs` sets `seed_from` of a child to `Weight(leaf, depth)` for every other leaf in its subtree, at the child's depth.
- `sample_values`: a key with no state starts from the sampled value of the first key in `seed_from` that has one. It then moves toward its target. A snapping frame skips this. With no such key, the key adopts its target, as now.

- [ ] **Step 1: Write the failing tests:**
  - `a_new_weight_key_starts_from_its_seed` (store test): a key with `seed_from` holding a key at 0.2, and a target of 0.3, starts at 0.2 and moves to 0.3.
  - `a_column_beside_a_nested_last_leaf_does_not_make_its_cell_jump`: with FILES over FIND on the left, the editor and OUTLINE. Use a narrow window where room must be made. Place a view to the right of FIND. The enclosing column's width on the first frame equals its width before, within 1 px.
  - `a_column_placed_left_above_and_below_does_not_make_its_neighbor_jump`: three tests, one for each side, in the flat layout. The neighbor's width on the first frame equals its width before, within 1 px.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion`. Expected: the nested test FAILS. The other three pass, and the plan keeps them as guards.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 6: A rollback does not cut a motion

**Files:**
- Modify: `gui/src/workspace.rs` (`replace_layout`), `gui/src/workspace/presets.rs` (`install_layout`)
- Test: `gui/src/workspace/motion_cells_tests.rs`

**Interfaces:**
- `replace_layout` no longer forgets keys and no longer snaps. A rollback gives back the tree it replaced, with the same slot ids, so the store is still right for it.
- `install_layout` (a preset or a reset) forgets the `Slot` and `Weight` keys and calls `snap_next_frame()`.
- Any other caller that puts in a tree with new ids must do the same. Search for the callers of `replace_layout` and make sure that none is left without it.

- [ ] **Step 1: Write the failing tests:**
  - `a_failed_placement_does_not_cut_a_motion`: toggle the left side and wait 30 ms, so a slot is opening. Then try a placement that has no room. The slot's width on the next frame is still between 0 and its final width, and not the final width.
  - `a_view_moved_down_into_a_new_slot_animates`: move a view down into a new slot. The new slot's width, or height, is strictly between 0 and its final size at 30 ms.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_cells`. Expected: FAIL.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass, including `applying_a_preset_is_drawn_at_once`.

---

### Task 7: One clock for a new column and its neighbor

**Files:**
- Modify: `gui/src/workspace/motion.rs` (`sample_values`)
- Test: `gui/src/workspace/motion_cells_tests.rs`

**Interfaces:**
- A weight moves over the frame stage of its speed. That is the time a slot's frame takes to open (`timing(speed, Stage::Frame, true).duration`, 120 ms at standard). It no longer takes the whole speed.

- [ ] **Step 1: Write the failing test** `the_editor_edge_does_not_dip_while_a_column_opens`: place a new column beside FILES. Draw frames at 0, 20, 40, 60, 80, 100, 140 and 200 ms. The editor width on each frame stays between its width before and its width at 400 ms, give or take 0.5 px.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_cells`. Expected: FAIL.
- [ ] **Step 3: Implement** the interface above. A keyboard resize now takes 120 ms. Report that in the ledger.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 8: Gates, the limit that stays, and the manual check

**Files:**
- Modify: `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`, `gui/src/workspace/motion.rs` (module doc)

- [ ] **Step 1: Run the seven gates** from the `ci-gates-before-push` memory, with the cold clippy run. Expected: all pass.
- [ ] **Step 2: Make sure that** `git diff --stat -- tui core` shows no change.
- [ ] **Step 3: Record the limit that is not fixed.** A keyboard resize step reads the cells as last painted. A second step inside one weight motion then starts from the position on screen. Two quick steps move less than two slow ones. Fixing it needs the model's pair share, which the layout tree does not expose. Write this in the ADR under decision 2 and in the module doc.
- [ ] **Step 4: Run the app** with `cargo run -p kimun-gui`. Try these. Release a divider drag while still moving it. Move a view and hide it at once. Close two tabs quickly. Add a column beside a stacked column in a narrow window. Add a column and watch the editor edge. Report what feels wrong. Tests cannot judge feel.
- [ ] **Step 5: Report** to the user that the work is green, and name the finding that stays open.
