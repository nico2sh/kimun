# Editor Tabs, Splits and Note Menu: Review Fix Wave

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** Fix the correctness findings and remove the redundancy that the `/code-review` of branch `editor-tabs-splits` reported, with no change in behavior except where a finding is a bug.

**Architecture:** Seven tasks, ordered by risk: data-safety bugs first, then small shared helpers, then shared UI components, then the two larger refactors, then leftovers. After every task a reviewer checks the task's diff for regressions against the behavior the existing tests pin.

**Tech Stack:** Rust, GPUI through gpui-kit, crates `kimun-gui` (`gui/`) and `kimun-notes` (`tui/src/logic`, `tui/src/settings`).

**Spec:** ADR-0058 (`design/adr/0058-a-tab-is-a-workspace-of-editor-groups.md`), CONTEXT.md entries Tab, Editor group, Active group, Note menu, Session file. The review findings are in `.superpowers/sdd/2026-11-13-gui-note-menu/code-review-findings.md`.

## Global Constraints

- Every reported bug gets a failing test first (RED), run before the fix. If the test cannot be made to fail, the finding is not a bug: report that with the evidence and do not change the code for it.
- A pure refactor task changes no test expectation. If an existing test must change, the task stops and reports why.
- Gates after each task: `cargo test -p kimun-gui` (and `cargo test -p kimun-notes` when `tui/` changed), `cargo check -p kimun-gui -p kimun-notes --tests` with zero warnings, `cargo clippy` with `-D warnings`, `cargo fmt --check`, `python3 .github/scripts/check-host-fs.py`.
- No unsaved text may be lost on any path. Rename, move, delete, close, restore and autosave paths keep their current flush behavior.
- Never hardcode `.md` or `/`. Use `VaultPath` and core functions.
- Commit only the task's own files with explicit `git add`. Do not push.

## Review Focus

- A refactor that merges two copies must keep each caller's current ordering (for example, active group first) and its fallback (for example, to the active group).
- The generic fan-out helper must keep the order in which results are awaited and must not swallow a panicked or cancelled flush.
- The merged split renderer must keep divider drag, minimum sizes and the handle overlay exactly as tested for both the slot tree and the group tree.
- Moving the autosave tick or the session record trigger must not delay a save past its current interval, and a structural change must still reach the session file.

---

### Task 1: Data-safety fixes

**Files:** `gui/src/workspace/note_menu.rs`, `gui/src/workspace/file_ops.rs`, `gui/src/workspace/note.rs`, `gui/src/workspace/session.rs`, `gui/src/workspace/tab_strip.rs`, `gui/src/workspace/note_flush.rs`; tests in the matching `*_tests.rs` files.

**Interfaces:**
- Produces: `fn path_at_or_below(note: &VaultPath, base: &VaultPath) -> bool` (a core-style predicate: `note.is_like(base) || base.is_ancestor_of(note)`; if core already has the right method, use it and add no function) used by `forget_note_menu_under`, `note_deleted` and `empty_groups_where`.

- [ ] **Step 1:** Write failing tests, one per item below, and run them to see RED.
  1. `a_menu_pick_refuses_when_the_group_now_shows_another_note`: open the menu on group A (note X), land note Y in A without closing the menu (open the note through a path that does not call `forget_note_menu_of`), pick Delete: no dialog for X opens.
  2. `a_move_of_an_open_note_that_cannot_start_follows_or_empties_every_group` (the `note_moved` None branch: a group whose note matches a rename but whose rename cannot start must be followed or emptied, never left on the old path; verify the claim first by reading `note_moved`, and if the branch is unreachable, say so and drop this item).
  3. `note_deleted_empties_groups_at_or_below_the_deleted_path` (a folder delete empties every group below it, and a note delete empties its group, written against the `path_at_or_below` predicate, not `relocated`).
  4. `structural_commands_wait_for_a_pending_restore` (new tab, split, tab step and group close issued while a stored record restores are held and applied after the restore lands, not discarded).
  5. `a_dropped_flush_request_does_not_abort_the_groups_autosave`.
  6. `the_discard_guard_is_not_fooled_by_revisions_that_sum_equal` (replace the sum of revisions with a per-group comparison).
- [ ] **Step 2:** Implement the fixes. `run_note_menu_pick` re-reads the note from `self.state(group)` and refuses (closing the menu) when it differs from the menu's `target`. Add `path_at_or_below` once and replace the three `relocated(...).is_some()` call sites.
- [ ] **Step 3:** Run all gates. Commit `fix: close the stale-target, move, delete and restore data paths`.

### Task 2: Shared helpers for repeated logic

**Files:** `gui/src/workspace/file_ops.rs`, `gui/src/workspace/note.rs`, `gui/src/workspace/reopen.rs`, `gui/src/workspace/tab_strip.rs`, `gui/src/workspace/properties.rs`, `tui/src/logic/layout_tree/mod.rs`, `tui/src/logic/editor_region/mod.rs`, `tui/src/logic/layout_tree/spec.rs` as needed.

**Interfaces:**
- Produces: `async fn run_all_of<T, F: Future<Output = T>>(items: impl IntoIterator<Item = (GroupId, F)>) -> Vec<(GroupId, Result<T, JoinError>)>` (name may differ; one generic helper that spawns each future with `tokio::spawn` and awaits them in order) replacing `run_all`, `run_all_reads` and the inline loops in `note.rs::close_flush` and `reopen.rs`.
- Produces: `Workspace::group_where(&self, pred: impl Fn(&NoteHost) -> bool) -> Option<GroupId>` with an explicit order argument or two named variants (`group_where` and `group_where_active_first`) so each caller keeps its current order; replaces the scans in `locate_note`, `group_saving`, `note_count_loaded`, `properties.rs::group_holding` and the closure in `reload_from_disk`.
- Produces: `Dir::split_axis(self) -> (Axis, bool)` (axis and "new leaf goes before") in the layout module, used by `LayoutTree::place_beside_leaf` and by `EditorRegion`.

- [ ] **Step 1:** Run the full gates first and record the test count as the baseline.
- [ ] **Step 2:** Introduce each helper, convert every call site, delete the old copies. No test expectation changes. Add one small unit test per new helper (order preserved, fallback preserved, `Dir` mapping covers the four directions).
- [ ] **Step 3:** Run all gates; the test count must be the baseline plus the new helper tests. Commit `refactor: one helper each for the flush fan-out, the group scan and the direction mapping`.

### Task 3: Shared close button, unsaved dot and chord tooltip

**Files:** `gui/src/workspace/tab_strip.rs`, `gui/src/workspace/group_header.rs`, `gui/src/workspace/sort.rs`, `gui/src/workspace/find.rs`, `gui/src/workspace/picker.rs`, `gui/src/workspace.rs`; new `gui/src/workspace/chrome.rs` if a new file reads better than an existing module.

**Interfaces:**
- Produces: `fn close_button(id: ElementId, label: &'static str, tip: SharedString, on_close: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> impl IntoElement` (close affordance with icon, hover fill, stop-propagation click), `fn unsaved_dot(id: ElementId, cx: &App) -> impl IntoElement`, and `fn tooltip_with_chord(label: &str, action: &ActionShortcuts, cx: &App) -> SharedString` returning `"Label (chord)"` or `"Label"`.

- [ ] **Step 1:** Run the gates and record the baseline test count.
- [ ] **Step 2:** Add the helpers, convert the tab strip, the group header and every `match keymap::chord_label(..)` tooltip site, with identical ids, sizes, roles and aria labels so existing tests pass unchanged.
- [ ] **Step 3:** Run all gates; add a tiny test for `tooltip_with_chord` (with and without a chord). Commit `refactor: shared close button, unsaved dot and chord tooltip`.

### Task 4: One split renderer for the slot tree and the group tree

**Files:** `gui/src/workspace/tree_view.rs` (`render_node`, `render_group_node`, `split_frame`).

**Interfaces:**
- Produces: one function that lays out an N-ary split from its children, a leaf renderer closure and a divider constructor closure (`DividerAt::Leaf` vs `DividerAt::Group`), replacing the duplicated bookkeeping in both renderers.

- [ ] **Step 1:** Run the gates; record baseline. Read the two renderers and write down every difference (weight normalization, `any_divider` gating, gap color). For each difference decide, with a test, whether it is intended or drift; fix drift toward the behavior the tests pin and state it in the report.
- [ ] **Step 2:** Extract the shared function and convert both renderers. No test expectation changes.
- [ ] **Step 3:** Run all gates, including the divider and drop tests (`cargo test -p kimun-gui drop slot split zoom`). Commit `refactor: one split renderer for both trees`.

### Task 5: Autosave and session-record cost

**Files:** `gui/src/workspace/note.rs` (`autosave`), `gui/src/workspace/session.rs` (`session_changed`, `SessionWriter`), `gui/src/workspace/layout_writer.rs` as needed.

- [ ] **Step 1:** Write tests that pin the current behavior and would catch a regression: a dirty note is written within one autosave interval in a 6-group workspace (count the writes: each dirty group once per interval, none more), and a structural change (open, split, close, move, resize, tab switch) still reaches the session file while a hover or divider-drag notify does not rebuild the record (count builds through a test counter).
- [ ] **Step 2:** Make the autosave tick handle only the group whose tick fired, or move the tick to the workspace, whichever keeps the current timing. Mark the session record dirty at the structural mutation points and build it only when marked; keep the equality check as a safety net. If `SessionWriter` and the layout writer share a coalescing pattern, extract it once and reuse it; if the difference is real, keep both and say why.
- [ ] **Step 3:** Run all gates. Commit `perf: autosave per group tick and a dirty-flagged session record`.

### Task 6: Leftovers and parked minors

**Files:** `gui/src/workspace/note.rs`, `tui/src/settings/session.rs`, `gui/src/workspace.rs`, `gui/src/workspace/group_header.rs`, `gui/src/workspace/note_menu_tests.rs`.

- [ ] **Step 1:** Remove the stale `#[allow(dead_code)]` on `open_note_in_new_tab` and `open_note_in_split`; remove `SessionFile::move_to` if nothing but tests calls it (delete or rewrite its tests); make `SessionFile::beside` take the workspace name the way `settings.session_for(name)` does if that removes the file-stem re-derivation without changing paths; in `switch_read` call `drop_attachment_in(group)` instead of the inline reset; make the `FocusRegion` arm call `focus_group` or a shared piece of it instead of repeating `sync_active_status` and `refresh_note_counts`.
- [ ] **Step 2:** Parked menu minors: inset the corner button (`right_4` or a measured offset) so it clears a scrollbar; make the dim test assert the rendered hover style if the kit allows, otherwise rename it to say it checks the opacity constants; add a test that a press on the header's menu button does not start a group drag.
- [ ] **Step 3:** Run all gates. Commit `refactor: remove leftovers and close the parked menu minors`.
