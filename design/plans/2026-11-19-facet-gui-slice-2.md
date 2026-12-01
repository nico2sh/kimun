# Facet view for one note (slice 2) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In the GUI, an editor group can show a read-only facet view of one note: a pill bar, the blocks that the picked facets own, one-block reveal between hidden gaps, click-to-toggle on tags and links, live update on save, and restore after restart.

**Architecture:** Pure logic goes in shared crates and is tested without a window: chunk planning and reveal in core (`core/src/note/facet_view.rs`), the pill bar model in the shared logic crate (`tui/src/logic/facet_bar.rs`, imported by the GUI as `kimun_notes::logic`), and the session record in `tui/src/settings/session.rs`. The GUI draws each visible block range with the existing editor stack, as one read-only `EditorView` per range, with plain divs for pills and gap separators. A group gets a `facet: Option<Entity<FacetView>>` beside its `attachment` field, so a new content kind touches the same match sites that the attachment view already touches.

**Tech Stack:** Rust, GPUI with the kit, the facet core from slice 1 (`kimun_core::note::{note_facets, select_blocks, Facet, FacetKind, NoteFacets, NoteBlock}`), `kimun_notes::logic`.

**Spec:** `design/adr/0061-facet-view-is-a-read-only-editor-group-content-kind.md`, the Facet entries in `CONTEXT.md`, and `design/plans/2026-11-19-facet-core-slice-1.md` (built on branch `facet-core-slice-1`).

## Global Constraints

- Read-only. No typing in a facet view. Each chunk has a jump to source.
- A follow (primary+click on a link or tag) and a jump to source open a new tab, through `Workspace::open_note_in_new_tab`. Every other open keeps the plain-open rule.
- A plain click on an inline tag, note link or heading toggles its facet. Primary+click follows, as in the editor.
- Hidden blocks are revealed one block per click, never across a note boundary (single note in this slice).
- Pill bar: one row per kind (headings, tags, note links). Tags and links sort by count, highest first. Headings keep document order. Picked pills come first in their row. A row shows at most `PILLS_PER_ROW = 12` pills, then a "+N more" pill that opens the full list with a fuzzy search.
- No facet picked shows the whole document.
- Content is live: re-derive when the source note is saved or reloaded from disk. A picked facet that no longer exists drops out. Revealed blocks reset when the content or the picks change.
- A saved tab stores the source note path and the picked facets, never content. A note that is gone leaves an empty group, as for notes today.
- A facet view of a note that is also open in an editor group is allowed. The one-copy rule for notes does not apply to facet groups.
- No filesystem access in the GUI beyond what the workspace already does. Vault content work stays in core.
- Chords are free to choose (the GUI has no users yet), but this slice adds a menu entry only, no chord.
- The user commits themselves. Tasks end at green tests, with no commit step.
- Line numbers below come from a read of the code on 2026-11-19. Find each item by its symbol name first.

## Review Focus

- A note with hundreds of separate matches gives hundreds of ranges, and the view stays responsive because it draws at most `MAX_RANGES = 100` and offers "Show more" (Task 2 and Task 4 tests).
- The source note is saved while facets are picked and the picked facet vanishes: the view shows the whole document, with no stale pill (Task 6).
- The source note is renamed, moved or deleted while its facet view is open: the group follows the rename, and a delete gives an empty group (Task 6).
- Restore after restart with the note gone, or with a picked facet gone (Task 3 and Task 7).
- Primary+click on a relative link inside a chunk resolves from the source note, not from the active group's note (Task 5).

---

### Task 1: Chunk planning and reveal (core)

**Files:**
- Create: `core/src/note/facet_view.rs`
- Modify: `core/src/note/mod.rs` (`pub(crate) mod facet_view;` and `pub use facet_view::{plan_chunks, reveal, Reveal, ChunkPlan, MAX_RANGES};`)
- Test: inline `#[cfg(test)] mod tests`

**Interfaces:**
- Consumes: `NoteFacets { blocks: Vec<NoteBlock>, .. }`, `NoteBlock { range, lead, .. }`, and the `Vec<Range<usize>>` that `select_blocks` returns.
- Produces:

```rust
pub const MAX_RANGES: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkPlan {
    /// Block indexes this chunk draws.
    pub blocks: Range<usize>,
    /// Source text of the chunk: the blocks' bytes from the first block's start
    /// to the last block's end. A table row's `lead` (header and delimiter rows)
    /// is put in front when the first block has one and the range does not
    /// start at the table's first row.
    pub text: String,
    /// Blocks hidden between this chunk and the one before it (or the note start).
    pub hidden_above: usize,
    /// Blocks hidden between this chunk and the next (or the note end).
    pub hidden_below: usize,
}

/// Chunks for `shown` (ascending, non-overlapping). At most `MAX_RANGES`
/// chunks; the second value counts the ranges left out.
pub fn plan_chunks(facets: &NoteFacets, text: &str, shown: &[Range<usize>])
    -> (Vec<ChunkPlan>, usize)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reveal { Above, Below }

/// `shown` with the one block next to chunk `chunk` revealed in `dir`.
/// Ranges that now touch merge. `block_count` bounds the result.
pub fn reveal(shown: &[Range<usize>], chunk: usize, dir: Reveal, block_count: usize)
    -> Vec<Range<usize>>
```

- [ ] **Step 1: Write the failing tests:**
  - `a_chunk_is_the_source_text_of_its_blocks` (three paragraphs, middle one shown).
  - `hidden_counts_are_the_gaps` (blocks 2..3 and 6..7 of 9: chunk 0 has above 2, below 3, chunk 1 has above 3, below 2).
  - `a_table_row_chunk_carries_the_header` (a row that is not the first body row gets the lead text in front, so the text starts with the header row).
  - `no_picks_whole_document_is_one_chunk` (shown `[0..n]` gives one chunk with zero hidden).
  - `more_than_max_ranges_are_cut_and_counted` (150 separate ranges give 100 chunks and 50 left out).
  - `reveal_above_and_below_extend_by_one_block`.
  - `reveal_merges_ranges_that_touch` (gap of one block closes into one range).
  - `reveal_stops_at_the_note_edges` (Above at block 0 and Below at the last block change nothing).
  - `crlf_text_gives_the_same_chunk_boundaries`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun_core --lib note::facet_view` fails to compile.
- [ ] **Step 3: Implement `plan_chunks` and `reveal`** in `facet_view.rs`. `reveal` works on block indexes only.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun_core --lib note::facet_view`, then `cargo test -p kimun_core`.

### Task 2: The pill bar model (shared logic)

**Files:**
- Create: `tui/src/logic/facet_bar.rs`
- Modify: `tui/src/logic/mod.rs` (add the module)
- Test: inline tests. Read `tui/src/logic/text_match.rs` first and reuse its matcher for the fuzzy search. Do not write a second matcher.

**Interfaces:**
- Consumes: `kimun_core::note::{Facet, FacetKind, FacetEntry, NoteFacets, select_blocks}`.
- Produces:

```rust
pub const PILLS_PER_ROW: usize = 12;

pub struct Pill { pub facet: Facet, pub label: String, pub count: usize, pub picked: bool }

pub struct Row { pub kind: FacetKind, pub pills: Vec<Pill>, pub more: usize }

#[derive(Debug, Clone, Default)]
pub struct FacetBar { /* picks: Vec<Facet>, open_more: Option<FacetKind>, query: String */ }

impl FacetBar {
    pub fn picks(&self) -> &[Facet];
    pub fn set_picks(&mut self, picks: Vec<Facet>);
    pub fn toggle(&mut self, facet: Facet);            // pick or unpick
    pub fn clear(&mut self);
    /// Drop picks the note no longer holds. Returns true if any dropped.
    pub fn prune(&mut self, facets: &NoteFacets) -> bool;
    /// One row per kind that has entries, in the order heading, tag, note link.
    pub fn rows(&self, facets: &NoteFacets) -> Vec<Row>;
    /// The full list of one kind for the "+N more" popover, fuzzy-filtered by `query`.
    pub fn more_list(&self, facets: &NoteFacets, kind: FacetKind, query: &str) -> Vec<Pill>;
}
```

Order inside a row: picked pills first, then headings in document order, tags and links by count (highest first, ties by label). `more` is the total minus the pills shown.

- [ ] **Step 1: Write the failing tests:** `rows_are_per_kind_and_skip_empty_kinds`, `tags_sort_by_count_headings_keep_document_order`, `picked_pills_come_first_and_always_show`, `a_row_caps_at_pills_per_row_and_counts_the_rest`, `toggle_picks_then_unpicks`, `prune_drops_picks_the_note_lost`, `more_list_is_fuzzy_filtered_and_complete` (a 30-tag note; query `ide` finds `idea` and `idle`).
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun_notes logic::facet_bar` fails to compile.
- [ ] **Step 3: Implement `FacetBar`** as pure state over `NoteFacets`.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun_notes logic::facet_bar`.

### Task 3: The session record

**Files:**
- Modify: `tui/src/settings/session.rs` (`GroupTreeRecord::Leaf`), `tui/src/logic/editor_region/mod.rs` (`to_record`, `from_record`, the one-copy rule)
- Test: the inline tests of both files

**Interfaces:**
- Consumes: the existing `GroupTreeRecord::Leaf { note }` and `EditorRegion::{to_record, from_record}`.
- Produces: a leaf field `#[serde(default, skip_serializing_if = "Option::is_none")] facets: Option<Vec<FacetPick>>` where `FacetPick { kind: String, key: String }` (`kind` is `"heading" | "tag" | "link"`). A leaf with `facets: Some(..)` and `note: Some(path)` is a facet view of that note. `SESSION_VERSION` stays 1, because an older build reads the leaf as a plain note.

`to_record` takes a closure per group, which now returns the note and the optional picks. `from_record` keeps its `exists` check, and a facet leaf of a gone note is dropped like any note leaf. The duplicate-note rule ignores facet leaves, so a facet view and an editor group can both hold the same note.

- [ ] **Step 1: Write the failing tests:** `a_facet_leaf_round_trips`, `an_old_file_without_facets_still_loads`, `a_facet_leaf_of_a_gone_note_is_dropped`, `a_facet_and_an_editor_group_may_hold_the_same_note`, `two_editor_groups_still_cannot_hold_the_same_note`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun_notes settings::session editor_region` fails.
- [ ] **Step 3: Implement the field, the closure change and the dedupe rule.** Update every caller of `to_record` (find them with `grep -rn to_record gui tui`).
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun_notes`.

### Task 4: A read-only editor surface

**Files:**
- Modify: `gui/src/editor_view.rs` (new flag and event), `gui/src/editor_element.rs` only if the caret must be hidden
- Test: `gui/src/ui_tests.rs`, in its existing style (`open_with`, the `TestInput` helpers)

**Interfaces:**
- Consumes: `EditorView::new(text, vim, cx)`, the `input_blocked` field, `pointer_down`, `follow_at_caret`, `Editor::follow_target_at_cursor() -> Option<FollowTarget>`.
- Produces:

```rust
impl EditorView {
    /// An editor over `text` that takes no input and no focus ring: a press
    /// places the caret on the text, then emits `EditorEvent::ReadOnlyPress`
    /// instead of following.
    pub fn new_read_only(text: &str, cx: &mut Context<Self>) -> Self;
    pub fn set_text_read_only(&mut self, text: &str, cx: &mut Context<Self>);
}

// added to EditorEvent:
ReadOnlyPress { target: Option<FollowTarget>, line: String, primary: bool }
```

`line` is the text of the logical line under the caret, so the facet view can tell a heading line (`heading_display_text`). `primary` is true for the primary modifier. The read-only editor never starts a selection drag that edits, and never opens the note menu on right-click (it emits nothing).

- [ ] **Step 1: Write the failing tests:** `a_read_only_editor_ignores_typing`, `a_plain_press_on_a_tag_emits_a_press_with_the_label_target`, `a_primary_press_emits_primary_true_and_does_not_send_follow` (nothing on the app channel), `a_press_on_a_heading_line_carries_that_line`, `a_right_press_emits_nothing`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun_gui ui_tests::read_only` fails to compile.
- [ ] **Step 3: Implement** the flag (reuse `input_blocked` for keys) and the pointer branch. Keep every other path of `pointer_down` unchanged.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun_gui ui_tests`.

### Task 5: The facet view entity

**Files:**
- Create: `gui/src/workspace/facet.rs` (the entity and its pure helpers), `gui/src/workspace/facet_tests.rs`
- Modify: `gui/src/workspace.rs` (`mod facet;`, `mod facet_tests;`, alphabetical, near the module list)

**Interfaces:**
- Consumes: Tasks 1, 2 and 4; `chrome::stop_press`; the `sort_chip` pattern in `gui/src/workspace/sort.rs` for a pill; theme colours from `gui/src/theme.rs` (`tag`, `accent`, `muted`, `divider`, `hover_background`, `selected_background`).
- Produces:

```rust
pub enum FacetEvent {
    /// Jump to the source note, at the chunk's first source line.
    OpenSource { line: usize },
    /// Primary+click on a link or tag.
    Follow(FollowTarget),
    /// The picks changed; the workspace saves the session.
    PicksChanged,
}
impl EventEmitter<FacetEvent> for FacetView {}

pub struct FacetView { /* source: VaultPath, text, facets, bar: FacetBar, shown, chunks: Vec<Entity<EditorView>>, more_popover state */ }

impl FacetView {
    pub fn new(source: VaultPath, text: String, picks: Vec<Facet>, cx: &mut Context<Self>) -> Self;
    pub fn source(&self) -> &VaultPath;
    pub fn picks(&self) -> &[Facet];
    /// New content: re-derive, prune picks, reset reveals.
    pub fn set_text(&mut self, text: String, cx: &mut Context<Self>);
    pub fn set_source(&mut self, source: VaultPath);   // after a rename or move
}
```

Behavior: the view re-plans on any change of picks or text. A plain `ReadOnlyPress` toggles a facet: a `FollowTarget::Label(name)` toggles `Facet::new(Tag, name)`, a `FollowTarget::Link` that `NoteTarget` reads as a note link toggles `Facet::new(NoteLink, clean name)`, a heading line (`scan::heading_display_text(line)`) toggles `Facet::new(Heading, text)`. A toggle of a facet the note does not hold does nothing. A primary press emits `FacetEvent::Follow`. Each chunk has a small "open source" button, and each gap has an "up" and a "down" button (hidden when its count is 0) that call `reveal`. After `MAX_RANGES` chunks the view shows "Show N more", which doubles the cap for this session of the view.

- [ ] **Step 1: Write the failing tests** in `facet_tests.rs`, headless like `attachment_tests.rs` (a view inside a test window):
  - `no_picks_draws_one_chunk_with_the_whole_note`.
  - `picking_a_tag_pill_narrows_to_its_blocks`.
  - `clicking_an_inline_tag_in_a_chunk_toggles_its_pill`.
  - `clicking_a_heading_line_toggles_the_heading_facet`.
  - `reveal_down_adds_one_block_and_a_second_click_closes_the_gap`.
  - `set_text_prunes_a_vanished_pick_and_shows_the_whole_note`.
  - `a_primary_press_emits_follow_and_leaves_picks_alone`.
  - `three_hundred_matches_draw_one_hundred_chunks_and_show_more`.
  - `plus_n_more_opens_a_fuzzy_list_and_picking_from_it_toggles`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun_gui workspace::facet` fails to compile.
- [ ] **Step 3: Implement `FacetView`.** Render order: pill rows, then chunks separated by gap rows, then the "Show more" row. Pills and gap buttons are plain divs with `.on_click` and `Role::Button`, in the style of `sort_chip`. Add `.test_support()` ids so the tests click them.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun_gui workspace::facet`.

### Task 6: A group shows a facet view

**Files:**
- Modify: `gui/src/workspace/group.rs` (`GroupState` field, `new_group_state`), `gui/src/workspace.rs` (`render_group_document`, `group_editor_shown`, `handle_for`, `key_ctx`, `on_app_message` for the save hook), `gui/src/workspace/note.rs` (`locate_note` ignores facet groups, `autosave_completed` hook, `empty_group`, `release_note_in`), `gui/src/workspace/tab_strip.rs` (`group_name`), `gui/src/workspace/follow.rs` (`follow_link_from`, `follow_to`), `gui/src/workspace/file_ops.rs` and `workspace.rs` file-op dispatch (rename, move, delete), `gui/src/workspace/note_menu.rs` (the entry), `gui/src/workspace/status_row.rs` only if the footer must show the facet state
- Test: `gui/src/workspace/facet_tests.rs` (workspace level, with the helpers in `start_tests.rs`: `runtime`, `drive`, `open_started`, `test_vault`)

**Interfaces:**
- Consumes: `FacetView`, `FacetEvent` (Task 5); `Workspace::open_note_in_new_tab(path, cx)`; the attachment view as the model for every site.
- Produces:

```rust
impl Workspace {
    /// Show a facet view of `note` in `group`, replacing what the group shows.
    pub fn open_facet_view(&mut self, group: GroupId, note: VaultPath, picks: Vec<Facet>, cx: &mut Context<Self>);
    /// Back to the editor on the same note.
    pub fn close_facet_view(&mut self, group: GroupId, cx: &mut Context<Self>);
}
```

Rules to implement:
- `GroupState.facet: Option<Entity<FacetView>>` and its event subscription, set by `open_facet_view` after `release_note_in(group)`. A group with a facet view counts as non-empty, and `notes.note` is `None` for it, so autosave and the editor never see it.
- `locate_note` and the one-copy guard skip facet groups.
- Menu: a `MenuItem::FacetView` ("Facet view") in the note actions group, shown when the group has a note and no facet view. A `MenuItem::EditNote` ("Edit note") shows instead when the group is a facet view. Pick unused menu letters (read `MenuItem::letter`). Update `label`, `letter`, `action`, `menu_item_element_id`, `menu_items` and the `match` in `run_note_menu_pick`. In a facet group, hide the note file operations (Rename, Move, Delete need a note host), and keep the layout items.
- Follow: split `follow_link` into `follow_link_from(from: &VaultPath, target, kind, cx)`, where `follow_link` passes the active note. `FacetEvent::Follow(Link)` calls `follow_link_from(source, ..)`. A `Label` target runs `follow_label`. Any open that starts from a facet group goes through `open_note_in_new_tab` (add a `new_tab: bool` parameter to `follow_to`, or a facet-aware wrapper).
- `FacetEvent::OpenSource { line }` calls `open_note_in_new_tab(source)`. Use the existing open-at-line mechanism if one exists (search for how a search result opens at a line). If none exists, open the note and leave the line out, and record that as a ledger ruling.
- Live update: in `autosave_completed` (and `AppMessage::NoteReloadFromDisk`), for every facet group whose source equals the saved path, read the note text and call `FacetView::set_text`. The text comes from the vault's note load already used by `open_note_in`. Do not read the filesystem directly in the GUI.
- File ops: add a `facet_file_op(&op, cx)` beside `attachment_file_op`. A rename or move calls `set_source` with the path from `kimun_notes::logic::file_ops::relocated`. A delete of the source empties the group (`empty_group`).
- Tab and group titles: `group_name` returns the source note's title for a facet group. Do not add a prefix.

- [ ] **Step 1: Write the failing tests:**
  - `open_facet_view_replaces_the_group_content_and_keeps_states_in_step` (use `assert_states_in_step`).
  - `a_facet_view_may_show_a_note_that_an_editor_group_also_holds`.
  - `the_menu_offers_facet_view_for_a_note_and_edit_note_for_a_facet_group`.
  - `edit_note_returns_the_group_to_the_editor_on_the_same_note`.
  - `saving_the_source_in_another_group_updates_the_facet_view`.
  - `a_vanished_pick_after_a_save_shows_the_whole_note`.
  - `renaming_the_source_retargets_the_facet_view`.
  - `deleting_the_source_empties_the_group`.
  - `a_follow_from_a_facet_view_opens_a_new_tab_and_resolves_relative_to_the_source` (two notes in different folders, a relative link in the source).
  - `open_source_opens_the_note_in_a_new_tab`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun_gui workspace::facet` fails.
- [ ] **Step 3: Implement the sites** in the order listed, one at a time. After each site, run `cargo check -p kimun_gui`.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun_gui`.

### Task 7: Persistence and restore

**Files:**
- Modify: `gui/src/workspace/session.rs` (`Seen`, `seen_now`, `seen_unchanged`, `session_record`, `land_on_record`), `gui/src/startup.rs` (`record_notes`, `session_restore` if it matches `Leaf { note }`)
- Test: `gui/src/workspace/session_tests.rs`

**Interfaces:**
- Consumes: Task 3's record, `Workspace::open_facet_view`.
- Produces: a facet group's source and picks in the saved session, and a restore that reopens each facet group after the notes.

- [ ] **Step 1: Write the failing tests:** `a_facet_view_and_its_picks_survive_a_restart`, `changing_a_pick_triggers_a_session_write`, `a_gone_source_restores_as_an_empty_group_with_the_gone_flash`, `a_pick_the_note_lost_is_dropped_on_restore`, `an_editor_group_and_a_facet_group_of_one_note_both_restore`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun_gui workspace::session` fails.
- [ ] **Step 3: Implement.** The `to_record` closure returns the facet picks from `GroupState.facet`. `Seen` compares the picks. `land_on_record` calls `open_facet_view` for each facet leaf after its notes are open. `FacetView::set_text` prunes picks when the text arrives, so a lost facet drops on restore.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun_gui` and `cargo test --workspace`.

### Task 8: Checks, docs and glossary

**Files:**
- Modify: `CONTEXT.md` (the Editor group entry now says a group holds a note, an attachment view, or a facet view; add **Pill bar**, **Reveal** if they became terms), `docs/` (one end-user page, in the existing docs style: what a facet view is, how to open it, the click rules, the limits: read-only, one note, 100 ranges)
- No new test files.

- [ ] **Step 1: Update `CONTEXT.md`** and the user docs. Keep `CONTEXT.md` free of implementation detail.
- [ ] **Step 2: Run `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`.** Expected: no new warnings, all green. Also run `.github/scripts/check-host-fs.py` as CI does.
- [ ] **Step 3: Run the project's CI gate set** (the workflows under `.github/workflows/` and the memory note on gates), including the docs gate and the bench-profile build. Report any gate you could not run.
- [ ] **Step 4: Manual check list for the user** (no automated test can cover drawing): open a long journal note, pick a heading and a tag, reveal a gap, click an inline tag, primary+click a note link, save the note from another group and watch the view update, restart and see the view return.
