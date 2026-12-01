# GUI Editor Tabs and Splits Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The GUI editor region holds several tabs, each a workspace of side-by-side editor groups, restored per workspace after a restart.

**Architecture:** A toolkit-free `EditorRegion` model (tabs, each with its own tree of `GroupId`s) sits beside `LayoutTree`, which keeps one editor leaf. `Workspace` holds one `GroupState` (editor, note host, attachment) per group instead of one editor. A `SessionFile` beside `HistoryFile` stores the arrangement.

**Tech Stack:** Rust, GPUI (gpui-kit), the shared logic crate under `tui/src/logic`, `kimun_core` for vault paths.

**Spec:** `design/adr/0058-a-tab-is-a-workspace-of-editor-groups.md`; terms in `CONTEXT.md` (**Tab**, **Editor region**, **Editor group**, **Active group**, **Session file**, **Layout tree**). Related: `design/adr/0052`, `design/adr/0053`, `design/adr/0054`.

## Global Constraints

- Core owns every vault filesystem operation and path manipulation. Nothing in this plan adds one to a frontend. The `SessionFile` stores `VaultPath` values and never builds or edits them. `.github/scripts/check-host-fs.py` must stay green.
- Never hardcode `.md` or `/`. Use existing `VaultPath` functions.
- `SessionFile` and `HistoryFile` share one directory (the **App directory**). Writes are atomic. Reads never fail.
- A note is open in at most one editor group across the window.
- The GUI has no users: rebinding chords is allowed. The TUI keeps its behavior and its tests.
- Chords (exact): Alt+Arrow focus, Alt+Shift+R / D split the focused leaf right / down, Alt+Shift+W closes it, Ctrl+Tab / Ctrl+Shift+Tab next / previous tab, Ctrl+T new tab, Ctrl+W close tab, Alt+E focus editor, Alt+F focus sidebar, Alt+L toggle left side, Alt+R toggle right side. `primary` is Ctrl, Cmd on macOS where the keymap already maps it.
- Every milestone ends green on the full CI gate set (see memory `ci-gates-before-push`) and with no visible change unless the milestone says so.

## Review Focus

- Closing a tab (or the last group of a tab) while a group's note has unsaved text: the text is written first, never dropped.
- A restore where every stored note is missing: one empty group, no error toast loop.
- A rename, move or delete of a note open in a tab that is not shown: its group follows or empties, and the tab label updates.
- A narrow window with a tab of three groups: groups never collapse, so the region keeps its minimum and the slots give way first.
- The vim backend reads Ctrl+W as its own window prefix: Ctrl+W close tab must not fire while the editor is in vim normal mode with a pending prefix. Pin the behavior in a test.

---

## Milestone 1: Per-group state (no visible change)

### Task 1: Two note sessions coexist (spike)

**Files:**
- Test: `tui/src/logic/session/tests.rs`

**Interfaces:**
- Consumes: `NoteSession` (`tui/src/logic/session/mod.rs:449`).
- Produces: confidence that one `NoteSession` per group is allowed.

- [ ] **Step 1:** Write `two_sessions_over_one_vault_save_independently`: open two `NoteSession`s on one vault, open note A in the first and note B in the second, edit both, flush both, assert both files hold their text.
- [ ] **Step 2:** Run `cargo test -p kimun-notes --lib two_sessions_over_one_vault`. If it fails, stop and report: the plan's per-group `NoteHost` rests on this.
- [ ] **Step 3:** Commit.

### Task 2: `GroupState` holds what `Workspace` holds once today

**Files:**
- Create: `gui/src/workspace/group.rs`
- Modify: `gui/src/workspace.rs` (fields `editor`, `notes`, `attachment`, `_attachment_events`, `attachment_loading`, `attachment_flushing`, `attachment_wanted`), `gui/src/workspace/note.rs` (`NoteHost`), and every caller (about 70 uses of `notes`, 50 of `editor` across 20 files).
- Test: `gui/src/workspace/tests.rs`

**Interfaces:**
- Produces: `pub(crate) struct GroupState { pub(crate) editor: Entity<EditorView>, pub(crate) notes: Option<NoteHost>, attachment: ... }`; `Workspace.groups: HashMap<GroupId, GroupState>`; `Workspace::active_state(&self) -> &GroupState`, `active_state_mut(&mut self) -> &mut GroupState`, `state(&self, GroupId) -> Option<&GroupState>`.
- Consumes: `LayoutTree::active_group() -> GroupId`.

- [ ] **Step 1:** Write `workspace_starts_with_one_group_state_for_the_active_group` (assert `groups.len() == 1` and the key equals `layout.active_group()`).
- [ ] **Step 2:** Run it, expect a compile failure (`groups` not defined).
- [ ] **Step 3:** Move the fields into `GroupState`. Replace each `self.editor` with `self.active_state().editor` and each `self.notes` with `self.active_state_mut().notes`. Do this one file at a time, running `cargo test -p kimun-gui` after each, so a failure points at one file.
- [ ] **Step 4:** Run the full GUI suite: all existing tests pass unchanged.
- [ ] **Step 5:** Commit: `refactor: per-group state in the workspace`.

### Task 3: Events and background jobs carry a `GroupId`

**Files:**
- Modify: `gui/src/workspace/note.rs`, `note_flush.rs`, `attachment.rs`, `file_ops.rs`, `reopen.rs`

**Interfaces:**
- Produces: `switch(&mut self, group: GroupId, cx)`, `apply_flush(group, ...)`, `open_note_in(&mut self, group: GroupId, path: VaultPath, cx)`. `open_note(path, cx)` stays and calls `open_note_in(active_group, ...)`.

- [ ] **Step 1:** Write `a_flush_result_applies_to_the_group_that_started_it`: start a switch on group G, make another group active, deliver the flush, assert G's session changed and the other did not.
- [ ] **Step 2:** Run it, expect failure.
- [ ] **Step 3:** Thread `GroupId` through the switch, flush and attachment tasks so a result finds its own group, not the active one.
- [ ] **Step 4:** Run the GUI suite, all green. Commit.

---

## Milestone 2: The `EditorRegion` model

### Task 4: Tabs and groups, toolkit-free

**Files:**
- Create: `tui/src/logic/editor_region/mod.rs`, `tui/src/logic/editor_region/tests.rs`
- Modify: `tui/src/logic/mod.rs`

**Interfaces:**
- Consumes: `layout::node::{Node, Axis, UnitRect}` and `GroupId` from `tui/src/logic/layout`. `Node` already has `split_leaf`, `remove_leaf` and `leaves`.
- Produces:
  - `pub struct TabId(u32)` (`Copy, Eq, Hash`).
  - `pub enum CloseOutcome { Group, Tab(TabId), Emptied }` — `Emptied` means the last group of the last tab stayed, now to be shown empty.
  - `pub struct EditorRegion` with: `new() -> Self` (one tab, one group), `tabs(&self) -> Vec<TabId>`, `shown(&self) -> TabId`, `show(&mut self, TabId) -> bool`, `next_tab(&mut self)`, `prev_tab(&mut self)` (both wrap), `new_tab(&mut self) -> (TabId, GroupId)` (shown, one group), `close_tab(&mut self, TabId) -> Option<Vec<GroupId>>` (the groups it held; `None` for the last tab), `move_tab(&mut self, TabId, usize)`, `groups(&self, TabId) -> Vec<GroupId>`, `all_groups(&self) -> Vec<GroupId>`, `active_group(&self) -> GroupId`, `set_active_group(&mut self, GroupId) -> bool` (also shows its tab), `group_tab(&self, GroupId) -> Option<TabId>`, `split_group(&mut self, GroupId, Axis) -> Option<GroupId>`, `close_group(&mut self, GroupId) -> Option<CloseOutcome>`, `regions(&self) -> Vec<(GroupId, UnitRect)>` (shown tab, unit square), `resize_after(&mut self, GroupId, f64) -> bool`, `move_group_to_tab(&mut self, GroupId, TabId) -> bool` (new split on the right of the target tab's active group).

- [ ] **Step 1:** Write the tests in `tests.rs` (names): `new_region_has_one_tab_with_one_group`, `new_tab_is_shown_and_holds_one_group`, `close_last_tab_is_refused`, `close_tab_returns_its_groups`, `closing_the_shown_tab_shows_its_neighbor`, `next_and_prev_tab_wrap`, `split_group_adds_a_group_after_it_in_the_same_tab`, `split_group_keeps_the_active_group`, `close_last_group_of_a_tab_closes_the_tab`, `close_last_group_of_last_tab_reports_emptied_and_keeps_the_group`, `set_active_group_shows_its_tab`, `group_ids_are_never_reused_across_tabs`, `regions_cover_the_unit_square_for_the_shown_tab`, `move_group_to_tab_adds_a_split_right_of_the_target_active_group`, `move_group_that_is_alone_closes_its_old_tab`.
- [ ] **Step 2:** Run `cargo test -p kimun-notes --lib editor_region`, expect compile failure.
- [ ] **Step 3:** Implement the model. Each `Tab` owns `Node<GroupId>`, its active group and shares one monotonic group counter in the region. `GroupId::new` is `pub(crate)` already.
- [ ] **Step 4:** Run the tests, expect PASS. Commit.

---

## Milestone 3: One editor leaf in the outer tree

### Task 5: `Leaf::Editor` replaces `Leaf::Group`

**Files:**
- Modify: `tui/src/logic/layout_tree/mod.rs`, `tui/src/logic/layout_tree/spec.rs`, `tui/src/logic/layout_tree/tests.rs`, `gui/src/shell_tree.rs`, `gui/src/workspace.rs`, `gui/src/workspace/tree_view.rs`, `gui/src/workspace/placement.rs`, `gui/src/workspace/drop_zones.rs`, and the tests that name `Leaf::Group` (`slot_tests.rs`, `rail_tests.rs`, `drop_tests.rs`, `preset_tests.rs`, `zoom_tests.rs`, `files_tests.rs`).

**Interfaces:**
- Produces: `Leaf::Editor` (replaces `Leaf::Group(GroupId)`); `LayoutTree::region(&self) -> &EditorRegion`, `region_mut(&mut self) -> &mut EditorRegion`; `LayoutTree::active_group()` stays as a delegate to the region; `LayoutTree::edge_group` and `split_group`/`close_group` move out to the region. `SpecError::MultipleEditorGroups` is renamed `SpecError::MultipleEditorRegions { path }`; `NoEditorGroup` is renamed `NoEditorRegion`.
- Consumes: `EditorRegion` (Task 4).

- [ ] **Step 1:** Update the tests first: `spec_rejects_a_second_editor_leaf`, `default_layout_has_one_editor_leaf_and_one_group`, `regions_split_the_editor_leaf_into_the_shown_tabs_group_rects`, `focus_dir_moves_between_groups_of_the_shown_tab_before_leaving_the_region`, `focus_dir_leaves_the_region_at_its_edge_into_the_neighbor_slot`, `edge_group_of_a_side_is_the_region_not_a_group`, `applying_a_preset_leaves_tabs_and_open_notes_untouched`.
- [ ] **Step 2:** Run `cargo test -p kimun-notes --lib layout_tree`, expect failures.
- [ ] **Step 3:** Replace the leaf. In `regions()`, the editor leaf's rect is subdivided by the region's `regions()`. In `focus_dir`, ask the region first and fall back to the outer geometry.
- [ ] **Step 4:** Fix the GUI callers: `Leaf::Group(_)` becomes `Leaf::Editor`, and a `GroupId` comes from the region. A drop on the outer edge of the region still creates a slot beside it (`placement.rs`).
- [ ] **Step 5:** Run the TUI and GUI suites, green and no visible change. The `[gui.layout]` TOML is unchanged (`editor = true`). Commit.

---

## Milestone 4: Tabs

### Task 6: Open rules and the one-copy invariant

**Files:**
- Modify: `gui/src/workspace/note.rs`, `route.rs`, `follow.rs`
- Test: `gui/src/workspace/tabs_tests.rs` (new)

**Interfaces:**
- Produces: `Workspace::locate_note(&self, &VaultPath) -> Option<GroupId>` (uses `VaultPath::is_like`); `open_note_in_new_tab(&mut self, path, cx)`; `open_note_in_split(&mut self, path, axis: Axis, cx)`. `open_note` keeps replacing the active group's note, unless `locate_note` finds the note, in which case it shows that group's tab and focuses the group.

- [ ] **Step 1:** Write tests: `plain_open_replaces_the_active_groups_note`, `opening_an_open_note_shows_its_tab_and_focuses_its_group`, `open_in_new_tab_creates_a_tab_with_that_note`, `open_in_new_tab_of_an_already_open_note_focuses_it`, `open_in_split_adds_a_group_beside_the_active_one`, `a_note_is_open_in_at_most_one_group` (property over a sequence of opens).
- [ ] **Step 2:** Run, expect failures.
- [ ] **Step 3:** Implement the three opens over `open_note_in(group, ...)` (Task 3).
- [ ] **Step 4:** Run, expect PASS. Commit.

### Task 6b: Every group shares the window's note lifecycle

Added after the Task 6 review. It runs before Task 7, so no UI exposes a second group while these paths still act on the active group only. It also absorbs the content of Task 8 (renames, moves and deletes), which is why Task 8 below is marked done here.

**Files:**
- Modify: `gui/src/workspace/note.rs`, `note_flush.rs`, `file_ops.rs`, `reopen.rs`, `attachment.rs`, `gui/src/workspace.rs`
- Test: `gui/src/workspace/tabs_tests.rs`

**Interfaces:**
- Consumes: `Workspace.groups`, `locate_note`, `EditorRegion::all_groups()`.
- Produces: helpers that iterate every group (`Workspace::group_ids(&self) -> Vec<GroupId>`); `Workspace::note_moved(&mut self, from: &VaultPath, to: &VaultPath)` and `Workspace::note_deleted(&mut self, &VaultPath)` that update every group.

- [ ] **Step 1:** Write failing tests: `autosave_tick_saves_every_dirty_group`, `autosave_completed_clears_the_dirty_state_of_the_group_that_saved`, `close_flushes_every_group_before_the_window_closes`, `leave_vault_and_set_channel_reach_every_group`, `file_op_ended_resumes_a_parked_open_in_every_group` (a parked `wanted` in a non-active group must not hold its note forever), `rename_updates_a_group_in_a_hidden_tab`, `move_of_a_folder_updates_every_group_below_it`, `delete_empties_the_group_in_place_and_keeps_the_split`, `delete_with_unsaved_text_writes_before_it`, `a_failed_open_in_a_new_tab_leaves_an_empty_group_that_holds_nothing`.
- [ ] **Step 2:** Run them, expect failures.
- [ ] **Step 3:** Make each of these paths act on every group, not the active one: the autosave tick and `autosave_completed`, the close flush, `leave_vault`, `set_channel`, the vim flag and suggestions on vault switch (`reopen.rs`), `file_op_ended` (`file_ops.rs:661`), the rename and move retarget (`file_ops.rs:552-578`) and `note_gone` (`file_ops.rs:607-622`). Also fix the `attachment_loaded` carry-over (drop the result when the group is gone, apply it to the started group).
- [ ] **Step 4:** Run, PASS. Commit.

### Task 7: Tab strip, label, chords

**Files:**
- Create: `gui/src/workspace/tab_strip.rs`
- Modify: `gui/src/workspace/tree_view.rs` (`render_editor` call site), `gui/src/keymap.rs`, `gui/src/workspace/keyboard_help.rs`, `gui/src/workspace/palette.rs`
- Test: `gui/src/workspace/tab_strip_tests.rs` (new), `gui/src/keymap/tests.rs`

**Interfaces:**
- Produces: `fn tab_label(&Workspace, TabId) -> SharedString` (title of the active group's note, plus ` +N` when the tab holds more groups; an empty group reads `Empty`); `Workspace::render_tab_strip(...)`; new actions `NewTab`, `CloseTab`, `NextTab`, `PrevTab`; keymap rebinding per Global Constraints (`FocusEditor` to `alt+e`, `FocusSidebar` to `alt+f`, `ToggleSidebar` to `alt+l`, `ToggleRightDrawer` to `alt+r`).

- [ ] **Step 1:** Write tests: `strip_is_hidden_with_one_tab`, `strip_shows_with_two_tabs`, `label_is_the_active_notes_title`, `label_adds_a_count_for_extra_groups`, `label_marks_unsaved_text`, `new_tab_chord_adds_a_tab_with_an_empty_group`, `close_tab_flushes_every_group_first`, `closing_the_last_tab_leaves_one_empty_group`, `next_tab_chord_wraps`, and in keymap tests `default_chords_have_no_duplicates`, `tab_chords_match_the_constraints`, `ctrl_w_does_not_close_a_tab_while_vim_holds_a_pending_prefix`.
- [ ] **Step 2:** Run, expect failures.
- [ ] **Step 3:** Render the strip above the shown tab's groups, scroll it sideways when full, keep the active tab in view. Use `Theme::action()` and `clickable::register` for hover (memory `tui-clickable-style`: no underlines or fancy glyphs).
- [ ] **Step 4:** Run, PASS. Commit.

### Task 8: A note changes on disk while a tab holds it (done in Task 6b)

Skip this task: its tests and code moved into Task 6b. The text is kept for reference.

**Files:**
- Modify: `gui/src/workspace/file_ops.rs`, `reopen.rs`
- Test: `gui/src/workspace/tabs_tests.rs`

**Interfaces:**
- Consumes: `locate_note`, `EditorRegion`. Produces: `Workspace::note_moved(&mut self, from: &VaultPath, to: &VaultPath)`, `note_deleted(&mut self, &VaultPath)`.

- [ ] **Step 1:** Write `rename_updates_a_group_in_a_hidden_tab`, `move_of_a_folder_updates_every_group_below_it`, `delete_empties_the_group_in_place_and_keeps_the_split`, `delete_with_unsaved_text_writes_before_it` (the existing single-note rule, applied per group).
- [ ] **Step 2:** Run, expect failures. Step 3: implement. Step 4: run, PASS. Commit.

---

## Milestone 5: Splits

### Task 9: Split, close, header, target marker, zoom

**Files:**
- Create: `gui/src/workspace/group_header.rs`
- Modify: `gui/src/workspace/tree_view.rs`, `workspace.rs` (`SplitSlot*`/`CloseSlot` actions act on the focused leaf), `gui/src/workspace/zoom_tests.rs`
- Test: `gui/src/workspace/split_tests.rs` (new)

**Interfaces:**
- Consumes: `EditorRegion::{split_group, close_group}`. Produces: `Workspace::split_focused(&mut self, Axis, cx)`, `close_focused(&mut self, cx)`; the empty-group hint (offers the note browser); the target marker (the active group's border while the keyboard is in a slot).

- [ ] **Step 1:** Write tests: `split_chord_on_a_group_adds_an_empty_group`, `split_chord_on_a_slot_still_splits_the_slot`, `header_hidden_with_one_group`, `header_shows_title_unsaved_marker_and_close_with_two_groups`, `closing_a_group_gives_its_space_to_a_neighbor`, `closing_the_last_group_closes_the_tab`, `target_marker_shows_on_the_active_group_while_focus_is_in_a_slot`, `plain_open_from_files_replaces_the_marked_group`, `zoom_on_a_group_shows_only_that_group`, `switching_tabs_while_zoomed_ends_the_zoom`, `groups_never_collapse_in_a_narrow_window`.
- [ ] **Step 2:** Run, expect failures. Step 3: implement; the region's minimum width is `EDITOR_MIN_REMS` times the widest row of groups in the shown tab. Step 4: PASS. Commit.

---

## Milestone 6: Drag and drop

### Task 10: Header drag, inner zones, strip during a drag

**Files:**
- Modify: `gui/src/workspace/drop_zones.rs`, `tab_strip.rs`, `group_header.rs`
- Test: `gui/src/workspace/drop_tests.rs`

**Interfaces:**
- Consumes: `EditorRegion::{move_group_to_tab, split_group}`. Produces: an inner layer of drop zones on each group (edges split, centre swaps the two notes), the outer layer unchanged, and tab-strip drop targets (a label, and the plus button).

- [ ] **Step 1:** Write tests: `dragging_a_header_shows_the_strip_even_with_one_tab`, `drop_on_a_group_edge_splits_it_with_the_dragged_note`, `drop_on_a_group_centre_swaps_the_two_notes`, `drop_on_a_tab_label_adds_a_split_right_of_that_tabs_active_group`, `drop_on_plus_moves_the_note_into_a_new_tab`, `dropping_a_notes_only_group_leaves_no_empty_group_behind`, `a_drag_cancelled_changes_nothing`, `zones_do_not_overlap_between_inner_and_outer_layers`.
- [ ] **Step 2:** Run, expect failures. Step 3: implement, reusing the zone highlighting from `drop_zones.rs`. Step 4: PASS. Commit.

---

## Milestone 7: Session restore

### Task 11: `SessionFile`

**Files:**
- Create: `tui/src/settings/session.rs`
- Modify: `tui/src/settings/mod.rs`, `tui/src/cli/commands/workspace.rs` (workspace rename and remove go through `SessionFile`, as they do for `HistoryFile`)
- Test: `tui/tests/session_file_test.rs` (new)

**Interfaces:**
- Produces: `pub struct SessionFile { path: SystemPath }` with `in_dir(dir: &SystemPath, workspace_name: &str) -> Self` (same directory as `HistoryFile::in_dir`), `exists()`, `load(&self) -> Option<SessionRecord>`, `save(&self, &SessionRecord) -> Result<(), SystemError>` (atomic); `SessionRecord { tabs: Vec<TabRecord>, shown: usize }`, `TabRecord { tree: GroupTreeRecord, active: usize }`, `GroupTreeRecord` is a leaf holding `Option<VaultPath>` or a split with axis, weights and children. Plain values only.

- [ ] **Step 1:** Write tests: `round_trips_a_two_tab_record`, `missing_file_loads_none`, `half_written_file_loads_none_without_error`, `session_and_history_files_share_a_directory`, `workspace_rename_moves_the_session_file`, `workspace_remove_deletes_the_session_file`.
- [ ] **Step 2:** Run `cargo test -p kimun-notes --test session_file_test`, expect failures. Step 3: implement over the same `system` helpers `HistoryFile` uses. Step 4: PASS. Commit.

### Task 12: Record and restore

**Files:**
- Modify: `tui/src/logic/editor_region/mod.rs` (`EditorRegion::to_record`, `from_record`), `gui/src/workspace.rs` (save after a change, debounced, and on quit; restore at start), `gui/src/workspace/reopen.rs`
- Test: `gui/src/workspace/session_tests.rs` (new), `tui/src/logic/editor_region/tests.rs`

**Interfaces:**
- Produces: `EditorRegion::to_record(&self, note_of: impl Fn(GroupId) -> Option<VaultPath>) -> SessionRecord`; `EditorRegion::from_record(&SessionRecord, exists: impl Fn(&VaultPath) -> bool) -> (EditorRegion, Vec<(GroupId, VaultPath)>)` (the notes to open per group; a missing note leaves its group empty).

- [ ] **Step 1:** Write tests: `record_then_restore_gives_the_same_arrangement`, `restore_drops_a_missing_note_and_keeps_the_rest`, `restore_with_every_note_missing_gives_one_empty_group`, `restore_ignores_a_duplicate_note_and_keeps_the_first`, `restore_shows_the_recorded_tab_and_active_group`, `a_change_writes_the_record_after_the_debounce`, `quit_writes_the_record_at_once`.
- [ ] **Step 2:** Run, expect failures. Step 3: implement. Step 4: PASS. Commit.

### Task 13: Close-out

**Files:**
- Modify: `CONTEXT.md` (style cleanup of the entries this work added), `docs/` (the end-user chord and tab docs), `adr/0058-...md` (status stays Accepted)

- [ ] **Step 1:** Add a user-facing docs page for tabs, splits and the new chords under `docs/` (end-user only; no plans).
- [ ] **Step 2:** Run the full CI gate set. Fix findings. Commit.
