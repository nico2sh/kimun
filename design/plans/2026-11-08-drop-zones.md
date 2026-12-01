# Drop zones for views (GUI) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans. Steps use checkbox (`- [ ]`) syntax.

**Goal:** Drag a view by its slot header or rail entry onto a slot zone or a window-edge strip to place it (ADR-0054 §8).

**Architecture:** A drag carries a `ViewDrag(DrawerView)` payload. While a drag is live, each drawn slot and the editor area overlay an absolute zone layer (no bounds measuring: the zones are child divs of the cell, edges 25% each, centre the rest). A drop resolves to a `DropTarget`, and `Workspace::drop_view` runs the same steps as `move_picked` / `show_picked` (close vacated slot, focus, `tidy_layout`, save).

**Tech Stack:** Rust, GPUI + gpui-kit (`on_drag`, `drag_over`, `on_drop`, `can_drop` in `elements/div.rs`), `kimun_notes::logic::layout_tree`.

**Spec:** `design/adr/0054-placing-a-view-is-one-step-and-slots-are-never-left-empty.md` §8–§9 (approved 2026-11-08).

## Global Constraints

- GUI crate only; no TUI change, no new keymap action (the chooser and chords stay the keyboard path).
- The rail is a drag source only; it is not a drop target and does not move (§9 defers a movable rail).
- A drop never leaves an empty slot drawn (§1): reuse `close_if_vacated`.
- Nothing happens while zoomed, on the centre of the view's own slot, on an edge when the view is alone in its slot, on release outside a zone, on Esc.
- Gates (all 7, as CI): fmt, clippy `-D warnings`, tests, rustdoc `-D warnings`, bench check, `check-host-fs.py`, `check-logic-layer.sh`. User commits; never run git writes.

## Review Focus

- Drag from the rail of a view that no slot holds: placed by the drop, rail state consistent afterwards.
- Dragging the only view of the last slot on a side onto the other side: the vacated slot is kept undrawn (§1), the target side shows it.
- Drop on a window-edge strip while that side has no slot at all (preset without one): a slot is created.
- A header click or the `⋯` button after a tiny pointer wobble still clicks (threshold), and a drag that ends on the header it started from changes nothing.
- A modal or the leader opening mid-drag: the zones disappear and the drag cancels.

## File structure

- `gui/src/workspace/drop_zones.rs` (new): `ViewDrag`, `DropTarget`, `resolve_drop`, the zone layer element, `Workspace::drop_view`.
- `gui/src/workspace/tree_view.rs`: header is a drag source; slot and editor cells get the zone layer.
- `gui/src/workspace.rs`: rail cell is a drag source; module declaration.
- `gui/src/workspace/drop_tests.rs` (new): tests.

### Task 1: Drop resolution and `drop_view` (no UI)

**Files:** Create `gui/src/workspace/drop_zones.rs`, `gui/src/workspace/drop_tests.rs`; modify `gui/src/workspace.rs` (mod lines).

**Interfaces:**
- Produces: `pub(crate) struct ViewDrag(pub DrawerView)`; `pub(crate) enum DropTarget { Slot(SlotId, Zone), Window(Side) }`; `pub(crate) enum Zone { Centre, Edge(Dir) }`; `impl Workspace { pub(crate) fn drop_target_allowed(&self, view: DrawerView, target: DropTarget) -> bool; pub(crate) fn drop_view(&mut self, view: DrawerView, target: DropTarget, window: &mut Window, cx: &mut Context<Self>) -> bool }`.
- Consumes: `move_picked` / `spawn_beside` / `show_picked` / `close_if_vacated` (view_chooser.rs, workspace.rs).

- [ ] **Step 1: Failing tests** in `drop_tests.rs` (helpers as in `placement_tests.rs`): `centre_drop_shows_the_view_in_that_slot_and_closes_the_vacated_one`; `edge_drop_makes_a_slot_on_that_side`; `edge_drop_of_the_only_view_of_a_slot_does_nothing`; `centre_drop_on_own_slot_does_nothing`; `drop_while_zoomed_does_nothing`; `window_edge_fills_the_kept_slot_of_an_emptied_side`; `window_edge_creates_a_slot_when_the_side_has_none`; `drop_of_a_view_no_slot_holds_places_it` (the rail case); `drop_saves_the_layout` (reopen restores the placement).
- [ ] **Step 2: Run** `cargo test -p kimun-gui drop_tests` — expect compile failure (module missing).
- [ ] **Step 3: Implement** the types and `drop_view`: `Slot/Centre` → `show_picked`-style move (view already placed elsewhere or not); `Slot/Edge(dir)` → `spawn_beside` (extend it to accept a view with no slot: skip the "alone in slot" rule when `view_slot` is `None`); `Window(side)` → the side's first slot via `show_picked`, else `LayoutTree::place_beside` on the editor group's edge. `drop_target_allowed` encodes the "nothing happens" list and is what the UI asks for highlighting.
- [ ] **Step 4: Run** the new tests and the gui suite — expect pass.

### Task 2: Drag sources

**Files:** `gui/src/workspace/tree_view.rs` (`render_slot_header`), `gui/src/workspace.rs` (`render_rail_cell`), `gui/src/workspace/drop_zones.rs` (ghost).

**Interfaces:** Consumes `ViewDrag`. Produces `DragChip` (a small view ghost showing the view's title on the header background).

- [ ] **Step 1: Failing tests**: `dragging_a_header_starts_a_view_drag` and `dragging_a_rail_cell_starts_a_view_drag` (simulate mouse down, move past the threshold, assert `cx.has_active_drag()` with a `ViewDrag` of that view); `a_click_without_movement_still_activates_the_rail_cell`; `the_move_button_still_clicks`.
- [ ] **Step 2: Run** — expect fail.
- [ ] **Step 3: Implement** `.on_drag(ViewDrag(view), |drag, _, _, cx| cx.new(|_| DragChip::new(drag.0)))` on the header strip (not the `⋯` sibling) and the rail cell. GPUI starts a drag only after a small move, which is the threshold; confirm in `div.rs` and note the value in the doc comment.
- [ ] **Step 4: Run** tests — expect pass.

### Task 3: Zone layer, highlight, drop

**Files:** `gui/src/workspace/drop_zones.rs` (`zone_layer`), `tree_view.rs` (slot cell and editor cell wrap), `gui/src/theme.rs` (zone fill colour role if none fits; test it in `apply_to_kit`'s test).

**Interfaces:** Produces `fn zone_layer(&self, target_for: impl Fn(Zone) -> DropTarget, cx) -> impl IntoElement`: absolute `inset_0` layer, rendered only while `cx.has_active_drag()` holds a `ViewDrag`; five child divs with `.drag_over::<ViewDrag>` (highlight when `drop_target_allowed`), `.can_drop`, `.on_drop` calling `drop_view`. The editor cell adds `Window(Left)` and `Window(Right)` strips of fixed width.

- [ ] **Step 1: Failing tests**: `zones_show_only_while_dragging`; `dropping_on_a_slot_edge_places_the_view_there` (drag + drop through the zone elements); `a_disallowed_zone_does_not_highlight`; `escape_cancels_the_drag_and_changes_nothing`; `opening_the_palette_mid_drag_cancels` (per Review Focus).
- [ ] **Step 2: Run** — expect fail.
- [ ] **Step 3: Implement** the layer and wrap the cells. Mid-drag modal/leader: clear the drag via `cx.stop_active_drag(window)` if available in the pinned GPUI; grep it first, and if not, ignore the drop when a modal is open.
- [ ] **Step 4: Run** the gui suite three times (flakiness) and all 7 gates.

### Task 4: Docs

**Files:** `design/adr/0054-…md` (status of §8: accepted, note the threshold and anything the code settled), `docs/` unchanged (GUI-only; not listed there).

- [ ] **Step 1:** Remove "(Draft, not yet approved.)" from §8 and record what Task 3 settled.
- [ ] **Step 2:** Report to the user with gate output; no commit.

### Task 5 (added after manual use): a placement that makes a slot makes room for it

**Bug (user, manual):** Files left, Find dragged below it (ok), Ask dragged onto the right edge of Files: nothing visible, rail shows Ask shown, toggling does nothing. **Cause (reproduced):** `place_beside` creates the slot and shows Ask in it, then `fit` collapses it every frame: the left column's weight share (0.2) cannot hold Files (10 rem) + Ask (18 rem) side by side (ADR-0052 §6: what does not fit collapses, weights untouched). Reproduced even at a 1400 px window. The chooser's "new slot" rows and the rail Up/Down place share the path (`spawn_beside`, the window-edge-with-no-slot branch of `drop_view`).

**Decision (user: "Make room"):** a placement that creates a slot must leave it visible. After placing, on a clone of the layout: fit; while the new slot is collapsed, grow the weight of the cell that contains it (the child of the first overflowing split on its path, taking from its siblings, never shrinking the editor group below its minimum), refit. Accept only when the new slot is visible AND no leaf that was visible before is collapsed now. Otherwise change nothing and flash `No room for <VIEW NAME> here`. Atomic: the real layout is replaced only on success.

**Files:** `gui/src/workspace.rs` (`spawn_beside`, `finish_placement`), `gui/src/workspace/drop_zones.rs` (`drop_view` window-edge branch, `drop_target_allowed`: a drop that would not fit is not allowed, so its zone is not drawn — decide whether this is feasible in `drop_target_allowed` (needs a trial fit with the window) and otherwise flash on release), `gui/src/workspace/view_chooser.rs` (new-slot rows and `place_from_rail` go through the same helper), core `tui/src/logic/layout_tree/` for a weight-growing method if the existing API (`fit`, `resize_after_visible`, weights setters) cannot express it; new tests in `drop_tests.rs` / `placement_tests.rs`.

- [ ] **Step 1: Failing tests:** `ask_dropped_right_of_files_is_visible` (the user's exact scenario, layout `files | editor | ask,find,outline` at 1000 px and 1400 px: after Find below Files and Ask right of Files, both new slots are visible, `collapsed` empty, Outline and the editor still visible); `a_placement_that_cannot_fit_changes_nothing_and_says_so` (narrow window, e.g. 700 px: layout unchanged, flash `No room for ASK here`); `the_chooser_new_slot_rows_make_room_too`; `making_room_never_shrinks_the_editor_below_its_minimum`; a core test for the weight-growing method if one is added.
- [ ] **Step 2: Run** — expect fail (slot collapsed).
- [ ] **Step 3: Implement** one helper used by every slot-creating placement; keep drops that create no slot unchanged.
- [ ] **Step 4: Run** the gui suite three times and all 7 gates.
- [ ] **Step 5:** ADR-0054 §8: record the rule under "Built as" and in §2 for the chooser rows.
