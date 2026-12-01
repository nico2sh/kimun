# Slot Placement Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans. Steps use checkbox (`- [ ]`) syntax.

**Goal:** Put a view where the user wants it in one step: split asks for a view, a move toward nothing makes a slot, a vacated slot closes, the rail can place, and one chooser lists destinations.

**Architecture:** Two new logic operations on `LayoutTree` (place a view in a new slot beside a slot, close a vacated slot), then GUI commands on top of them, a small chooser modal reused for the split and for "Move view to…", and a header button.

**Tech Stack:** Rust, GPUI via `gpui-kit`. Tests: `cargo test -p kimun-notes --lib layout_tree` (logic), `cargo test -p kimun-gui <filter>` (GUI, `#[gpui_kit::test]`).

**Spec:** `design/adr/0054-placing-a-view-is-one-step-and-slots-are-never-left-empty.md` (amends ADR-0052 §2); ADR-0052, ADR-0053 for the model.

## Global Constraints

- The TUI is unaffected: no behaviour change in `tui/src/logic/layout/mod.rs`, `app_screen/panel_set.rs` or TUI tests. `cargo test -p kimun-notes --lib` stays green at every task.
- Logic modules name no `ratatui`, `crossterm`, `gpui` (CI greps `logic/`).
- No new crate. No floating placement.
- The user commits himself: **no commit steps**; each task ends by reporting green. Full gate set (fmt, boundary grep, check-host-fs, cold clippy, bench check, rustdoc `-D warnings`, `cargo test --workspace`) only in the last task.
- GUI wording: "slot", "view"; never "drawer".
- Tests that need the sources beside the Thread use a 4000px window; the default test window is narrow.

## Review Focus

1. Moving the only view of a slot toward nothing: nothing changes and nothing flashes an error (Task 2).
2. A move that vacates a slot while that slot is zoomed or holds the keyboard: focus and zoom go to the view's new slot, nothing is lost (Task 2).
3. Split chooser with every view already shown, or cancelled with Esc: the tree is unchanged (Task 3).
4. The built-in default's empty right slot is never closed by these rules: only a slot a command just vacated closes (Task 2).
5. A placement that would leave a view in two slots, or a hidden view moved: the view is placed once, shown in the new slot (Task 1).

---

## File Structure

Modify: `tui/src/logic/layout/node.rs` (split before or after), `tui/src/logic/layout_tree/mod.rs` (+ `tests.rs`), `gui/src/workspace.rs` (move, split, rail, focus memory), `gui/src/workspace/palette.rs` (row), `gui/src/workspace/tree_view.rs` (header button), `gui/src/keymap.rs` and the keyboard help labels only if a label changes.

Create: `gui/src/workspace/view_chooser.rs` (the chooser modal), `gui/src/workspace/placement_tests.rs`.

---

### Task 1: Place a view in a new slot beside a slot

**Files:**
- Modify: `tui/src/logic/layout/node.rs`, `tui/src/logic/layout_tree/mod.rs`
- Test: `tui/src/logic/layout_tree/tests.rs`

**Interfaces:**
- Produces:
  - `Node<L>::split_leaf_at(&mut self, target: &L, axis: Axis, new: L, before: bool) -> bool`: `split_leaf` is today's `before = false`; make `split_leaf` call it.
  - `LayoutTree<V>::place_beside(&mut self, view: V, target: SlotId, dir: Dir) -> Result<SlotId, TreeError>`: splits `target` along the axis of `dir` (Up, Down → vertical; Left, Right → horizontal), the new slot before `target` for Up and Left, after it for Down and Right, and moves `view` into it shown (it leaves its old slot, as by `move_view`). `NoSuchSlot` when `target` is absent. Focus is unchanged. It does not close the slot the view left (Task 2 does).
  - `LayoutTree<V>::vacate_close(&mut self, slot: SlotId) -> Option<SlotId>`: closes `slot` when it holds no views at all and is not the only slot, returning the slot that absorbed it; `None` otherwise.
  - `TreeError::OnlyView` is not needed: the GUI decides what to do for a lone view.

- [ ] **Step 1: Tests** (names and assertions)
  - `place_beside_down_puts_the_view_in_a_new_slot_below`: tree with slot A holding `[x, y]` (x shown); `place_beside(x, A, Dir::Down)` returns B; `view_slot(&x) == Some(B)`, `shown(B) == Some(x)`, `slot_views(A) == [y]`, and in reading order B follows A vertically (`regions()` has B's top at A's bottom).
  - `place_beside_up_and_left_put_the_new_slot_first`: for `Up` and `Left`, the new slot's rectangle is above / left of A's.
  - `place_beside_a_hidden_view_shows_it_in_the_new_slot`: x hidden in A; after the call it is shown in B.
  - `place_beside_an_absent_slot_changes_nothing`: returns `NoSuchSlot`, the tree equals its clone from before.
  - `place_beside_reuses_a_split_along_the_same_axis`: A already in a vertical split with C; placing below A gives three siblings (no extra nesting), A's weight halved.
  - `vacate_close_closes_an_empty_slot_and_not_the_last`: after `place_beside` leaves A with no views, `vacate_close(A)` returns the absorbing slot and A is gone; with a single slot it returns `None`.
  - `vacate_close_keeps_a_slot_with_hidden_views`: A holds one hidden view; `vacate_close(A)` is `None`.
- [ ] **Step 2:** Run `cargo test -p kimun-notes --lib layout_tree` → FAIL (methods missing).
- [ ] **Step 3:** Implement `split_leaf_at` (insert the new child at `i` instead of `i + 1` for `before`, and for the leaf-becomes-split case order the two children by `before`), `place_beside` (reuse `split_slot`'s id allocation; the new slot gets the view through `move_view`) and `vacate_close` (use `close_slot`).
- [ ] **Step 4:** Run `cargo test -p kimun-notes --lib` → PASS.

---

### Task 2: Moving toward nothing makes a slot; a vacated slot closes

**Files:**
- Modify: `gui/src/workspace.rs` (`move_view`, `move_view_vertically`, `tidy_layout` stays as is)
- Test: `gui/src/workspace/placement_tests.rs` (new)

**Interfaces:**
- Consumes: `LayoutTree::place_beside`, `vacate_close` (Task 1), existing `move_view_dir`, `stacked`, `opened_empty`.
- Produces: `fn spawn_beside(&mut self, view: DrawerView, from: SlotId, dir: Dir, window, cx) -> bool` on `Workspace`; `fn close_if_vacated(&mut self, slot: SlotId) -> bool`.

Rules (ADR-0054 §1, §2):
- `MoveViewToNeighbour(dir)` with the focused slot's shown view, and no slot toward `dir` (the existing `move_view_dir` false, and for Up/Down no drawn stacked slot): if the slot holds other views (`slot_views(from).len() > 1`) place the view with `place_beside(view, from, dir)`; the keyboard follows the view to the new slot; persist. If it is the slot's only view: return handled, change nothing.
- After any move that takes the last view out of a slot, call `vacate_close` on the source unless it is in `opened_empty` (the opened-empty marker is not a vacated slot). Focus lands on the view's new slot; zoom, if it was on the closed slot, moves to the new one.
- `slot_stacked` (the "is there a drawn slot above or below" check) is unchanged.

- [ ] **Step 1: Tests** (GUI, `placement_tests.rs`, helper reuses `slot_tests.rs`'s `open_shell`)
  - `moving_down_with_no_slot_below_spawns_one`: left slot holds FILES (shown) and FIND (hidden); focus FILES, press `alt-shift-down` → two stacked slots on the left, FILES below, FIND... (FIND stays in the upper slot, shown), keyboard on FILES' new slot.
  - `moving_the_only_view_toward_nothing_changes_nothing`: left slot holds only FILES; `alt-shift-down` → layout snapshot equal, no flash.
  - `a_move_that_vacates_a_slot_closes_it`: two stacked left slots with one view each; move the lower slot's view up into the upper (a swap leaves both filled, so use a three-view case: lower slot holds one view, move it `Right` to the editor-side slot): the lower slot is closed, the side shows one slot.
  - `the_default_empty_right_slot_is_not_closed`: default layout; a move that does not touch the right slot leaves its slot in `slots()`.
  - `a_vacating_move_while_zoomed_keeps_zoom_on_the_new_slot`.
  - The user's original flow in two steps: with FILES focused and FIND in the same slot hidden, `alt-shift-down` then check `slot_views` of both slots.
- [ ] **Step 2:** Run `cargo test -p kimun-gui placement` → FAIL.
- [ ] **Step 3:** Implement in `move_view` and `move_view_vertically`; keep the swap behaviour when a neighbour exists.
- [ ] **Step 4:** Run `cargo test -p kimun-gui slot_tests zoom_tests placement` → PASS (existing move tests still describe the join / swap cases; update only those that assumed "nothing that way: nothing happens" for a multi-view slot).

---

### Task 3: Split asks which view the new slot holds

**Files:**
- Create: `gui/src/workspace/view_chooser.rs`
- Modify: `gui/src/workspace.rs` (`split_focused_slot`, modal registration), `gui/src/workspace/modal.rs` (a `ModalKind` for the chooser)
- Test: `gui/src/workspace/placement_tests.rs`

**Interfaces:**
- Produces: `ViewChooser`, a modal list of rows `(label, payload)`: arrow keys and Enter pick, Esc cancels; built on the same kit list the palette uses (`Palette` in `palette.rs` is the model: a `CommandState` plus visible rows). It emits `ChooserEvent::Picked(usize)` and `Cancelled`.
- `fn open_split_chooser(&mut self, axis: TreeAxis, window, cx)`: candidates are the hosted views not shown now (`view_registry::all()` filtered by the capability rules the rail uses, so ASK and semantic follow the server). A pick calls `place_beside(view, slot, dir)` with `dir = Right` for a horizontal split and `Down` for a vertical one, focuses the new slot, saves. With no candidates: flash "Every view is already shown".
- `split_slots` and the "not saved until a view lands" rule are removed if nothing else uses them (grep first).

- [ ] **Step 1: Tests**
  - `split_opens_a_chooser_of_views_not_shown`: press `alt-shift-d` → the chooser is drawn and its rows are exactly the hosted views not shown, in registry order.
  - `picking_a_view_fills_the_new_slot`: pick OUTLINE → two stacked slots, OUTLINE shown in the lower one, focused, saved layout contains it.
  - `escape_in_the_chooser_splits_nothing`: layout snapshot equal.
  - `split_with_every_view_shown_flashes`: show all views, press the chord → flash "Every view is already shown", no chooser.
  - `a_picked_view_that_was_hidden_elsewhere_moves_there`: FIND hidden in the left slot; pick it → it leaves that slot and is shown in the new one.
  - `keys_in_the_chooser_do_not_reach_the_view_below`.
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement the chooser modal and rewire the two split actions.
- [ ] **Step 4:** Run `cargo test -p kimun-gui placement slot_tests` → PASS. Update `slot_tests.rs` tests that expected a split to open an empty slot (they now drive the chooser).

---

### Task 4: The rail places a view above or below the last focused slot

**Files:**
- Modify: `gui/src/workspace.rs` (`move_view_vertically`, a `last_slot: Option<SlotId>` field set wherever a slot takes focus, `focus_slot`'s callers via `apply_focus`)
- Test: `gui/src/workspace/placement_tests.rs`

**Interfaces:**
- `last_slot`: the slot that last held the keyboard (session only), cleared when that slot closes.
- Rail focus, cursor on a view, `MoveViewToNeighbour(Up | Down)`: `place_beside(view, target, dir)` with `target = last_slot` if it still exists and is drawn, else `slot_beside_rail()`. The rail keeps the keyboard. The previous rule (cursor view with no slot into the opened-empty slot) stays for the opened-empty case. Right from the rail: unchanged. Left: unhandled.

- [ ] **Step 1: Tests**
  - `rail_down_places_the_cursor_view_below_the_last_focused_slot`: FILES focused in the left slot, rail focus (`alt-left`), cursor on FIND, `alt-shift-down` → FIND shown in a new slot below FILES' slot, rail keeps the keyboard.
  - `rail_up_places_above`.
  - `rail_down_with_no_focused_slot_yet_uses_the_slot_beside_the_rail`.
  - `last_slot_follows_a_closed_slot`: close the last-focused slot, rail down → falls back to the slot beside the rail.
  - `rail_right_still_shows_in_the_slot_beside_the_rail`.
- [ ] **Step 2–4:** Run → FAIL, implement, → PASS.

---

### Task 5: "Move view to…" chooser and slot header button

**Files:**
- Modify: `gui/src/workspace/view_chooser.rs`, `gui/src/workspace/palette.rs` (row `+window · move view to…`), `gui/src/workspace/tree_view.rs` (header button), `gui/src/keymap.rs` only if a chord is added (none planned)
- Test: `gui/src/workspace/placement_tests.rs`, `gui/src/workspace/palette_tests.rs`

**Interfaces:**
- `fn open_move_chooser(&mut self, slot: SlotId, window, cx)`: rows for the focused slot's shown view: `Into <TITLE> slot` for each other drawn slot (titled by the view it shows), then `New slot above`, `below`, `left of`, `right of`, each with its chord as a hint where one exists. A pick runs `move_view` onto that slot or `place_beside` in that direction, then closes a vacated source (Task 2).
- The slot header gets a small `⋯` button (right edge, ghost style, tooltip "Move view…") that focuses its slot and opens this chooser. The header remains a hook for further actions.
- The palette row runs the same function for the focused slot.

- [ ] **Step 1: Tests**
  - `the_move_chooser_lists_other_slots_and_four_new_sides`.
  - `picking_a_slot_moves_the_view_there` (swap rules as `move_view`).
  - `picking_a_new_side_places_the_view_in_a_new_slot`.
  - `the_header_button_opens_the_chooser_for_its_slot`: clicking the `⋯` of an unfocused slot focuses it and opens the chooser for its view.
  - `the_palette_row_opens_the_move_chooser`.
  - `a_slot_with_a_lone_view_offers_no_new_slot_rows` (nothing to leave behind).
- [ ] **Step 2–4:** Run → FAIL, implement, → PASS.

---

### Task 6: Labels, help, docs, gates

**Files:**
- Modify: keyboard help / palette labels for the changed commands (`split slot right/down` now says it asks for a view; `move view …` says it makes a slot when none is there), `CONTEXT.md` only if a glossary term changed (none expected; the user commits it), ADR-0052's "Deviations" with a line pointing to ADR-0054.
- Test: existing label tests in `keyboard_help_tests.rs`, `palette_tests.rs`.

- [ ] **Step 1:** Update labels and any test asserting the old wording; run `cargo test -p kimun-gui keyboard_help palette` → PASS.
- [ ] **Step 2:** Run the full gate set: `cargo fmt --check`, the boundary grep, `.github/scripts/check-host-fs.py`, cold `cargo clippy --workspace --all-targets`, `cargo check --benches`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --document-private-items`, `cargo test --workspace`. (Known: `gui/src/workspace/layout_writer.rs:11` has a broken intra-doc link to `LayoutWriter::threaded`; fix it if still present.)
- [ ] **Step 3:** Report green. No commit.

## Deferred

Drop zones (drag a view's header or rail entry to a slot edge or centre), and a modifier-click on the rail. Both build on `place_beside` and the destination list from Task 5.
