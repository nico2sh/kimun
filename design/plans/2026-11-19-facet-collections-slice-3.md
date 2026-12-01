# Facet collections (slice 3) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** From the Find view (or the palette) a user can open the notes that a query returns as one read-only document, in a facet view, narrowed by the same pills as a single note, with facets merged by text across the notes.

**Architecture:** Pure logic stays in shared crates: the merge, the per-note selection and one cap across notes go in a new core module (`core/src/note/collection.rs`), the bounded loader of a query's notes goes in the shared logic crate (`tui/src/logic/query/collection.rs`), and the session record gets an optional collection field. In the GUI, `FacetView` is generalized so that a single-note view is a collection of one member (a behavior-preserving refactor first, with every slice 1 and 2 test unchanged), then the collection features are added on top. The workspace side lives in a new `gui/src/workspace/collection_group.rs`, a sibling of `facet_group.rs`.

**Tech Stack:** Rust, GPUI with the kit, `kimun_core::note` (facets, facet_view), `kimun-notes` logic crate.

**Spec:** `design/adr/0061-facet-view-is-a-read-only-editor-group-content-kind.md` and the Facet and Collection entries in `CONTEXT.md` (decisions already made: the list of notes is fixed when the view opens, content is live, a manual refresh runs the query again, a restore runs the query again, a piece shows which note it comes from, there is no note facet, equal facets merge by text across notes, a follow resolves relative to the piece's own note). The exploration of the code on 2026-11-19 is the base for the interfaces below. Slices 1 and 2 and the UX polish are built and uncommitted in the working tree.

## Global Constraints

- Read-only. A follow and a jump to source open a new tab, as for a single note. Plain click on an inline tag, link or heading toggles its facet, primary+click follows.
- A collection is the notes of ONE query, resolved once: the stored query is the RESOLVED string (`resolve_for_search` with the open note), never the template with `{note}`. If it cannot be resolved, refuse with a flash: "This query needs an open note."
- The note list: `NoteVault::search_notes(resolved)`; order is the query's `or:` directive, else lowercase file name (the same fallback Find uses). At most `COLLECTION_NOTE_CAP = 500` notes are taken. When more match, the view says so ("Showing the first 500 of N notes").
- Notes are read at most 8 at a time. A note that cannot be read is left out, and the user gets one flash with the count ("Could not read N notes").
- Merged facets: equal `Facet` values merge across notes. A merged entry's `count` is the sum of its occurrences, its `label` is the first one seen in list order, and heading order is (note order, position in note). There is no note facet.
- Selection per note: with no picks every note shows whole. With picks, a note appears only if it has at least one selected range. OR within a kind, AND across kinds, applied inside each note.
- One cap across notes: at most `MAX_RANGES = 100` pieces drawn in list order; `Show more` doubles it. A reveal never crosses a note boundary (gap 0 and the last gap of each note are that note's own).
- A piece of a collection shows its note title as the first, plain (not clickable, not a facet) segment of the breadcrumb row, then the heading crumbs. `Open source` still opens THAT piece's note. Follow, Open source and a crumb click all use the piece's own note.
- Content is live: when any member note is saved or reloaded, only that member is re-read and re-derived; picks are pruned against the merged set; reveals reset. The member list is not changed by a save (a saved note that no longer matches stays). A deleted member leaves the list. A rename or move updates the member path (a folder move updates every member under it). If no member is left, the view shows its empty state and keeps the group.
- Manual refresh: the Refresh button, the `r` key in the view and a palette command run the stored query again, replace the member list, prune picks and reset reveals.
- Entry: a button in the Find tool bar ("Open as collection", with a tooltip) and a palette command "Open results as collection". Both use the Find view's current query text. No new default chord.
- A collection group has no note: its host holds no note (same invariant as a facet group), FILES marks nothing, the Note menu shows only the layout items, the funnel toggle button is replaced by a Refresh button, and the toggle command refuses with "No editor to go back to". The funnel mark stays before the title in the header and the tab. The title is the resolved query text.
- Session: a leaf gets an optional `collection: { query, facets }` field (old builds read it as an empty group and keep the rest). `SESSION_VERSION` stays 1. A restore runs the query again; a query that now returns nothing leaves the view in its empty state (message "No notes match this query", with Refresh) and keeps the record until the user changes something.
- Keep the quiet look and the 24 px, tooltip, aria-label and icon rules from the UX polish plan. Wording: "piece", "note", "block" only for hidden counts.
- Package names: `kimun-gui`, `kimun-notes`, `kimun_core`. The user commits themselves, so tasks end at green tests with no commit step.
- Known and unrelated: `core/tests/extraction_snapshot` fails because the sample note `example/personal/2026-07-summer-log.md` is in the scanned corpus. Ignore it and say so.
- Line numbers below come from a read on 2026-11-19. Find each item by its symbol first. `gui/src/workspace/facet_tests.rs` is over 100 KB: put new tests in `gui/src/workspace/collection_tests.rs` and promote the few shared helpers you need to `pub(super)`.

## Review Focus

- A query that returns 0 notes, 1 note and more than 500 notes (the cap text and the empty state) (Tasks 2, 4 and 6).
- The same note open in an editor group and as a collection member: a save in the editor updates the member and nothing else (Task 5).
- A member is deleted, renamed, or moved with its folder while the view is open (Task 5).
- Restore after a restart when the query now returns different notes, or nothing, or a picked facet is gone (Task 7).
- A follow from a piece resolves relative to that piece's own note, with two notes in different folders that hold the same relative link (Tasks 3 and 5).
- A `{note}` query (backlinks): the stored string is resolved, and restore does not change with the open note (Tasks 6 and 7).

---

### Task 1: Collection logic (core)

**Files:**
- Create: `core/src/note/collection.rs`
- Modify: `core/src/note/mod.rs` (`pub(crate) mod collection;` and the exports)
- Test: inline tests

**Interfaces:**
- Consumes: `NoteFacets`, `FacetEntry`, `Facet`, `FacetKind`, `select_blocks`, `plan_chunks`, `ChunkPlan`, `MAX_RANGES` (core/src/note).
- Produces:

```rust
/// Entries of all notes merged by `Facet`: summed `count`, first label in list
/// order, `scopes` empty (a scope is per note). Heading entries keep (note order,
/// position) order. Other kinds keep first-seen order.
pub fn merge_entries(notes: &[&NoteFacets]) -> Vec<FacetEntry>

/// Per note, the block ranges that `picks` select. No picks: every note whole
/// (`[0..blocks.len()]`, and `[]` for a note with no blocks). With picks: the
/// result of `select_blocks` for that note (a note that selects nothing gets `[]`).
pub fn select_collection(notes: &[&NoteFacets], picks: &[Facet]) -> Vec<Vec<Range<usize>>>

pub struct NotePlan { pub note: usize, pub chunks: Vec<ChunkPlan> }

/// Chunks per note, in list order, under ONE cap `limit` across notes. Notes with no
/// chunk are left out. The second value counts the chunks left out by the cap
/// (over all notes). Each note's hidden counts and crumbs are those of
/// `plan_chunks(facets, text, shown, usize::MAX)`.
pub fn plan_collection(notes: &[(&NoteFacets, &str)], shown: &[Vec<Range<usize>>], limit: usize)
    -> (Vec<NotePlan>, usize)
```

- [ ] **Step 1: Write the failing tests:** `merge_sums_counts_and_keeps_the_first_label`, `equal_facets_merge_across_notes_ignoring_case_and_heading_level`, `heading_entries_keep_note_then_position_order`, `merge_of_no_notes_is_empty`, `no_picks_select_every_note_whole`, `a_note_without_blocks_selects_nothing`, `picks_select_per_note_with_or_and_and`, `a_note_that_selects_nothing_is_empty_but_keeps_its_slot`, `one_cap_spans_notes_in_list_order`, `the_cut_count_covers_all_notes`, `a_note_with_no_chunks_is_left_out_of_the_plan`, `hidden_counts_stay_inside_each_note`, `crumbs_belong_to_each_notes_own_headings`, `crlf_notes_plan_the_same`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun_core --lib note::collection` fails to compile.
- [ ] **Step 3: Implement** with the existing `select_blocks` and `plan_chunks`. Do not copy their logic; call them.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun_core`.

### Task 2: Filter bar and loader (shared crates)

**Files:**
- Modify: `tui/src/logic/facet_bar.rs` (`empty_reason`, `summary`)
- Create: `tui/src/logic/query/collection.rs` (+ `mod` line in `tui/src/logic/query/mod.rs`)
- Test: inline tests in both

**Interfaces:**
- Consumes: `FacetBar`, `NoteFacets`, `select_blocks`; `kimun_core::NoteVault::{search_notes, get_note_text}`; `tui/src/logic/query/find.rs` (`load_query_page`'s filename-lowercase fallback sort and `PAGE_READS_AT_ONCE = 8` pattern); `tui/src/logic/query/vars.rs` (`resolve_for_search`, `QueryContext`).
- Produces:

```rust
// facet_bar.rs, signature changes:
pub fn empty_reason(&self, facets: &NoteFacets, any_shown: bool) -> Option<String>
    // None when picks are empty or any_shown; otherwise as before. It no longer calls select_blocks.
pub fn summary(&self, facets: &NoteFacets, pieces: usize, notes: Option<usize>) -> Option<String>
    // Some(n) appends " in N notes" after the pieces ("· 12 pieces in 5 notes", "1 note")

// collection.rs:
pub const COLLECTION_NOTE_CAP: usize = 500;
pub struct LoadedNote { pub path: VaultPath, pub title: String, pub text: String }
pub struct CollectionLoad { pub notes: Vec<LoadedNote>, pub total: usize, pub unreadable: usize }
/// Resolve `template` against `ctx`; `None` when it needs a note and none is open.
pub fn resolve_collection_query(template: &str, ctx: &QueryContext) -> Option<String>
/// Search `resolved`, order (the `or:` directive, else lowercase file name), keep at
/// most `COLLECTION_NOTE_CAP`, read the texts 8 at a time. `total` is the hits before the cap.
pub async fn load_collection(vault: &NoteVault, resolved: &str) -> Result<CollectionLoad, VaultError>
```

Update every caller of `empty_reason` and `summary` (single-note view passes `any_shown = !plans.is_empty()` and `notes = None`), and the slice 2 and UX polish tests that call them.

- [ ] **Step 1: Write the failing tests:** facet_bar: `empty_reason_uses_the_any_shown_flag`, `summary_names_notes_when_given`, `summary_without_notes_is_unchanged`. collection.rs (use the test vault helper that the other tui logic tests use, or an in-memory vault if that is the pattern; find how `load_query_page` is tested): `resolve_returns_none_without_a_note_for_a_note_query`, `resolve_replaces_note_with_the_quoted_clean_name`, `load_orders_by_the_query_directive`, `load_falls_back_to_lowercase_file_name`, `load_caps_at_the_note_cap_and_reports_the_total`, `load_counts_an_unreadable_note_and_skips_it`, `load_reads_at_most_eight_at_once` (if it can be observed; otherwise assert the constant and that `buffered` is used, and say so), `a_query_with_no_hits_loads_nothing`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-notes logic::facet_bar logic::query::collection` fails.
- [ ] **Step 3: Implement.** Reuse `load_query_page`'s sort and its bounded-read idiom; do not call `load_query_page` itself (it reads every text for a context paragraph).
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-notes` and `cargo test -p kimun-gui workspace::facet` (callers).

### Task 3: Generalize FacetView to members (no behavior change)

**Files:**
- Modify: `gui/src/workspace/facet.rs`, `gui/src/workspace/facet/keys.rs`, `gui/src/workspace/facet_group.rs`, `gui/src/workspace/facet_list.rs` and `facet_ui.rs` if needed
- Test: the existing `facet_tests.rs` must pass with only the event-shape edits below

**Interfaces:**
- Consumes: Task 1's `merge_entries`, `select_collection`, `plan_collection`; the existing `reveal`, `reveal_gap`.
- Produces: `FacetView` holds `members: Vec<Member>` with `Member { path: VaultPath, title: String, text: String, facets: NoteFacets, shown: Vec<Range<usize>> }`, a merged `NoteFacets { blocks: vec![], entries }` for the bar, and plans as `Vec<NotePlan>` flattened to per-chunk `(member, chunk_in_member)` addressing. A single-note view is one member and draws exactly as before (no title row). Events change shape:

```rust
pub enum FacetEvent {
    OpenSource { note: VaultPath, line: usize },
    Follow { from: VaultPath, target: FollowTarget },
    PicksChanged,
}
```

Per-chunk behavior uses the chunk's member: `pressed_facet(target, line, &member.path)`, `first_line` (the member's blocks and text), `reveal` and `reveal_all` (the member's `shown` and block count), gap ids keep the global index with the first and last gap of each member as that member's own. `toggle` and `list_drawable` use the merged entries. `facet_group.rs` handlers read the event's own `note` and `from` instead of `source()`. Keep `FacetView::new(source, text, picks, cx)`, `source()`, `set_text`, `set_source` for the single-note case as thin wrappers over the member model.

- [ ] **Step 1: Write the failing tests:** only what the event change needs: `open_source_names_its_note`, `follow_names_the_note_it_started_in`. Everything else is the existing suite as the guard.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui workspace::facet` fails to compile on the new event shape.
- [ ] **Step 3: Refactor** in small steps, running `cargo test -p kimun-gui workspace::facet` after each. If `facet.rs` passes about 1100 lines, move member and plan bookkeeping to `gui/src/workspace/facet/members.rs`.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui` with no change to any other existing test than the two event call sites, and `cargo clippy -p kimun-gui --all-targets`.

### Task 4: Collection features in the view

**Files:**
- Modify: `gui/src/workspace/facet.rs` and `facet/members.rs`, `facet_ui.rs`, `facet/keys.rs`
- Test: `gui/src/workspace/collection_tests.rs` (new)

**Interfaces:**
- Consumes: Tasks 1 to 3.
- Produces:

```rust
pub struct MemberInit { pub path: VaultPath, pub title: String, pub text: String }

impl FacetView {
    /// A collection view of `members` (list order kept), the resolved `query`, the
    /// `total` hits (for the "first 500 of N" line) and the picks (pruned against the merged set).
    pub fn new_collection(query: String, members: Vec<MemberInit>, total: usize,
                          picks: Vec<Facet>, cx: &mut Context<Self>) -> Self;
    pub fn query(&self) -> Option<&str>;                 // None for a single-note view
    pub fn is_collection(&self) -> bool;
    /// Replace the member list (a manual refresh): prune picks, reset reveals.
    pub fn replace_members(&mut self, members: Vec<MemberInit>, total: usize, cx: &mut Context<Self>);
    /// A member's new text (a save or reload): only that member re-derives. No-op for an unknown path.
    pub fn set_member_text(&mut self, path: &VaultPath, text: String, cx: &mut Context<Self>);
    /// Rename or move: re-key a member (no re-read; the caller re-reads).
    pub fn set_member_path(&mut self, from: &VaultPath, to: VaultPath);
    /// A deleted member leaves the list. Returns true if one was removed.
    pub fn remove_member(&mut self, path: &VaultPath, cx: &mut Context<Self>) -> bool;
    pub fn member_paths(&self) -> Vec<VaultPath>;
}

// ids: pub(crate) fn note_title_id(chunk: usize), REFRESH_ID (the in-view Refresh text button)
```

Behavior: the first piece of each note in the plan shows a note-title row (plain, bright) above its breadcrumb row, so every piece is attributable; the breadcrumb row reads `Title › Day › Section` as one row (the title segment is plain text, the crumbs stay clickable, `Open source` stays at the right). The summary line passes `notes = Some(count of notes drawn or cut with a selection)`. The empty states: no members (the query returned nothing, or all members were deleted): "No notes match this query." with a `Refresh` text button; picks that select nothing: the existing message with `Remove last pick`. When `total` is more than the members: a muted line under the bar, "Showing the first 500 of N notes". The `r` key (not while a text field has focus) and the Refresh button emit a new `FacetEvent::Refresh`. The single-note view never shows a title row, a Refresh button or the `r` key.

- [ ] **Step 1: Write the failing tests** in `collection_tests.rs`, headless like the facet tests (copy the `open` helper): `a_collection_shows_every_note_whole_with_no_picks`, `each_notes_first_piece_shows_its_title`, `a_tag_pick_shows_only_the_notes_that_hold_it`, `merged_pills_count_across_notes`, `the_same_heading_in_two_notes_is_one_pill_that_shows_both`, `a_day_and_a_tag_intersect_inside_each_note`, `one_cap_spans_notes_and_show_more_doubles_it`, `reveal_never_crosses_a_note_boundary`, `show_all_fills_only_its_own_gap`, `open_source_names_the_pieces_own_note`, `a_follow_resolves_from_the_pieces_own_note` (two notes in different folders, the same relative link), `set_member_text_updates_only_that_member`, `set_member_text_prunes_a_vanished_pick`, `remove_member_drops_it_and_keeps_the_rest`, `set_member_path_rekeys_a_member`, `an_empty_collection_shows_the_message_and_refresh`, `the_first_500_line_shows_when_total_exceeds_members`, `r_and_the_button_emit_refresh_in_a_collection_only`, `the_summary_names_the_notes`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui workspace::collection` fails to compile.
- [ ] **Step 3: Implement** on the member model from Task 3. Reuse `plan_collection`, `select_collection` and `reveal`; add no second planning path.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui` and clippy.

### Task 5: A group shows a collection

**Files:**
- Create: `gui/src/workspace/collection_group.rs` (+ `mod` line in `gui/src/workspace.rs`)
- Modify: `gui/src/workspace/facet_group.rs`, `group.rs`, `group_header.rs`, `tab_strip.rs`, `note_menu.rs`, `note.rs` and `workspace.rs` (the refresh and file-op dispatch lines), `facet/keys.rs` (stops)
- Test: `gui/src/workspace/collection_tests.rs`

**Interfaces:**
- Consumes: Tasks 2 and 4 (`load_collection`, `new_collection`, member methods), `open_facet_view`'s flush-then-show sequence (`leave_note`, `release_note_in`, `drop_attachment_in`), `facet_loading` and `facet_reading` task slots, `relocated`.
- Produces:

```rust
impl Workspace {
    /// Load the notes of `resolved` (see `load_collection`) and show them as a collection in `group`,
    /// replacing what the group shows. Replaces an earlier load for that group. Flushes the group's
    /// own note first, as `open_facet_view` does.
    pub fn open_collection(&mut self, group: GroupId, resolved: String, picks: Vec<Facet>, cx: &mut Context<Self>);
    /// Run the stored query again for the collection in `group`.
    pub fn refresh_collection(&mut self, group: GroupId, cx: &mut Context<Self>);
    pub(super) fn collection_query_in(&self, group: GroupId, cx: &App) -> Option<String>;
}
```

Rules to implement: the group's host keeps `note: None`; `facet_source_in` returns `None` for a collection (add `collection_query_in`), `shown_note_in` returns `None`, FILES marks nothing (`sync_active_status`), and every code site that read `facet_source_in(..).is_some()` to mean "a facet group" is changed to use a new `facet_group_in(group)` that is true for both. Title (header and tab) is the query text, with the funnel mark. The header funnel button is replaced by a Refresh button (24 px, tooltip "Refresh results", same look as the funnel button) in a collection group and in the lone-group corner. The Note menu in a collection group has only Split right, Split down, New tab, Close group, Close tab (no Properties, no Edit note, no note file operations). `toggle_facet_view` on a collection refuses with `NO_EDITOR_TO_RETURN_TO` ("No editor to go back to"). Live update: in `refresh_facets` (called from the save and reload paths in note.rs and workspace.rs), for every collection group holding that path, re-read only that note and call `set_member_text` (task kept per path in a map, not the single `facet_reading` slot). File ops: rename or move calls `set_member_path` for each affected member via `relocated` and re-reads it; delete calls `remove_member`. `FacetEvent::OpenSource { note, .. }` opens that note in a new tab. `FacetEvent::Follow { from, target }` calls `follow_link_from(&from, ..)` with new-tab behavior as for a single note. `FacetEvent::Refresh` calls `refresh_collection`. A load that returns zero notes still shows the view (empty state), never an empty group. Teardown: every path that empties or closes a group drops the collection view, its subscription and its tasks (reuse `drop_facet_in`).

- [ ] **Step 1: Write the failing tests:** `open_collection_shows_the_queries_notes_and_keeps_the_group_noteless`, `a_zero_hit_query_shows_the_empty_view_not_an_empty_group`, `the_group_title_is_the_query_and_has_the_funnel_mark`, `files_marks_nothing_for_a_collection`, `the_note_menu_has_only_layout_items_in_a_collection`, `the_header_and_corner_show_refresh_not_the_funnel`, `the_toggle_command_refuses_in_a_collection`, `saving_a_member_in_an_editor_group_updates_the_member_only`, `saving_a_note_outside_the_collection_changes_nothing`, `renaming_a_member_rekeys_it_and_rereads`, `moving_a_folder_updates_every_member_under_it`, `deleting_a_member_removes_it_and_a_last_delete_shows_the_empty_view`, `a_follow_from_a_piece_opens_a_new_tab_and_resolves_from_its_note`, `open_source_opens_the_pieces_own_note_in_a_new_tab`, `refresh_runs_the_query_again_and_prunes_picks`, `a_second_open_replaces_the_first_load` (newest wins), `closing_the_group_drops_the_view_and_its_tasks`, `the_same_note_in_an_editor_group_and_a_collection_both_follow_a_rename`, `assert_states_in_step_holds_with_a_collection`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui workspace::collection` fails.
- [ ] **Step 3: Implement** site by site, running `cargo check -p kimun-gui` after each.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui`.

### Task 6: Entry points

**Files:**
- Modify: `gui/src/workspace/find.rs` (a `FindEvent::Collection`, the tool-bar button, `on_find_event`), `gui/src/workspace/query_tools.rs` only if the `extras` slot needs a helper, `gui/src/workspace/palette.rs`, `gui/src/keymap.rs`, `tui/src/logic/actions.rs`, `tui/src/keys/action_shortcuts.rs`, the dispatch in `gui/src/workspace.rs`, `gui/src/assets.rs` (an icon if the kit lacks one)
- Test: `gui/src/workspace/collection_tests.rs`, `find_tests.rs` helpers (promote what you need), `gui/src/keymap/tests.rs`

**Interfaces:**
- Consumes: Task 5's `open_collection`, Task 2's `resolve_collection_query`, `QueryTools.extras`, the `ToggleFacetView` action plumbing as the model (`ActionShortcuts` variant, name tables, ordering id, group lists, `TUI_UNBOUND`, default chord `None`, dispatch, palette row and its refusal guard).
- Produces: `ActionShortcuts::OpenQueryAsCollection` (label "Open results as collection", no default chord, palette window row that needs FIND focus like `SaveCurrentQuery`) and a 24 px icon button in the Find tool bar (aria label and tooltip "Open as collection") that sends `FindEvent::Collection`.

Behavior: read `FindView::query()` (the template text). If it is empty, refuse with the Find view's usual "nothing to run" style flash. Resolve with `QueryContext::with_note(open note of the active group)`; if `None`, flash "This query needs an open note." and stop. Otherwise open the collection in the ACTIVE group, flushing that group's note first. The tui crate lists the new action in `TUI_UNBOUND` (it cannot run it).

- [ ] **Step 1: Write the failing tests:** `the_find_button_opens_the_results_as_a_collection`, `the_palette_command_does_the_same_and_needs_find_focus`, `an_empty_query_refuses`, `a_note_query_without_an_open_note_refuses_with_the_flash`, `a_note_query_is_stored_resolved` (open a collection from `<{note}`, assert `query()` is the resolved string), `the_action_has_no_default_chord_and_can_be_bound`, `the_button_has_a_tooltip_label_and_is_24px`, and the tui tests for the action tables (the ordinal and group tests).
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui` and `cargo test -p kimun-notes` fail.
- [ ] **Step 3: Implement** through every plumbing place as `ToggleFacetView` does; find them with `grep -rn ToggleFacetView gui tui`.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui`, `cargo test -p kimun-notes`, `cargo check --workspace --all-targets`.

### Task 7: Session save and restore

**Files:**
- Modify: `tui/src/settings/session.rs` (`CollectionRecord`, the leaf field), `tui/src/logic/editor_region/mod.rs` (`GroupHeld`, `to_record`, `from_record`, `build`, `CollectionViews`, the fresh-start test), `gui/src/workspace/session.rs` (`Seen`, `facet_of` and `facet_matches` or twins, `session_record`, `land_on_record`, `restored_record`, `is_one_group`), `gui/src/startup.rs` (`index_and_restore`, `record_notes`, `SessionRestore`)
- Test: inline tests in the tui files, `gui/src/workspace/session_tests.rs` (add a collection module; promote helpers or copy the few), `gui/src/startup/tests.rs`

**Interfaces:**
- Consumes: Task 5's `open_collection`, the existing `FacetPick` and its conversions.
- Produces:

```rust
// tui/src/settings/session.rs
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionRecord { pub query: String, #[serde(default)] pub facets: Vec<FacetPick> }
// GroupTreeRecord::Leaf gains:
#[serde(default, skip_serializing_if = "Option::is_none")] collection: Option<CollectionRecord>
// editor_region/mod.rs
pub type CollectionViews = Vec<(GroupId, String, Vec<FacetPick>)>;
// from_record returns (EditorRegion, Vec<(GroupId, VaultPath)>, FacetViews, CollectionViews)
// GroupHeld becomes a small enum or struct that can carry a note, a facet view, or a collection.
```

Rules: a leaf with `collection: Some(..)` and `note: None` is a collection group. `from_record` keeps it (no existence check; there is no note) and returns it in `CollectionViews`; the fresh-start test counts collections too; `index_and_restore` lands on the session when notes, facets or collections exist. `land_on_record` opens each collection after the notes and facet views through `open_collection` with the picks converted by `FacetPick::to_facet`; `restored_record` keeps the collection leaf in the expected record even before its query has run, so a restore writes nothing unless a pick was pruned. `Seen` compares (query, picks) allocation-free. A query that returns nothing leaves the view in its empty state and keeps the record. Old files without the field load as before. The record stores the RESOLVED query.

- [ ] **Step 1: Write the failing tests:** tui: `a_collection_leaf_round_trips`, `an_old_file_without_the_field_still_loads`, `a_plain_or_facet_leaf_writes_no_collection_key`, `from_record_keeps_a_collection_and_does_not_reset_to_fresh`, `to_record_writes_the_query_and_picks`. gui: `a_collection_and_its_picks_survive_a_restart`, `a_restore_runs_the_query_again_and_shows_new_results`, `a_restore_with_a_query_that_now_returns_nothing_keeps_the_view_and_the_record`, `a_pick_the_collection_lost_is_dropped_on_restore`, `changing_a_pick_triggers_a_session_write`, `a_collection_only_record_lands_on_the_session_not_the_history`, `a_note_query_restores_the_same_notes_whatever_note_is_open` (stored resolved).
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-notes settings::session editor_region` and `cargo test -p kimun-gui workspace::session` fail.
- [ ] **Step 3: Implement** and update every caller of `to_record` and `from_record` (`grep -rn "to_record\|from_record" gui tui`).
- [ ] **Step 4: Run to verify they pass:** `cargo test --workspace` (the known extraction_snapshot failure aside).

### Task 8: Docs, glossary and checks

**Files:**
- Modify: `docs/content/using-kimun/facet-view.md` (a section for collections), `docs/content/using-kimun/` Find page or the nearest page that documents Find (the new button and command), `CONTEXT.md` (the **Collection** and **Facet view** entries only as far as wording changes; no implementation detail)
- No new test files.

- [ ] **Step 1: Update the docs** to match the code: how to open the results of a query as a collection (the Find button, the palette command), what a collection shows (each note whole, then narrowed by pills), the note title in each breadcrumb row, merged pills with summed counts, the 500-note limit and the "first 500 of N" line, the 100-piece cap and Show more, Refresh (button, `r`, palette) and that the list is fixed until refreshed while the text of each note is live, what happens on rename, move and delete, restart behavior (the query runs again), and what a collection group lacks (no editor to return to, a smaller menu). Verify every sentence against the code.
- [ ] **Step 2: Run the checks** and report each honestly: `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `python3 .github/scripts/check-host-fs.py`, `bash .github/scripts/check-logic-layer.sh`, the docs build (`.github/workflows/docs.yml`), and other local gates in `.github/workflows/check.yml` (list those not run, with the reason). The bulk loader touches the vault only through `NoteVault`, so `check-host-fs.py` must pass.
- [ ] **Step 3: Write a manual check list** for the owner (no automated test covers drawing), using the example vault: open the results of `#run` as a collection from Find; read the note titles in the breadcrumb rows; pick a tag and a day; scroll through a long collection and press Show more; reveal and Show all near a note boundary; refresh after editing a note in another group; rename and delete a member; restart and see it return; try a query with no results, a query with more than 500 hits (a generated vault), and a backlinks query.
