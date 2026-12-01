# GUI Layout Tree Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the GUI's fixed rail/left-drawer/editor/right-drawer layout with a recursive layout tree of slots and editor groups, driven by hand-authored presets, with zoom and a single Ask view.

**Architecture:** A new toolkit-free module `tui/src/logic/layout_tree/` holds the tree model (on the existing `Node<L>`), its spec (serde) and validation; a view registry in `tui/src/logic/views.rs` replaces per-view `match` arms. The GUI (`gui/`) swaps `PanelLayout<DrawerView>` for `LayoutTree<DrawerView>` and renders the tree recursively. The TUI keeps `PanelLayout` untouched.

**Tech Stack:** Rust, GPUI via `gpui-kit`, `toml` + `serde`. Tests: `cargo test -p kimun-notes --lib <filter>` (logic), `cargo test -p kimun-gui <filter>` (GUI, `#[gpui_kit::test]`).

**Spec:** `design/adr/0052-the-gui-layout-is-a-recursive-tree-with-authored-presets.md`, `design/adr/0053-ask-is-one-view-and-zoom-replaces-taking-over-the-editor.md`; terms in `CONTEXT.md` (**Layout tree**, **Slot**, **Editor group**, **Zoom**, **Drawer** = TUI only). Reference: `design/handoff/Configurable UI Layout — Reference for Implementation.md`.

## Global Constraints

- The TUI is unaffected: do not edit `tui/src/logic/layout/mod.rs` behaviour, `app_screen/panel_set.rs`, or any TUI test. `cargo test -p kimun-notes --lib` stays green at every task.
- No new crate. Everything is a module of `kimun-notes` (`tui/src/logic/...`) or `kimun-gui`. The logic tree must name no `ratatui`, `crossterm`, `gpui` (CI greps `logic/`).
- No floating placement; overlays stay modal and single-slot.
- No external plugin views: the registry is a static table of built-in views.
- Presets file is read-only for the app (never written). Live layout is written to `config.toml` `[gui]` only; collapse and zoom are session-only and never persisted.
- At least one editor group always exists; the rail is outside the tree.
- No migration code: the GUI is unreleased. Delete the legacy `[gui.views]`, `drawer_<side>_*` keys and `restore_legacy`.
- Never hardcode `.md` or `/`. No `rename`/`copy`/`remove_*`/`create_dir*` in `tui/` (CI `check-host-fs.py`); the app does not write presets.
- Sizes: registry minimums are in **units** where 1 unit = 1 rem in the GUI.
- User commits himself: **no commit steps**; each task ends by reporting green. Verify after each task (targeted tests), full gate set only in the last task.
- GUI wording: "slot", "close slot", "split"; never "drawer" for GUI code or UI strings.

## Review Focus

1. A preset lists one view in two slots, or `shown` names a view not in `views`, or a weight is `0`, negative or NaN: clear error, default layout, no panic (Task 5, 11).
2. Closing a slot that holds the focused view or the zoomed leaf: focus and zoom move to the absorbing slot, nothing is lost (Task 3, 4, 12).
3. Window shrunk below editor minimum plus all slots: the editor and its subtree never collapse, and the saved `config.toml` bytes are identical after shrink and regrow (Task 10).
4. Preset file missing, empty or malformed TOML: default layout and one flash, not a crash (Task 11).
5. A TUI config save keeps `[gui.layout]` and unknown `[gui]` keys byte-for-byte (Task 6).

---

## File Structure

Create:
- `tui/src/logic/views.rs`: view registry (`ViewSpec`, lookups).
- `tui/src/logic/layout_tree/mod.rs`: `LayoutTree<V>`, `Leaf`, `SlotId`, `TreeError`, placement, focus, zoom.
- `tui/src/logic/layout_tree/spec.rs`: `NodeSpec`, `PresetFile`, `build`, `to_spec`, `SpecError`.
- `tui/src/logic/layout_tree/tests.rs`.
- `gui/src/shell_tree.rs`: restore/record between `LayoutTree` and `GuiSettings`; replaces `shell_layout.rs`'s layout half (keep its rail/size helpers in `shell_layout.rs`).
- `gui/src/workspace/tree_view.rs`: recursive tree rendering, dividers, collapse.
- `gui/src/workspace/presets.rs`: preset loading, apply/reload commands.
- `gui/src/workspace/slot_tests.rs`, `gui/src/workspace/zoom_tests.rs`, `gui/src/workspace/preset_tests.rs` (replace `drawer_tests.rs`).

Modify: `tui/src/logic/layout/node.rs` (+ `pub(crate) mod node`), `tui/src/logic/mod.rs`, `tui/src/settings/gui.rs`, `tui/src/keys/action_shortcuts.rs`, `gui/src/keymap.rs`, `gui/src/workspace.rs`, `gui/src/workspace/ask.rs`, `gui/src/workspace/ask_sources.rs`, `gui/src/shell_layout.rs`, `gui/src/theme.rs` (slot header background token).

---

### Task 1: Node weights, take-over target and constrained layout

**Files:**
- Modify: `tui/src/logic/layout/node.rs`, `tui/src/logic/layout/mod.rs` (make `node` `pub(crate) mod`)
- Test: `tui/src/logic/layout/node.rs` (existing `#[cfg(test)]` module)

**Interfaces:**
- Produces (all `pub(crate)` on `Node<L>`):
  - `Node::split(axis: Axis, children: Vec<(f64, Node<L>)>) -> Node<L>`: builds a split (weights normalized; fewer than two children collapses to the single child).
  - `fn resize_after(&mut self, leaf: &L, share: f64) -> bool`: in the innermost split with a following sibling after the branch holding `leaf`, give that branch `share` of (branch + next sibling), clamped to `MIN_RATIO`.
  - `fn absorber(&self, leaf: &L) -> Option<L>`: the leaf that takes over `leaf`'s area if it closes: the nearest leaf of the adjacent sibling subtree (previous sibling if last, else next), `None` for the root leaf.
  - `fn layout_fit(&self, area: UnitRect, min: &dyn Fn(&L) -> (f64, f64), keep: &dyn Fn(&L) -> bool) -> Fit<L>`.
  - `pub(crate) struct Fit<L> { pub rects: Vec<(L, UnitRect)>, pub collapsed: Vec<L> }`.

- [ ] **Step 1: Write failing tests** in `node.rs`: `split_builds_normalized_weights`; `resize_after_moves_nested_boundary` (three leaves `a | (b / c)`, `resize_after(&b, 0.7)` gives b 70% of the b/c column); `absorber_prefers_previous_sibling_for_last_child_else_next`; `absorber_of_root_leaf_is_none`; `fit_without_overflow_matches_layout`; `fit_collapses_trailing_children_of_first_overflowing_split` (area width 30, three horizontal leaves `a b c`, min width 12 each, `keep` true only for `a`: `collapsed == [c, b]`... assert exactly which: trailing-first until the rest fits: `collapsed == [c]` when a+b fit); `fit_never_collapses_kept_subtree` (a subtree containing a `keep` leaf is skipped even when overflowing).
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib logic::layout::node` and confirm the new tests fail to compile or fail.
- [ ] **Step 3: Implement** the signatures above. `layout_fit`: walk to the first split whose children's minimums along its axis exceed its area; collapse children last→first, skipping subtrees where any leaf satisfies `keep`, until the remaining minimums fit; then lay out the surviving tree (collapsed leaves get no rect and their weight is redistributed). Recurse for nested overflows.
- [ ] **Step 4: Run** the same command plus `cargo test -p kimun-notes --lib logic::layout` (existing TUI layout tests must still pass). Expected: all PASS.

### Task 2: View registry

**Files:**
- Create: `tui/src/logic/views.rs`; Modify: `tui/src/logic/mod.rs`
- Test: `tui/src/logic/views.rs` (`#[cfg(test)]`)

**Interfaces:**
- Consumes: `DrawerView` (`tui/src/logic/nav.rs`, with `from_id`, `ALL`), `rag_caps::Caps`.
- Produces:
  - `pub struct ViewSpec { pub id: &'static str, pub view: DrawerView, pub title: &'static str, pub name: &'static str, pub needs: Needs, pub min: (f64, f64), pub home_right: bool }` (`home_right` is true only for ASK: where an unplaced view first opens) and `pub enum Needs { Nothing, Server, Llm }`.
  - `pub fn all() -> &'static [ViewSpec]`; `pub fn by_id(id: &str) -> Option<&'static ViewSpec>`; `pub fn spec(view: DrawerView) -> &'static ViewSpec`; `pub fn available(spec: &ViewSpec, caps: Caps) -> bool`.

- [ ] **Step 1: Write failing tests**: `every_drawer_view_has_exactly_one_spec` (iterate `DrawerView::ALL`); `ids_are_unique_and_round_trip_through_from_id`; `ask_needs_llm_and_files_needs_nothing`; `minimums_are_positive`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib logic::views`; expect FAIL.
- [ ] **Step 3: Implement** the static table. Titles and names come from `gui/src/shell_layout.rs` `slot_title`/`view_name`; copy them verbatim. Minimums: `(10.0, 6.0)` default; ASK `(18.0, 12.0)`.
- [ ] **Step 4: Run** the filter, then `cargo test -p kimun-notes --lib`. Expect PASS.

### Task 3: LayoutTree structure, placement and close

**Files:**
- Create: `tui/src/logic/layout_tree/mod.rs`, `tests.rs`; Modify: `tui/src/logic/mod.rs`, `tui/src/logic/layout/mod.rs` (`GroupId::new(u32)` as `pub(crate)`)
- Test: `tui/src/logic/layout_tree/tests.rs`

**Interfaces:**
- Consumes: Task 1 `Node` API, `layout::{Axis, UnitRect, Dir, GroupId}`.
- Produces:
  - `pub struct SlotId(u32)`; `pub enum Leaf { Slot(SlotId), Group(GroupId) }` (`Copy, Eq, Hash`).
  - `pub enum TreeError { LastGroup, NoSuchSlot, NoSuchView, LastSlot }`.
  - `pub struct LayoutTree<V>` with: `default_layout(files: V) -> Self` (left slot with `files` shown | editor group | empty right slot, weights 0.2/0.6/0.2); `slots() -> Vec<SlotId>` (reading order); `slot_views(SlotId) -> Vec<V>`; `shown(SlotId) -> Option<V>`; `view_slot(&V) -> Option<SlotId>`; `place(V, SlotId, shown: bool) -> bool`; `show_view(&V, home_right: bool) -> Option<SlotId>` (hides the slot's other shown view; an unplaced view goes to the last slot in reading order when `home_right`, else the first, and an empty tree-wide choice falls back to the focused slot); `hide_view(&V) -> Option<SlotId>`; `move_view(V, SlotId) -> bool` (arrives shown, replaces the target's shown view, which stays hidden there); `split_slot(SlotId, Axis) -> SlotId` (new empty slot after it); `close_slot(SlotId) -> Result<SlotId, TreeError>` (returns the absorbing slot; views join it hidden; `LastSlot` is not an error when groups remain, but a tree with no slot and one group is valid, so closing the last slot succeeds only if its views can go nowhere: return `Err(LastSlot)` for the final slot); `split_group(GroupId, Axis) -> GroupId`; `close_group(GroupId) -> Result<(), TreeError>` (`LastGroup` when it is the only one); `resize_after(Leaf, f64) -> bool`; `node(&self) -> &Node<Leaf>` (crate-visible, for fit and spec).

- [ ] **Step 1: Write failing tests**: `default_layout_is_left_files_editor_empty_right`; `show_view_hides_the_view_sharing_its_slot_but_keeps_its_placement`; `hidden_view_returns_to_its_slot_when_shown`; `unplaced_view_opens_in_first_slot_or_last_slot_when_home_right`; `move_view_replaces_shown_and_keeps_old_hidden_there`; `split_slot_adds_an_empty_slot_after`; `close_slot_merges_views_hidden_into_absorber`; `close_slot_reports_absorber_for_focus`; `close_last_group_is_refused`; `a_view_is_in_at_most_one_slot`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib layout_tree`; expect FAIL.
- [ ] **Step 3: Implement.** Store slots in `BTreeMap<SlotId, SlotState<V>>` where `SlotState { views: Vec<V>, shown: Option<usize> }`, groups as a `Vec<GroupId>` with `active_group`. Keep ids stable across splits and closes (monotonic counters).
- [ ] **Step 4: Run** the filter; expect PASS. Also `cargo test -p kimun-notes --lib logic::layout` unchanged.

### Task 4: Regions, geometric focus and zoom

**Files:**
- Modify: `tui/src/logic/layout_tree/mod.rs`, `tests.rs`

**Interfaces:**
- Consumes: Task 3 types; `layout::{FocusMove, Dir}`.
- Produces: `pub enum Focus { Rail, Leaf(Leaf) }`; `LayoutTree::{focused() -> Focus, focus(Focus), regions() -> Vec<(Leaf, UnitRect)>` (unit square, rail excluded), `focus_dir(Dir) -> FocusMove`-equivalent returning `TreeFocusMove { Moved(Focus), AtEdge, NotHandled }`, `active_group() -> GroupId`, `zoom(Option<Leaf>)`, `zoomed() -> Option<Leaf>`, `move_view_dir(&V, Dir) -> bool` (moves the view to the nearest slot in that direction, same geometry rule as focus)`}`.
- Zoom clears when the zoomed leaf closes; closing a slot moves focus to the absorber; focus from the leftmost leaf with `Dir::Left` goes to `Focus::Rail`, and `Dir::Right` from the rail to the first leaf.

- [ ] **Step 1: Write failing tests**: `focus_dir_follows_geometry_between_nested_leaves`; `focus_dir_does_not_wrap_at_edges`; `up_down_with_nothing_stacked_is_not_handled`; `left_from_leftmost_leaf_reaches_the_rail`; `zoom_keeps_every_placement`; `zoom_clears_when_zoomed_slot_closes`; `closing_focused_slot_moves_focus_to_absorber`; `move_view_dir_targets_the_neighbour_slot`.
- [ ] **Step 2: Run** the filter; expect FAIL.
- [ ] **Step 3: Implement** by porting the candidate rule from `PanelLayout::focus_dir` (`tui/src/logic/layout/mod.rs:650`): candidates wholly on that side and overlapping across the axis, nearest wins, ties to larger overlap then the remembered leaf.
- [ ] **Step 4: Run** the filter; expect PASS.

### Task 5: Layout spec: serde, build, validate

**Files:**
- Create: `tui/src/logic/layout_tree/spec.rs`; Modify: `layout_tree/mod.rs` (`pub mod spec`), `tests.rs`

**Interfaces:**
- Consumes: Task 2 registry, Task 3 `LayoutTree`.
- Produces:
  - `pub enum NodeSpec` (`#[serde(untagged)]`): `Split { split: AxisName, children: Vec<ChildSpec> }`, `Editor { editor: bool }`, `Slot { views: Vec<String>, shown: Option<String> }`; `pub struct ChildSpec { pub weight: Option<f64>, #[serde(flatten)] pub node: NodeSpec }`; `pub struct PresetFile { pub preset: BTreeMap<String, ChildSpec> }`.
  - `pub enum SpecError { UnknownView(String), DuplicateView(String), ShownNotInViews { shown: String }, NoEditorGroup, BadWeight(f64), EmptySplit, UnknownAxis(String) }` (`Display` gives one clear sentence each; a `path` field names the node).
  - `pub fn build(spec: &ChildSpec, caps: Caps) -> Result<(LayoutTree<DrawerView>, Vec<String>), Vec<SpecError>>` (the `Vec<String>` are warnings for views skipped because the registry says they are unavailable with `caps`).
  - `pub fn to_spec(tree: &LayoutTree<DrawerView>) -> ChildSpec`; `pub fn parse_presets(toml: &str) -> Result<PresetFile, String>`.

- [ ] **Step 1: Write failing tests**: `round_trips_the_default_layout_through_toml`; `unknown_view_id_is_reported_with_its_path`; `view_in_two_slots_is_duplicate`; `shown_not_in_views_is_rejected`; `tree_without_editor_is_rejected`; `weight_zero_negative_or_nan_is_rejected`; `unavailable_view_is_skipped_with_a_warning_not_an_error`; `parse_presets_reads_nested_children`; `missing_weight_defaults_to_one`.
- [ ] **Step 2: Run** the filter; expect FAIL.
- [ ] **Step 3: Implement** with `serde` + `toml`; collect all errors, do not stop at the first. Nested example for the doc comment: the "research" preset from ADR-0052 §5.
- [ ] **Step 4: Run** the filter; expect PASS.

### Task 6: `[gui]` live layout and active preset; delete legacy keys

**Files:**
- Modify: `tui/src/settings/gui.rs` (+ its tests)
- Test: `tui/src/settings/gui.rs`; one TUI round trip in `tui/src/settings/` tests

**Interfaces:**
- Produces on `GuiSettings`: `layout(&self) -> Option<toml::Value>`, `set_layout(&mut self, Value)`, `layout_preset(&self) -> Option<String>`, `set_layout_preset(&mut self, Option<&str>)`. Removed: `view_entries`, `set_view_entries`, `ViewEntry`, `drawer_*`, `split_ratio`, `legacy_*`, `remove_legacy_keys`, `LegacyHiddenSlot`, `DEFAULT_*` constants for drawers (keep `reduce_motion`, window decorations, key overrides).

- [ ] **Step 1: Write failing tests**: `layout_round_trips_as_a_nested_table`; `layout_preset_reads_and_clears`; `tui_save_keeps_gui_layout_and_unknown_keys_byte_for_byte` (read config with `[gui.layout]` and `[gui.future]`, save through `AppSettings`, assert both unchanged); `malformed_layout_reads_as_none_not_error`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib settings::gui`; expect FAIL.
- [ ] **Step 3: Implement** as raw `Value` access so the table stays untouched. Delete the legacy readers and their tests, then fix compile errors in `gui/` by leaving `gui/src/shell_layout.rs` call sites for Task 7 (the GUI crate may not build between Task 6 and 7; run only `-p kimun-notes` until Task 7).
- [ ] **Step 4: Run** `cargo test -p kimun-notes --lib`; expect PASS.

### Task 7: GUI renders the tree (default layout identical)

**Files:**
- Create: `gui/src/shell_tree.rs`, `gui/src/workspace/tree_view.rs`
- Modify: `gui/src/workspace.rs` (`layout: LayoutTree<DrawerView>`, `render_body`, `render_drawer`/`render_slot`/`render_empty_slot` into the tree walk, focus handles per `SlotId`), `gui/src/shell_layout.rs` (drop the layout half), `gui/src/main.rs` if needed
- Test: update `gui/src/workspace/tests.rs`, `views_tests.rs`, `files_tests.rs` to the new API; add `gui/src/workspace/slot_tests.rs`

**Interfaces:**
- Consumes: Tasks 1-6.
- Produces: `shell_tree::restore(gui: &GuiSettings, caps: Caps) -> LayoutTree<DrawerView>` (live `[gui.layout]` through `spec::build`, any error or absence gives the default); `shell_tree::record(&LayoutTree<DrawerView>, &mut GuiSettings)`; `Workspace::render_tree(&self, window, cx) -> AnyElement` (recursive: split = flex row/col with child weights; slot = existing slot rendering; group = existing `render_editor`).

- Also produces: `Workspace::render_slot_header(&self, slot: SlotId, view: Option<DrawerView>, focused: bool, cx) -> impl IntoElement`: a full-width strip at the top of every slot (and of an empty slot, which shows `Empty` there) carrying the view's `views::spec(view).title`, drawn on a distinct header background token (`theme::slot_header_background`, added to `gui/src/theme.rs`, slightly offset from `panel_background` in light and dark) with a hairline under it. The focused slot's header uses the accent colour for its title. Adjacent slots also get a 1px gap showing the window background, so two touching slots never merge. Editor groups get no header (they keep `focus_bar`). The header is the hook point for the later slot menu and drag source; it carries no actions yet.

- [ ] **Step 1: Write failing GUI tests** in `slot_tests.rs`: `default_window_has_left_files_slot_editor_and_empty_right_slot` (same visible structure as today); `showing_find_replaces_files_in_a_shared_slot`; `rail_click_shows_view_in_its_slot`; `toggle_right_slot_with_no_view_shows_hint`; `every_slot_has_a_header_with_its_view_title` (stacked FILES over FIND shows two headers, `FILES` and `FIND`); `empty_slot_header_says_empty`; `focused_slot_header_is_marked_focused` (assert via the element's accessible label or test-support id `slot-header-focused`); `editor_group_has_no_slot_header`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui slot_tests`; expect FAIL (compile).
- [ ] **Step 3: Implement** the swap. Rail behavior is unchanged (`render_rail` stays; a click calls `show_view`). Replace the drawer-focus handles `drawer_focus[side]` with one `FocusHandle` per `SlotId` (map kept in `Workspace`). Keep `view_content` for now (Ask is Task 13).
- [ ] **Step 4: Run** `cargo test -p kimun-gui`; every existing GUI test that exercised drawer behavior is either ported or deleted with a one-line reason in the test file's history (the old `drawer_tests.rs` is replaced by `slot_tests.rs`). Expect PASS.

### Task 8: Dividers, resize and persistence

**Files:**
- Modify: `gui/src/workspace/tree_view.rs`, `gui/src/workspace.rs` (`save`, drag handlers), `gui/src/shell_tree.rs`
- Test: `gui/src/workspace/slot_tests.rs`, `gui/src/shell_tree.rs` unit tests

**Interfaces:**
- Produces: `Workspace::on_divider_drag(&mut self, leaf: Leaf, pixel: f64, window, cx)` calling `LayoutTree::resize_after`; save on drag end and on every placement change through `shell_tree::record`.

- [ ] **Step 1: Write failing tests**: `dragging_a_divider_changes_the_two_neighbours_only`; `restart_restores_dragged_weights_and_placements` (record then restore); `invalid_saved_layout_falls_back_to_default`; `record_does_not_write_zoom_or_collapse_state`.
- [ ] **Step 2: Run** the filters; expect FAIL.
- [ ] **Step 3: Implement** `resize_handle` dividers between siblings reusing the existing `resize_handle`/`DragGhost` pattern in `render_drawer`.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`; expect PASS.

### Task 9: Commands and keymap: split, close, move, directional focus

**Files:**
- Modify: `tui/src/keys/action_shortcuts.rs` (new variants), `gui/src/keymap.rs` (defaults), `gui/src/workspace.rs` (handlers), `gui/src/workspace/palette.rs` (entries)
- Test: `gui/src/keymap.rs` (the "every shared action has a GUI binding or is marked unbound" test), `gui/src/workspace/slot_tests.rs`

**Interfaces:**
- Produces: `ActionShortcuts::{SplitSlotRight, SplitSlotDown, CloseSlot, MoveViewToNeighbour(Dir)}`. Retire `MoveViewToLeftDrawer`, `MoveViewToRightDrawer`, `SplitDrawerSlot`, `UnsplitDrawerSlot` from the GUI defaults; delete the variants if the TUI does not bind them (compile decides), otherwise leave them and mark GUI-unbound. `FocusRegion(Dir)` stays and now uses `LayoutTree::focus_dir`.

- [ ] **Step 1: Write failing tests**: `split_slot_right_adds_an_empty_slot_beside_the_focused_one`; `close_slot_merges_views_and_focuses_the_absorber`; `move_view_to_neighbour_uses_geometry`; `focus_region_walks_nested_slots_and_reaches_the_rail`; `every_shared_action_has_a_gui_binding_or_is_marked_unbound`.
- [ ] **Step 2: Run** the filters; expect FAIL.
- [ ] **Step 3: Implement.** Default chords: pick unused `alt+shift+…` combos and assert uniqueness via the keymap's existing duplicate check. Palette entries: "Split slot right", "Split slot down", "Close slot".
- [ ] **Step 4: Run** `cargo test -p kimun-gui` and `cargo test -p kimun-notes --lib keys`; expect PASS.

### Task 10: Minimum sizes and auto-collapse

**Files:**
- Modify: `gui/src/workspace/tree_view.rs`, `gui/src/shell_layout.rs` (`limits` → rem mapping)
- Test: `gui/src/workspace/slot_tests.rs`

**Interfaces:**
- Consumes: `Node::layout_fit`, `views::spec(view).min`.
- Produces: `Workspace::fit(&self, window) -> Fit<Leaf>`; collapsed leaves render nothing and are not focusable; a slot below its view's minimum inside a visible slot shows the placeholder text `Too small`.

- [ ] **Step 1: Write failing tests**: `narrow_window_collapses_trailing_slots_not_the_editor`; `editor_group_subtree_never_collapses`; `collapse_is_session_only_saved_layout_unchanged_after_shrink_and_regrow` (compare `config.toml` bytes); `collapsed_slots_return_when_the_window_grows`; `slot_minimum_is_the_largest_shown_view_minimum`.
- [ ] **Step 2: Run** the filters; expect FAIL.
- [ ] **Step 3: Implement** with `keep = |leaf| leaf is a Group`; minimum per slot from its shown view; editor group min = existing `EDITOR_MIN_REMS`.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`; expect PASS.

### Task 11: Presets: load, apply, reload

**Files:**
- Create: `gui/src/workspace/presets.rs`
- Modify: `gui/src/workspace.rs`, `gui/src/workspace/palette.rs`
- Test: `gui/src/workspace/preset_tests.rs`

**Interfaces:**
- Consumes: `spec::{parse_presets, build}`, `settings::config_dir()`.
- Produces: `presets::load(dir: &Path) -> PresetLoad { presets: BTreeMap<String, ChildSpec>, error: Option<String> }` (file `layouts.toml` beside `config.toml`; missing file is no error); commands "Apply layout preset: <name>" (copies into live state, sets `layout_preset`), "Reload layout presets", "Reset to preset".

- [ ] **Step 1: Write failing tests**: `missing_presets_file_is_no_error`; `malformed_toml_flashes_once_and_keeps_current_layout`; `apply_preset_copies_into_live_state_and_saves`; `editing_the_file_changes_nothing_until_applied`; `invalid_preset_reports_each_error_and_keeps_current_layout`; `reset_to_preset_discards_dragged_weights`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui preset_tests`; expect FAIL.
- [ ] **Step 3: Implement** reading with `std::fs::read_to_string` (reads are allowed in the TUI crate; the GUI crate must not write presets). Flash errors via the existing `Workspace::flash`.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`; expect PASS.

### Task 12: Zoom

**Files:**
- Create: `gui/src/workspace/zoom_tests.rs`
- Modify: `tui/src/keys/action_shortcuts.rs` (`ToggleZoom`), `gui/src/keymap.rs`, `gui/src/workspace.rs`, `gui/src/workspace/tree_view.rs`, `gui/src/status_row.rs` (footer hint/button), palette

**Interfaces:**
- Produces: `ActionShortcuts::ToggleZoom`; `Workspace::toggle_zoom(window, cx)` zooms the focused leaf (`LayoutTree::zoom`); `render_tree` draws only the zoomed leaf when set; the footer shows `Zoomed · {chord} to restore` and a restore button.

- [ ] **Step 1: Write failing tests**: `toggle_zoom_covers_everything_right_of_the_rail_and_keeps_footer`; `zoom_restores_every_placement_exactly`; `escape_does_not_exit_zoom`; `zoom_works_on_an_editor_group_and_on_a_slot`; `closing_zoomed_slot_clears_zoom`; `zoom_hint_names_the_bound_chord`.
- [ ] **Step 2: Run** the filters; expect FAIL.
- [ ] **Step 3: Implement.** Choose the default chord now: pick a free `primary+…` or `alt+…` chord, verified free by the keymap duplicate test; document it in the keymap table.
- [ ] **Step 4: Run** `cargo test -p kimun-gui`; expect PASS.

### Task 13: Ask as one view in a slot

**Files:**
- Modify: `gui/src/workspace/ask.rs`, `gui/src/workspace/ask_sources.rs`, `gui/src/workspace/route.rs`, `gui/src/workspace.rs` (remove `self.ask`/`ask_shown`/`leave_note` coupling and the editor-area Ask arm in `render_editor`; `view_content` serves one `Ask` view), `gui/src/shell_layout.rs` (rail entry stays capability-gated)
- Test: `ask_tests.rs`, `ask_sources_tests.rs` (ported)

**Interfaces:**
- Consumes: `logic::ask_flow::AskFlow` (the one record), `kimun_notes::ask::Thread`.
- Produces: the ASK slot view renders the Thread (turns, composer) with the selected turn's sources as an in-place expanding list and the Source reader; ASK defaults to the right slot; the rail ASK click toggles it like any view; the open note is untouched while Ask shows.

- [ ] **Step 1: Read** `ask.rs` and `ask_sources.rs` end to end (the doc comments name the rules to keep: composer keys, selection, citations, Regenerate, Save as note).
- [ ] **Step 2: Write failing tests**: `ask_toggles_like_any_view_and_never_replaces_the_editor`; `open_note_survives_entering_ask`; `sources_list_expands_in_place_under_the_selected_turn`; `source_reader_opens_from_a_source_and_from_a_citation`; `ask_loses_capability_keeps_thread_readable_with_asking_disabled`; `ask_defaults_to_the_right_slot`.
- [ ] **Step 3: Run** `cargo test -p kimun-gui ask`; expect FAIL.
- [ ] **Step 4: Implement** merging the two views into one entity; delete the drawer/editor-area swap code. Escape in the turn list no longer "leaves the Thread for the drawer"; it returns the keyboard to the composer or the focused neighbour per directional focus.
- [ ] **Step 5: Run** `cargo test -p kimun-gui`; expect PASS.

### Task 14: Docs, ADR bookkeeping and full gates

**Files:**
- Modify: `CONTEXT.md` (anything the implementation corrected), `design/adr/0052-*.md`/`design/adr/0053-*.md` (note deviations if any), delete `gui/src/shell_layout.rs` leftovers

- [ ] **Step 1: Grep** `gui/` and `tui/src/settings/gui.rs` for `drawer`, `Unsplit`, `PanelLayout`, `ViewEntry`: only TUI code and CONTEXT's TUI-only **Drawer** may remain.
- [ ] **Step 2: Run the full gate set** (touch sources first so clippy and docs run cold):
  `cargo fmt --all -- --check`; the `crate::` boundary grep over `tui/src/ropetext tui/src/server_client`; `python3 .github/scripts/check-host-fs.py`; `find core server tui gui -name '*.rs' -exec touch {} +` then `cargo clippy --workspace --all-targets -- -D warnings`; `cargo check --profile bench --workspace --all-targets`; `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`; `cargo test --workspace`. Re-run `cargo fmt --all -- --check` last. Expected: all pass.
- [ ] **Step 3: Report** per-task verification results to the user; do not commit.
