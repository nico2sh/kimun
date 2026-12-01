# GUI Motion: One Rule for Every Focus Signal

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every signal that shows focus fades, and a new signal cannot be forgotten. A new focused thing fades in. The editor group title, the group target marker and the rail cell cursor join the border, the slot title and the rail bar.

**Architecture:** One list names every thing that can look focused. One function says when the model counts a thing as focused. The store gets one focus amount per thing from that list. Every signal draws its color through one helper. The helper mixes the resting color and the lit color by the amount of its thing. A thing that did not exist before starts from zero, so it fades in.

**Tech Stack:** Rust, `gpui-kit` 0.9.1 motion, the headless window tests of the earlier slices.

**Spec:** `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md` (decision 11 changes). Read `design/plans/2026-11-14-gui-motion-focus.md` and its result first. Then read `motion_specs` and `focus_amount` in `gui/src/workspace/motion.rs`, `render_group_header` and `wears_target_marker` in `gui/src/workspace/group_header.rs`, and `render_rail_cell` in `gui/src/workspace.rs`.

## Global Constraints

- Motion is presentation only. The layout tree, the keyboard focus and the saved layout change at once. Only the color catches up.
- Nothing under `tui` or `core` changes. The focus type `Focus` belongs to `tui`, so the motion code wraps it and does not extend it.
- Speed: quick (120 ms) with the kit's ease-out. A focus key is unstaged: it moves with no delay in both directions.
- Only the `workspace::motion` module (`motion.rs` and the files under `motion/`) names the kit's motion types. The boundary check is `grep -rn "gpui_kit::base::motion" gui/src | grep -v "gui/src/workspace/motion"`, and it must print nothing.
- Element ids, roles and accessibility labels that follow the focus stay instant.
- Reduced motion makes every color change at once. The existing tests run with reduced motion, so they keep their assertions.
- The user commits. Do not run `git commit`. End each task by reporting that its tests pass.
- Before the work is called done, run the seven gates in the `ci-gates-before-push` memory. Touch the sources with `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +` first, so clippy runs cold.

## Review Focus

- A switch of the shown tab fades nothing. The store holds the amounts of the groups of every tab on every frame. The active group of a hidden tab stays lit while the editor has the keyboard.
- A new slot, a new group and a new tab fade in only if they appear after the first frame. The first frame, a restore, a workspace switch and an applied preset draw the final colors at once.
- A group that closes has no marker and no lit title on the next frame, and nothing panics.
- The rail cursor ring and glyph follow the arrow keys: the old cell fades out while the new cell fades in.
- A zoom changes the marker at once, because a zoom already snaps.
- No signal still decides its focus color from `layout.focused()`. A search of `gui/src/workspace*` for `layout.focused() ==` finds only the one table of Task 1 and code that is not a color.

---

## File Structure

- Create `gui/src/workspace/motion/focus.rs`: `FocusTarget`, `Workspace::focus_targets`, `Workspace::is_focused`, `Workspace::focus_amount`, `Workspace::focus_color`.
- Modify `gui/src/workspace/motion.rs`: `MotionKey::Focus(FocusTarget)`, the focus specs, and the removal of the old `focus_amount`.
- Modify `gui/src/workspace/tree_view.rs`: `leaf_border`, `slot_title_color`, the target marker call.
- Modify `gui/src/workspace.rs`: `focus_bar_color`, `render_rail_cell`, `render_rail`.
- Modify `gui/src/workspace/group_header.rs`: `render_group_header`, `render_target_marker`, `wears_target_marker`.
- Modify `gui/src/workspace/motion_focus_tests.rs`: the tests below.

---

### Task 1: The target list, the one table and the one helper

**Files:**
- Create: `gui/src/workspace/motion/focus.rs`
- Modify: `gui/src/workspace/motion.rs`, `gui/src/workspace/tree_view.rs`, `gui/src/workspace.rs`
- Test: `gui/src/workspace/motion_focus_tests.rs`

**Interfaces:**
- Produces, in `gui/src/workspace/motion/focus.rs`:
  - `pub(in crate::workspace) enum FocusTarget { Surface(Focus), Title(GroupId), Marker(GroupId), RailCursor(DrawerView) }` with `Debug, Clone, Copy, PartialEq, Eq, Hash`. `Surface` covers the rail, the editor and each slot: the border and the slot title use the slot, the border uses the editor, the rail bar uses the rail.
  - `Workspace::focus_targets(&self) -> Vec<FocusTarget>` lists the targets in this order. First `Surface(Rail)` and `Surface(Leaf(Editor))`. Then `Surface` of each slot in `layout.slots()`. Then `Title` and `Marker` of every group in `layout.region().all_groups()`. Last, `RailCursor` of each view in `rail_views()`.
  - `Workspace::is_focused(&self, target: FocusTarget) -> bool`: the one table.
    - `Surface(focus)`: `layout.focused() == focus`.
    - `Title(group)`: the editor has the keyboard, and `group` is the active group of its own tab (`region.group_tab`, `region.active_group_of`).
    - `Marker(group)`: four conditions all hold. The keyboard is outside the editor. No leaf is zoomed. `group` is the active group of its own tab. That tab holds two or more groups.
    - `RailCursor(view)`: the rail has the keyboard and `rail_cursor_view() == Some(view)`.
  - `Workspace::focus_amount(&self, target: FocusTarget) -> f32`: the frame value of `MotionKey::Focus(target)`. If the store does not hold the key, it returns 1.0 when `is_focused(target)` and 0.0 otherwise. It replaces the old `focus_amount(Focus)`.
  - `Workspace::focus_color(&self, rest: Rgba, lit: Rgba, target: FocusTarget) -> Rgba`: `theme::fade_between(rest, lit, self.focus_amount(target))`. It is the one place that mixes.
- Produces, in `motion.rs`: `MotionKey::Focus(FocusTarget)` in place of `MotionKey::Focus(Focus)`. `motion_specs` builds one spec for each entry of `focus_targets()`. The spec is present if `is_focused` is true. It has `Speed::Quick` and `Enter::FromZero`. The old hand-written focus specs are removed.
- `leaf_border`, `slot_title_color` and `focus_bar_color` call `focus_color` or `focus_amount` with `FocusTarget::Surface(..)`. Their colors and their tests do not change.

- [ ] **Step 1: Write the failing tests** in `motion_focus_tests.rs`:
  - `a_new_focused_slot_fades_its_border_in`: with FILES, FIND, the editor and OUTLINE at rest, place a new slot LINKS beside FILES and focus it. On the first frame its `leaf_border` is the divider color. At 30 ms it is strictly between the two colors. At 400 ms it is the focus color.
  - `a_slot_that_was_there_before_does_not_fade_in_twice`: hide a slot and show it again with the editor focused. Its focus amount is 0 on every frame.
  - `the_target_list_names_every_slot_group_and_rail_view`: `focus_targets()` holds `Surface(Rail)`, `Surface` of the editor and of each slot, and `RailCursor` of each rail view. The test counts them against `layout.slots()` and `rail_views()`.
  - `is_focused_follows_the_model_for_a_surface`: `is_focused(Surface(f))` is true for the focused `f` and false for the others.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_focus`. Expected: FAIL, `FocusTarget` does not exist.
- [ ] **Step 3: Implement** the interfaces above. Add `mod focus;` to `motion.rs`.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass, and the tests of the earlier focus plan keep their assertions.
- [ ] **Step 5: Mutation check.** In `motion_specs`, use `Enter::AtRest` again. Run `cargo test -p kimun-gui -- a_new_focused_slot`. Expected: FAIL. Put it back and run it again. Expected: it passes.

---

### Task 2: The editor group title and the target marker

**Files:**
- Modify: `gui/src/workspace/group_header.rs`, `gui/src/workspace/tree_view.rs`
- Test: `gui/src/workspace/motion_focus_tests.rs`

**Interfaces:**
- Consumes: Task 1's `FocusTarget`, `focus_amount` and `focus_color`.
- Produces, in `group_header.rs`:
  - `group_title_color(&self, group: GroupId, cx: &App) -> Rgba`: `focus_color(foreground, focus_border, Title(group))`. `render_group_header` uses it for `text_color`.
  - `target_marker_color(&self, group: GroupId, cx: &App) -> Option<Rgba>` returns `None` if the amount of `Marker(group)` is 0. Otherwise it returns the accent with its alpha mixed from 0 by the amount, made with `fade_between` from a transparent copy of the accent.
  - `render_target_marker` takes its color from `target_marker_color`. The call in `tree_view.rs` draws the marker while that color is `Some`, and no longer tests `wears_target_marker`.
  - `wears_target_marker` is removed. Nothing used it after the marker call changed.
- The header's element id, role and label keep following the model.

- [ ] **Step 1: Write the failing tests** in `motion_focus_tests.rs`. Make two editor groups with `layout.region_mut().split_group(active, axis)`.
  - `the_group_title_fades_with_the_editor_focus`: with the editor focused and at rest, `group_title_color` of the active group is the focus color. Move focus to FILES. At 30 ms the color is strictly between the two colors. At 400 ms it is the foreground color.
  - `the_group_marker_fades_in_when_the_keyboard_leaves_the_editor`: `target_marker_color` of the active group is `None` with the editor focused. Move focus to FILES. On the first frame it is `None`. At 30 ms its alpha is strictly between 0 and the full alpha. At 400 ms it is the full accent.
  - `the_group_marker_fades_out_when_the_keyboard_returns`: with the marker at full accent, move focus back to the editor. At 30 ms the marker color is `Some`, and its alpha is below the full alpha. At 400 ms it is `None`.
  - `switching_the_shown_tab_fades_no_group_signal`: with two tabs and the editor focused at rest, show the other tab. On the next frame and at 30 ms, `group_title_color` of the active group of each tab is the focus color.
  - `a_closed_group_leaves_no_marker`: close one of two groups while the keyboard is on FILES. `target_marker_color` of the closed group is `None` on the next frame.
  - `a_zoom_changes_the_marker_at_once`: zoom a slot while a group wears the marker. On the next frame `target_marker_color` is `None`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_focus`. Expected: FAIL, the two functions do not exist.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.
- [ ] **Step 5: Mutation check.** In `group_title_color`, read `layout.focused()` again. Run `cargo test -p kimun-gui -- the_group_title_fades`. Expected: FAIL. Put it back and run it again. Expected: it passes.

---

### Task 3: The rail cell cursor

**Files:**
- Modify: `gui/src/workspace.rs` (`render_rail`, `render_rail_cell`)
- Test: `gui/src/workspace/motion_focus_tests.rs`

**Interfaces:**
- Consumes: Task 1's `FocusTarget::RailCursor`, `focus_amount` and `focus_color`.
- Produces, in `workspace.rs`:
  - `rail_glyph_color(&self, view: DrawerView, active: bool, cx: &App) -> Rgba` returns the accent if `active` is true. Otherwise it returns `focus_color(muted, bright, RailCursor(view))`.
  - `rail_cursor_ring(&self, view: DrawerView, cx: &App) -> Option<Rgba>` returns `None` if the amount of `RailCursor(view)` is 0. Otherwise it returns the accent with its alpha mixed from 0 by the amount.
  - `render_rail_cell(&self, view, active, cx)` loses its `cursor: bool` argument. It reads the two functions above. `render_rail` loses its `focused` variable and the cursor test.

- [ ] **Step 1: Write the failing tests** in `motion_focus_tests.rs`, with the rail focused:
  - `the_rail_cursor_ring_follows_the_arrow_keys`: put the cursor on the first rail view and let it rest. Move the cursor to the second view. At 30 ms the ring of the first view is `Some`, and its alpha is below the full alpha. The ring of the second view is `Some`, and its alpha is above 0. At 400 ms the first ring is `None` and the second is the full accent.
  - `the_rail_glyph_fades_between_muted_and_bright`: take a view that is not shown, and move the cursor onto it. At 30 ms its glyph color is strictly between `muted` and `bright`. At 400 ms it is `bright`. A shown view keeps the accent on every frame.
  - `a_rail_with_no_focus_draws_no_cursor`: with the editor focused at rest, `rail_cursor_ring` is `None` for every view.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_focus`. Expected: FAIL, the two functions do not exist.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass, including the rail tests of the earlier slices.
- [ ] **Step 5: Mutation check.** In `rail_cursor_ring`, return the ring as soon as `is_focused` is true. Run `cargo test -p kimun-gui -- the_rail_cursor_ring`. Expected: FAIL. Put it back and run it again. Expected: it passes.

---

### Task 4: Gates, the manual feel check, and the docs

**Files:**
- Modify: `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`, `CONTEXT.md`, `gui/src/workspace/motion.rs` (module doc)

- [ ] **Step 1: Run the seven gates** from the `ci-gates-before-push` memory, cold. Expected: all pass.
- [ ] **Step 2: Make sure that** `git diff --stat -- tui core` shows no change, and that the boundary grep of Global Constraints prints nothing.
- [ ] **Step 3: Search** `gui/src/workspace*` for `layout.focused() ==`. Expected: only the table in `focus.rs` and code that does not pick a color. Name any other hit in the report.
- [ ] **Step 4: Run the app** with `cargo run -p kimun-gui`. Split the editor into two groups. Move focus between the groups, the slots, the editor and the rail, with the keyboard and the mouse. Walk the rail with the arrow keys. Switch tabs. Open a new slot. Report what feels wrong. Tests cannot judge feel.
- [ ] **Step 5: Amend ADR-0060 decision 11.** One list names every thing that can look focused, and one table says when it is. Every signal mixes its two colors through one helper. A thing that appears after the first frame fades in. Update the recipe in the module doc of `motion.rs`: a new focus signal is one entry in the list, one line in the table and one call to the helper. Rename the term in `CONTEXT.md` if it names the old three signals.
- [ ] **Step 6: Report** to the user that the plan is green, and name any finding left open.
