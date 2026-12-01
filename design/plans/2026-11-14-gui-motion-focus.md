# GUI Motion: The Focus Indicator Fades

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Focus moves from one view to another. The three signals that show the focused view then change color over time. The border of the surface fades. The title of a slot fades. The focus bar of the rail fades. The old view fades out while the new view fades in.

**Architecture:** Each focus target (a slot, the editor, the rail) gets a number from 0 to 1, its focus amount, in the presence store. The number moves over the quick speed with no delay in either direction. Each signal mixes its resting color and its focus color by that number. The mix is one pure function, and each signal gets a small function that returns its color, so tests read colors without a screenshot.

**Tech Stack:** Rust, `gpui-kit` 0.9.1 motion, the headless window tests of the earlier slices.

**Spec:** `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`. Read the module doc of `gui/src/workspace/motion.rs` (it has the recipe for a new widget), `leaf_border` and `render_slot_header` in `gui/src/workspace/tree_view.rs`, and `focus_bar` in `gui/src/workspace.rs` first.

## Global Constraints

- Motion is presentation only. The layout tree, the keyboard focus and the saved layout change at once. Only the color catches up.
- Nothing under `tui/src/logic` or `core` changes.
- Speed: quick (120 ms) with the kit's ease-out. No call site passes a raw duration or curve.
- Only the `workspace::motion` module (`motion.rs` and the files under `motion/`) names the kit's motion types. The boundary check is `grep -rn "gpui_kit::base::motion" gui/src | grep -v "gui/src/workspace/motion"`, and it must print nothing.
- The model decides what is focused. The element ids and roles that follow the focus stay instant: `slot-header-focused` and the accessibility labels do not wait for the fade.
- Reduced motion (`[gui] reduce_motion`) makes the colors change at once. The existing tests run with reduced motion, so they keep their assertions.
- The user commits. Do not run `git commit`. End each task by reporting that its tests pass.
- Before the work is called done, run the seven gates in the `ci-gates-before-push` memory. Touch the sources with `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +` first, so clippy runs cold.

## Review Focus

- Focus that moves from A to B and back to A in 60 ms does not jump. The kit retargets from the value on screen.
- A slot removed from the tree has no border. The slot that takes the focus fades in. A slot that is hidden while it has focus fades its border out while it closes.
- A window with no focus on any slot, such as the rail focused, draws no stray focus bar and no focus border at rest.
- The first frame of a window, a restore and a workspace switch draw the final colors at once.
- A change of theme while a fade runs uses the new theme's colors on the next frame.

---

## File Structure

- Modify `gui/src/theme.rs`: `mix`.
- Modify `gui/src/workspace/motion.rs`: `MotionKey::Focus`, `MotionKey::staged`, the plain timing in `Motion::sample`, the specs in `motion_specs`, the module doc recipe.
- Modify `gui/src/workspace/tree_view.rs`: `leaf_border`, `render_slot_header`, a new `slot_title_color`.
- Modify `gui/src/workspace.rs`: `focus_bar`, a new `focus_bar_color`, `focus_amount`.
- Create `gui/src/workspace/motion_focus_tests.rs` for the integration tests, and add the store tests to `motion_tests.rs`.

---

### Task 1: A color mix

**Files:**
- Modify: `gui/src/theme.rs`

**Interfaces:**
- Produces, in `gui/src/theme.rs`: `pub fn mix(from: Rgba, to: Rgba, amount: f32) -> Rgba`. It mixes each channel, alpha included, in a straight line. The amount is limited to the range 0 to 1. At 0 the result is `from`. At 1 the result is `to`.

- [ ] **Step 1: Write the failing tests** in the test module of `theme.rs`:
  - `mix_returns_each_end_at_the_limits`: amounts 0.0 and 1.0 give `from` and `to`.
  - `mix_is_halfway_at_one_half`: black and white at 0.5 give a grey of 0.5 in every channel.
  - `mix_limits_the_amount`: amounts -1.0 and 2.0 give `from` and `to`.
  - `mix_moves_alpha_too`: mix a transparent copy of a color with the color at 0.5. The alpha is half of the color's alpha. The red, green and blue are the same.
- [ ] **Step 2: Run** `cargo test -p kimun-gui theme`. Expected: FAIL, `mix` does not exist.
- [ ] **Step 3: Implement** `mix` in `theme.rs`.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.

---

### Task 2: A focus amount in the store

**Files:**
- Modify: `gui/src/workspace/motion.rs`, `gui/src/workspace.rs`
- Test: `gui/src/workspace/motion_tests.rs`, `gui/src/workspace/motion_focus_tests.rs`

**Interfaces:**
- Consumes: Task 1 is not needed here.
- Produces, in `gui/src/workspace/motion.rs`:
  - `MotionKey::Focus(Focus)`: the focus amount of a focus target. `lingers` is false for it.
  - `MotionKey::staged(self) -> bool`: false for `Focus`, true for every other key. A key that is not staged moves its frame and its content together, over the speed's whole duration, with no delay. `Presence::frame` is its amount.
  - In `Motion::sample`, the transition policy of a key that is not staged is `Transition::new(speed.duration())` for both values, with no delay, in both directions.
  - `Motion::try_presence(&self, key: MotionKey) -> Option<Presence>`: `None` for a key the store does not hold.
  - In `Workspace::motion_specs`, one `Spec` for `Focus::Rail`, one for `Focus::Leaf(Leaf::Editor)` and one for each slot. `present` is true if `self.layout.focused()` equals that focus. The speed is `Speed::Quick` and the start is `Enter::AtRest`.
- Produces, in `gui/src/workspace.rs`: `Workspace::focus_amount(&self, focus: Focus) -> f32`. It returns the frame value of the focus key. If the store does not hold the key, it returns 1.0 when the model focuses `focus` and 0.0 otherwise.
- The module doc recipe says that a key can be unstaged, and names `MotionKey::staged` beside `MotionKey::lingers`.

- [ ] **Step 1: Write the failing tests:**
  - In `motion_tests.rs`, `an_unstaged_key_moves_with_no_delay_in_both_directions`: sample a `MotionKey::Focus(Focus::Rail)` key as present with `Enter::AtRest`, then as not present. After `wait(30)` its frame is strictly between 0 and 1 and below its start. Then sample it as present again. After `wait(30)` its frame is above the last value. A staged key (a `Slot`) in the same test still shows no frame change in the first 30 ms of a close.
  - In `motion_tests.rs`, `try_presence_is_none_for_a_key_never_sampled`.
  - In `motion_focus_tests.rs`, `focus_moving_between_slots_moves_two_amounts`: with FILES and the editor and motion on, focus the FILES slot and let it rest. Move focus to the editor. On the next frame the amount of FILES is below 1 and the amount of the editor is above 0. Together they are about 1.0. At 400 ms the amounts are 0 and 1.
  - In `motion_focus_tests.rs`, `a_focus_that_goes_back_does_not_jump`: move focus A to B, `wait(60)`, move it back to A. On the next frame the amount of A is within 0.05 of its value on the frame before.
  - In `motion_focus_tests.rs`, `the_first_frame_draws_the_final_amounts`: open a window and draw one frame. The amount of the focused target is 1.0.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion`. Expected: FAIL, the new items do not exist.
- [ ] **Step 3: Implement** the interfaces above. Add `mod motion_focus_tests;` to `workspace.rs` under `#[cfg(test)]`.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass.
- [ ] **Step 5: Mutation check.** In `Motion::sample`, make `staged` true for every key. Run `cargo test -p kimun-gui -- an_unstaged focus_moving`. Expected: both FAIL. Put it back and run them again. Expected: they pass.

---

### Task 3: The three signals use the amount

**Files:**
- Modify: `gui/src/workspace/tree_view.rs` (`leaf_border`, `render_slot_header`), `gui/src/workspace.rs` (`focus_bar`)
- Test: `gui/src/workspace/motion_focus_tests.rs`

**Interfaces:**
- Consumes: Task 1's `theme::mix` and Task 2's `Workspace::focus_amount`.
- Produces:
  - `leaf_border(&self, focus: Focus, cx: &App) -> Rgba` returns `mix(divider, focus_border, focus_amount(focus))`.
  - `slot_title_color(&self, slot: SlotId, cx: &App) -> Rgba` in `tree_view.rs` returns `mix(foreground, focus_border, focus_amount(Focus::Leaf(Leaf::Slot(slot))))`. `render_slot_header` uses it for `text_color`. Its element id and role still follow the model's `focused`.
  - `focus_bar_color(&self, focus: Focus, cx: &App) -> Option<Rgba>` in `workspace.rs` returns `None` if the amount is 0. Otherwise it returns `focus_border` with its alpha multiplied by the amount, made with `mix` from a transparent copy of the color. `focus_bar` draws the bar while this is `Some`, and no longer tests `layout.focused() == focus`.

- [ ] **Step 1: Write the failing tests** in `motion_focus_tests.rs`, each with motion on:
  - `the_border_fades_between_the_two_colors`: read `leaf_border` of the old focus. On the frame after the move it is the focus color. At 30 ms it is strictly between the two colors. At 400 ms it is the divider color. The new focus does the reverse.
  - `the_slot_title_fades_with_its_border`: read `slot_title_color` of the slot that gains focus. On the first frame it is the foreground color. At 30 ms it is strictly between the two colors. At 400 ms it is the focus color.
  - `the_rail_bar_fades_in_and_out`: focus the rail. `focus_bar_color(Focus::Rail)` is `None` before, has alpha strictly between 0 and the full alpha at 30 ms, and the full focus color at 400 ms. Move focus away. It is `Some` at 30 ms and `None` at 400 ms.
  - `at_rest_only_the_focused_target_shows_a_focus_color`: with the editor focused and everything at rest, `leaf_border` of every slot is the divider color, and `focus_bar_color` of the rail is `None`.
  - `closing_a_focused_slot_hands_the_focus_to_a_neighbor_that_fades_in` and `hiding_a_focused_slot_fades_its_border_out_while_it_closes`: the two ways a focused slot goes away.
- [ ] **Step 2: Run** `cargo test -p kimun-gui motion_focus`. Expected: FAIL, the signals still change at once.
- [ ] **Step 3: Implement** the interfaces above.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`. Expected: all tests pass, and the older tests that read focus colors, which run with reduced motion, keep their assertions.
- [ ] **Step 5: Mutation check.** In `leaf_border`, ignore the amount and use the model's focus again. Run `cargo test -p kimun-gui -- the_border_fades`. Expected: FAIL. Put it back and run it again. Expected: it passes.

---

### Task 4: Gates, the manual feel check, and the ADR

**Files:**
- Modify: `design/adr/0060-gui-motion-is-presentation-over-the-kit-primitives.md`, `CONTEXT.md`, `gui/src/workspace/motion.rs` (module doc)

- [ ] **Step 1: Run the seven gates** from the `ci-gates-before-push` memory, cold. Expected: all pass.
- [ ] **Step 2: Make sure that** `git diff --stat -- tui core` shows no change, and that the boundary grep of Global Constraints prints nothing.
- [ ] **Step 3: Run the app** with `cargo run -p kimun-gui`. Move focus between two slots, between a slot and the editor, and to the rail, with the keyboard and with the mouse. Press the focus keys twice in a row, fast. Report what feels wrong. Tests cannot judge feel.
- [ ] **Step 4: Amend ADR-0060.** Add a decision about the focus indicator. It is a number per focus target in the presence store. The number is an unstaged key that moves with no delay. Each signal mixes its two colors by that number. Add the term "Focus amount" to the "GUI motion" section of `CONTEXT.md`.
- [ ] **Step 5: Report** to the user that the plan is green, name the tuning value (the quick speed) and any finding left open.
