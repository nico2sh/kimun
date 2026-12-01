# Rail Position and Visibility Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans. Steps use checkbox (`- [ ]`) syntax.

**Goal:** The GUI rail can sit at the left, right, top or bottom of the window, and the user can hide it. Both choices are saved.

**Architecture:** One toolkit-free type, `RailPosition`, with the rotation rules as plain functions. Two `[gui]` settings keys. The workspace view reads them for geometry, rail keys, focus order and the footer button.

**Tech Stack:** Rust, GPUI via `gpui-kit`. Tests: `cargo test -p kimun-notes --lib <filter>` (logic and settings), `cargo test -p kimun-gui <filter>` (GUI, `#[gpui_kit::test]`).

**Spec:** `design/adr/0055-the-rail-has-a-position-and-can-be-hidden.md`. Background: ADR-0052 (tree, presets), ADR-0054 (placement, rail keys).

## Global Constraints

- The TUI does not change behavior. `ToggleRail` is a new shared action that the TUI leaves unbound. `cargo test -p kimun-notes --lib` stays green at every task.
- Logic modules name no `ratatui`, `crossterm` or `gpui` (CI greps `logic/`).
- No new crate. No drag of the rail, no new drop zones.
- The user commits himself: no commit steps. Each task ends by reporting green. The full gate set (fmt, boundary grep, check-host-fs, cold clippy, bench check, rustdoc `-D warnings`, docs build, `cargo test --workspace`) runs only in the last task.
- GUI wording: "slot", "view", "rail". Never "drawer".
- A missing or invalid setting reads as the default (`left`, shown). An invalid value is logged once.
- Tests that need the sources beside the Thread use a 4000px window. The default test window is narrow.

## Review Focus

1. Many places use `RAIL_REMS` (`tree_area`, the shell row, the zoom area, drop-zone bounds). Each now depends on the position. A missed one clips the tree by the rail's thickness (Task 4).
2. The move chords from the rail follow the table in ADR-0055 §6 for all four positions. That includes "not handled, so the key passes on" (Task 5).
3. Hiding the rail while it has the keyboard never leaves focus on an undrawn leaf. It also never leaves the focus cycle on the rail (Task 6).
4. A preset without `rail` leaves the position alone. A preset with `rail` sets it and never touches `rail_hidden` (Task 3).
5. A `top` rail does not draw under the title bar. A `bottom` rail sits under the whole tree, so each editor group's footer stays above it (Task 4).

---

## File Structure

Create: `tui/src/logic/layout_tree/rail.rs` (the type and its rules), `gui/src/workspace/rail_tests.rs`.

Modify:

- `tui/src/logic/layout_tree/mod.rs`: `slot_beside_rail`. Also `focus_dir_among`, when it names the rail.
- `tui/src/settings/gui.rs`: the two keys.
- `tui/src/logic/layout_tree/spec.rs`: the preset `rail` key.
- `tui/src/logic/actions.rs` and `tui/src/keys/action_shortcuts.rs`: `ToggleRail`.
- `gui/src/shell_layout.rs`, `gui/src/keymap.rs`, `gui/src/status_row.rs` (the footer button).
- `gui/src/workspace.rs`: rail render, keys, focus, toggle.
- `gui/src/workspace/tree_view.rs`: `tree_area`.
- `gui/src/workspace/presets.rs`, `palette.rs`, `preferences.rs`.
- `CONTEXT.md`, the end-user docs page for the GUI layout, and one pointer line in ADR-0054 §9.

---

### Task 1: The `RailPosition` type and its rules

**Files:**
- Create: `tui/src/logic/layout_tree/rail.rs`
- Modify: `tui/src/logic/layout_tree/mod.rs` (declare the module, `slot_beside_rail`)
- Test: `tui/src/logic/layout_tree/tests.rs`

**Interfaces:**
- Produces:
  - `enum RailPosition { Left, Right, Top, Bottom }`, `Default = Left`, serde as lowercase strings (`"left"`).
  - `RailPosition::horizontal(self) -> bool` (true for `Top` and `Bottom`).
  - `RailPosition::toward(self) -> Dir`: the direction from the rail into the layout (`Left` gives `Right`, `Right` gives `Left`, `Top` gives `Down`, `Bottom` gives `Up`).
  - `RailPosition::place_dir(self, dir: Dir) -> bool`: true for the two directions along the rail's axis.
  - `LayoutTree::slot_beside_rail(&self, rail: RailPosition) -> Option<SlotId>` (replaces the no-argument form).

- [ ] **Step 1: Tests**
  - `rail_position_reads_and_writes_lowercase`: round trip through TOML for all four values, and an unknown string is an error.
  - `toward_points_into_the_layout`: the four values map as in the ADR table.
  - `place_dir_is_the_axis_pair`: `Left` and `Right` rails place on `Up` and `Down` only. `Top` and `Bottom` place on `Left` and `Right` only.
  - `slot_beside_rail_follows_the_edge`: a tree with slots at the four corners of a split. `Left` gives the leftmost then topmost, `Right` the rightmost then topmost, `Top` the topmost then leftmost, `Bottom` the bottommost then leftmost.
- [ ] **Step 2:** Implement. Keep the old tests of `slot_beside_rail` (lines near `tests.rs:1077`) passing with `RailPosition::Left`.
- [ ] **Step 3:** `cargo test -p kimun-notes --lib layout_tree` green. Update the one GUI call site (`gui/src/workspace.rs`, `slot_beside_rail`) to pass `RailPosition::default()` for now.

---

### Task 2: Saved settings

**Files:**
- Modify: `tui/src/settings/gui.rs`
- Test: same file (its `tests` module)

**Interfaces:**
- Produces: `GuiSettings::rail() -> RailPosition`, `set_rail(RailPosition)`, `rail_hidden() -> bool`, `set_rail_hidden(bool)`. Keys `rail` and `rail_hidden` in `[gui]`. Setting the default removes the key, as `set_layout_preset(None)` does.
- `apply_changes(before, after)` (line near 172) carries both keys.

- [ ] **Step 1: Tests**
  - `rail_reads_default_when_absent_blank_or_invalid`: absent, `rail = "diagonal"` and `rail = 3` all read `Left`.
  - `rail_round_trips_and_default_removes_the_key`.
  - `rail_hidden_reads_default_false_and_round_trips`: a non-boolean reads `false`.
  - `apply_changes_carries_rail_and_rail_hidden`.
  - `other_gui_keys_are_left_alone`: writing `rail` keeps `layout`, `layout_preset` and key overrides.
- [ ] **Step 2:** Implement. The GUI crate reads these through `GuiSettings`, never a raw table.
- [ ] **Step 3:** `cargo test -p kimun-notes --lib settings::gui` green.

---

### Task 3: Presets set the position

**Files:**
- Modify: `tui/src/logic/layout_tree/spec.rs`, `gui/src/workspace/presets.rs`
- Test: `tui/src/logic/layout_tree/` spec tests, `gui/src/workspace/preset_tests.rs`

**Read first:** `ChildSpec` flattens `NodeSpec`, which has `deny_unknown_fields`. Serde does not combine `flatten` with `deny_unknown_fields` reliably. Check how `validate_presets` reads the table, then pick one of two ways: take `rail` out of the preset's root table before the `ChildSpec` parse, or add `PresetSpec { rail: Option<RailPosition>, root: ChildSpec }` with its own `Deserialize`. Choose the one that keeps the existing error messages ("the root node of preset ...") unchanged. Write the choice in one comment.

**Interfaces:**
- Produces: `PresetFile.preset` entries expose `rail: Option<RailPosition>` beside the root spec. `parse_presets` accepts `rail` only on the preset's root table and names a bad value with its preset.

- [ ] **Step 1: Tests**
  - `a_preset_with_rail_parses_and_the_tree_is_unchanged`.
  - `a_preset_with_a_bad_rail_names_the_preset`: the message contains `preset "x"` and the bad value.
  - `rail_on_an_inner_node_is_an_error` (the existing unknown-field message).
  - GUI: `applying_a_preset_with_rail_records_it_and_leaves_rail_hidden`.
  - GUI: `applying_a_preset_without_rail_keeps_the_position`.
  - GUI: `reset_to_default_puts_the_rail_at_left_and_keeps_rail_hidden`.
  - GUI: `reset_to_preset_applies_the_rail_of_that_preset`.
- [ ] **Step 2:** Implement in `presets.rs`: apply records `rail` through `GuiSettings::set_rail` in the same write as the layout. Reset to default calls `set_rail(Left)`.
- [ ] **Step 3:** Both test filters green.

---

### Task 4: Geometry for all four positions

**Files:**
- Modify: `gui/src/shell_layout.rs`, `gui/src/workspace.rs`, `gui/src/workspace/tree_view.rs`
- Test: `gui/src/workspace/rail_tests.rs`

**Read first:** every use of `RAIL_REMS` (`rtk grep -rn RAIL_REMS gui/src`) and where the shell row puts `render_rail` beside the tree. Zoom's "everything right of the rail" area and the drop-zone bounds read the tree's own rectangle, so they need no change. Read them to make sure that this holds. Write one sentence about it in the task report.

**Interfaces:**
- Produces: `RAIL_REMS` is the thickness for every position. `tree_area(window)` subtracts the thickness from the width for `Left` and `Right`. It subtracts it from the height for `Top` and `Bottom`. While the rail is hidden, it subtracts nothing. `render_rail` lays cells out in a column for vertical rails and in a row for horizontal ones. The border is on the edge that faces the tree.

- [ ] **Step 1: Tests** (default test window plus a wide one)
  - `a_left_rail_is_a_column_at_the_left_edge`: bounds are `RAIL_REMS` wide and full height. This is the current behavior and must not change.
  - `a_right_rail_is_a_column_at_the_right_edge`.
  - `a_top_rail_is_a_row_below_the_title_bar`: its top equals the title bar's bottom.
  - `a_bottom_rail_is_a_row_under_the_tree`: its bottom equals the window's bottom and the tree's bottom equals its top.
  - `the_tree_gets_the_rest_for_each_position`: tree width plus rail width equals the window width for `Left` and `Right`, and the same for heights with `Top` and `Bottom`.
  - `a_horizontal_rail_keeps_every_cell_and_the_pinned_cell_last`: the same cell ids, in the same order, with the settings cell at the end.
  - `the_side_toggles_keep_their_ids_and_chords_in_every_position`.
- [ ] **Step 2:** Implement. Read the position from `GuiSettings` once per frame, not per cell. Cells in a horizontal rail get a fixed width equal to their height, and `mx_1` becomes `my_1`.
- [ ] **Step 3:** `cargo test -p kimun-gui rail` green and `cargo test -p kimun-gui` green (the old rail tests are the regression check).

---

### Task 5: Rail keys, focus order and the slot beside the rail

**Files:**
- Modify `gui/src/workspace.rs`: `rail_key`, `place_from_rail`, the `Dir::Right` rule near line 1863, `cycle_focus`, `focus_dir`.
- Also modify `tui/src/logic/layout_tree/mod.rs`, when `focus_dir_among` names the rail.
- Test: `gui/src/workspace/rail_tests.rs`, `gui/src/workspace/placement_tests.rs`

**Read first:** how `focus_dir_among` treats `Focus::Rail` today. A directional focus step from the rail into the layout must use `RailPosition::toward`. When the rail is on that edge, a step from the layout toward it must land on the rail.

- [ ] **Step 1: Tests**
  - `plain_arrows_move_the_cursor_along_the_rails_axis`: Up and Down for `Left` and `Right`, Left and Right for `Top` and `Bottom`. The cross-axis arrows are not handled.
  - Four tests, one per position, for the ADR-0055 §6 table. The two place directions make a new slot. The `toward` direction shows the view in the slot beside the rail. The other direction returns "not handled".
  - `place_from_rail_falls_back_to_the_slot_beside_the_rail_for_each_position`.
  - `directional_focus_reaches_and_leaves_the_rail_on_its_edge`: for right, top and bottom.
  - Logic tests for `focus_dir_in` and `facing`.
  - No focus-cycle test: the cycle wraps, so the rail's place in the list changes nothing (ADR-0055 §10). The drag source code is unchanged, so no new drag test.
- [ ] **Step 2:** Implement with the Task 1 helpers. No new key table: one function maps `(RailPosition, Dir)` to `Place | Show | Pass`.
- [ ] **Step 3:** `cargo test -p kimun-gui` green.

---

### Task 6: Hide and show the rail

**Files:**
- Modify: `tui/src/logic/actions.rs`, `tui/src/keys/action_shortcuts.rs` (new shared action `ToggleRail`, unbound in the TUI), `gui/src/keymap.rs`, `gui/src/workspace.rs`, the footer file (`rtk grep -rn ZOOM_RESTORE_ID gui/src`), `gui/src/workspace/palette.rs`
- Test: `gui/src/workspace/rail_tests.rs`, `gui/src/keymap/tests.rs`, `gui/src/workspace/footer_tests.rs`

**Read first:** `actions.rs` lists each action in several places (name, parse, sort order, group). Copy what `ToggleRightDrawer` does at each. The GUI `default_chords` match has no wildcard, so the build fails until `ToggleRail` has chords.

**Interfaces:**
- Produces: `ActionShortcuts::ToggleRail`, default chord `primary+shift+a` in `Scope::Everywhere`. `Workspace::toggle_rail(window, cx)` flips `rail_hidden`, saves it, and moves focus by ADR-0055 §9. A button (`status-rail-toggle`) at the start of each footer (`status_row::render`), which every editor group and a zoomed slot draw. Palette row "Toggle rail".

- [ ] **Step 1: Tests**
  - Keymap: `toggle_rail_defaults_to_primary_shift_a_everywhere`, no chord clash in the existing "no two defaults share a chord" test, and no vim twin is made.
  - `toggle_rail_hides_the_rail_and_gives_the_tree_the_whole_window` (all four positions).
  - `a_hidden_rail_is_not_in_the_focus_cycle_or_directional_focus`.
  - `hiding_with_the_rail_focused_moves_focus_to_the_last_focused_slot`, `... else the editor group`.
  - `showing_the_rail_does_not_take_the_keyboard`.
  - `the_footer_button_toggles_and_names_the_chord_in_its_tooltip`.
  - `the_footer_button_icon_follows_the_position_and_is_lit_when_shown`.
  - `hidden_state_is_saved_and_restored`: a new window reads `rail_hidden` from the saved settings.
  - `the_side_toggle_chords_still_work_with_the_rail_hidden`.
  - `zoom_and_a_hidden_rail_do_not_interact`: zoom on and off keeps the hidden state.
  - TUI: the existing action-list tests stay green with `ToggleRail` unbound.
- [ ] **Step 2:** Implement. The keyboard help (`keyboard_help.rs`) lists the new chord through its normal path. Check `keyboard_help_tests.rs` for a count that changes.
- [ ] **Step 3:** `cargo test -p kimun-gui` and `cargo test -p kimun-notes --lib` green.

---

### Task 7: Commands and Preferences for the position

**Files:**
- Modify: `gui/src/workspace/palette.rs`, `gui/src/workspace/preferences.rs`
- Test: `gui/src/workspace/palette_tests.rs`, `gui/src/workspace/preferences_tests.rs`

**Read first:** how `PresetCommand` rows are built (`presets.rs`, `label()`) and how the window decorations control writes through `AppSettings::update_gui_at`. Copy that path for `set_rail`.

- [ ] **Step 1: Tests**
  - `the_palette_offers_one_row_per_rail_position`: labels `Rail position: Left`, `Right`, `Top`, `Bottom`. The current position is marked and its row does nothing.
  - `choosing_a_position_moves_the_rail_and_saves_it`.
  - `preferences_shows_the_rail_position_beside_window_decorations`.
  - `changing_the_preference_moves_the_rail_in_the_open_window_and_writes_config`.
  - `a_position_command_does_not_change_rail_hidden`.
- [ ] **Step 2:** Implement. A position change never moves focus and never changes the layout tree. Add a test that asserts the tree and the saved `[gui.layout]` are equal before and after.
- [ ] **Step 3:** Both test filters green.

---

### Task 8: Docs and the full gate set

**Files:**
- Modify: `CONTEXT.md`, `design/adr/0054-placing-a-view-is-one-step-and-slots-are-never-left-empty.md` (§9), the end-user docs page for the GUI layout (`rtk grep -rln "Activity rail\|rail" docs`).

- [ ] **Step 1:** `CONTEXT.md`: the **Activity rail** entry gains "its position (left, right, top, bottom) and visibility are window-level settings, not part of the layout tree". The **Layout tree** and **Zoom** entries say "beside the rail" in place of "to the right of the rail". Add the avoid-list note that "sidebar" still means the old file browser.
- [ ] **Step 2:** ADR-0054 §9: add "The movable rail is decided in ADR-0055. The modifier-click on the rail stays deferred."
- [ ] **Step 3:** End-user docs: one short section. The position command, the Preferences control, the `rail` key in a preset, the hide chord and the footer button. Write it in the plain style of the neighboring pages. No plans or ADR links.
- [ ] **Step 4:** Run the full gate set from the memory note "Full CI gate set": fmt, boundary grep, `check-host-fs.py`, cold clippy, bench check, rustdoc `-D warnings`, docs build, `cargo test --workspace`. Report each result. The nvim backend path needs a live nvim and is not covered by the suite, so say that in the report.
- [ ] **Step 5:** Manual check on a real window, by the user. Try all four positions. Hide and show the rail by chord and by button. Use a narrow window. On macOS, check a top rail against the traffic-light buttons. On Windows or Linux, check a window with system decorations.
