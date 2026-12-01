# Facet view UX polish Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the facet view good for skimming a long note: each piece shows where it came from, the filter bar stays in view and says what is active, a keyboard path exists, the view is easy to find and to recognize, and empty states teach the rules.

**Architecture:** Keep the rule that logic lives in shared crates. New pure logic goes in core (`core/src/note/facet_view.rs`: breadcrumbs and gap reveal) and in the shared logic crate (`tui/src/logic/facet_bar.rs`: row order, cross-kind search, summary, empty reason). The GUI (`gui/src/workspace/facet.rs`, `facet_group.rs`, `group_header.rs`) only draws and routes events. Reuse what exists: the heading path that core already computes for search chunks, the rail icons, the kit popover, and the existing action plumbing for the palette.

**Tech Stack:** Rust, GPUI with the kit, `kimun_core::note` facets from slices 1 and 2, `kimun-notes` logic crate.

**Spec:** the UX review of the facet view (conversation of 2026-11-19), the user's answers (main job: skim and triage a long note; entry point: a menu entry plus a visible button on the note; look: the same quiet, monospace, muted look as the app), `design/adr/0061-facet-view-is-a-read-only-editor-group-content-kind.md`, and the Facet entries in `CONTEXT.md`. The code from slice 2 is in the working tree.

## Global Constraints

- Keep the app's quiet look. No gradient text, no coloured side stripes (a border-left or border-right wider than 1px), no glass effects, no new bright colours. Use `gui/src/theme.rs` colours only.
- Type scale stays as is (`text_xs` for chips, the editor font for pieces). Spacing uses the existing steps (`gap_1`, `gap_2`, `px_4`, `py_3`).
- A tap or click target is at least 24 by 24 pixels (`size_6`) for every new or changed button.
- Every icon-only button has a visible tooltip and an `aria_label`.
- Kind is never shown by colour alone: each facet row has a leading icon, the same icons as the rail (tag for tags, link for note links, the outline icon for headings; find them in the rail and in `gui/src/workspace/tags.rs`, `links.rs`).
- Wording: "piece" for what the cap counts and what each Open source belongs to, "block" only where a count of hidden blocks is shown. Do not show the word "block" in the gap row (see Task 4).
- The view stays read-only. A follow and a jump to source still open a new tab. The one-block-per-click reveal stays, with one addition: "Show all" for a gap of `GAP_SHOW_ALL_MAX = 3` blocks or fewer.
- Picks combine as today: OR within a kind, AND across kinds. The summary line and the empty message must state that rule in plain words and never contradict it.
- The pinned filter bar never takes more than 40 percent of the view height. If it needs more, it scrolls inside itself.
- Escape order: if a popover is open, Escape closes it. If not, Escape clears the picks. Escape never exits zoom (existing rule).
- Single-note view only. Collections stay in slice 3, but do not make choices that block them (breadcrumbs and the summary must work for a piece from any note).
- Package names: `kimun-gui`, `kimun-notes`, `kimun_core`. The user commits themselves, so tasks end at green tests with no commit step.
- Line numbers come from a read on 2026-11-19. Find each item by its symbol first.

## Review Focus

- A note with 400 headings (a year of dates): the filter bar stays small and the section picker stays fast and searchable (Task 2 and Task 3 tests).
- A very short group (about 10 rows high): the pinned bar must not push the pieces out of view (Task 3).
- Two sections with the same heading text on different days: the breadcrumb of each piece names the right ancestors, and a click on a crumb toggles the merged heading facet, which shows both (Task 1 and Task 4).
- Keys must not reach the hidden editor or the group keymap, and plain letters must not fire while a text field has focus (Task 6).
- A pick that leaves nothing to show (a tag and a day that never meet): the message names the combination and the user can undo it with one click (Task 8).

---

### Task 1: Breadcrumbs and gap reveal (core)

**Files:**
- Modify: `core/src/note/facet_view.rs`, `core/src/note/mod.rs` (export)
- Test: inline tests in `facet_view.rs`

**Interfaces:**
- Consumes: `NoteFacets { blocks, entries }`, `FacetEntry { facet, label, scopes, .. }`, `FacetKind::Heading` entries (a heading's scope range starts at its own block), `plan_chunks`, `reveal`.
- Produces:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crumb { pub label: String, pub facet: Facet }

// ChunkPlan gains:
pub crumbs: Vec<Crumb>,   // headings that strictly contain the chunk's first block,
                          // outermost first; the chunk's own heading is not included

pub const GAP_SHOW_ALL_MAX: usize = 3;

/// `shown` with the whole gap `gap` filled. Gap `g` lies before chunk `g`
/// (gap 0 is above the first chunk, gap `shown.len()` below the last).
/// Touching ranges merge. A gap that hides nothing, or `gap > shown.len()`,
/// changes nothing.
pub fn reveal_gap(shown: &[Range<usize>], gap: usize, block_count: usize) -> Vec<Range<usize>>
```

A heading's crumb label is the heading entry's `label`. A heading entry merged from several sections has one scope per section, so a chunk gets the crumb of the scope that contains it.

- [ ] **Step 1: Write the failing tests:** `crumbs_name_the_headings_that_contain_the_chunk` (a note with `# A`, `## A1`, a paragraph, chunk on the paragraph: crumbs `A`, `A1`), `a_chunk_that_starts_at_a_heading_does_not_list_that_heading`, `a_note_without_headings_has_no_crumbs`, `crumbs_for_repeated_heading_text_follow_each_section` (two days with `### Morning`: each piece names its own day first), `crumb_facets_are_the_heading_facets` (the crumb `facet` equals `Facet::new(Heading, label)`), `reveal_gap_fills_the_gap_above_between_and_below`, `reveal_gap_merges_touching_ranges`, `reveal_gap_ignores_an_empty_gap_and_a_bad_index`, `crlf_gives_the_same_crumbs`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun_core --lib note::facet_view` fails to compile.
- [ ] **Step 3: Implement** the `crumbs` field in `plan_chunks` and `reveal_gap`. Fix any struct literal of `ChunkPlan` elsewhere (`grep -rn "ChunkPlan" core gui tui`).
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun_core`.

### Task 2: Filter bar logic (shared crate)

**Files:**
- Modify: `tui/src/logic/facet_bar.rs`
- Test: inline tests

**Interfaces:**
- Consumes: `NoteFacets`, `Facet`, `FacetKind`, `select_blocks`, the existing `FacetBar`, `Row`, `Pill`, `more_list`, and the matcher in `tui/src/logic/text_match.rs` already used by `more_list`.
- Produces:

```rust
// Row gains:
pub collapsed: bool,   // true for the Heading row when the note has more than
                       // PILLS_PER_ROW headings; then `pills` holds only the picked ones
                       // and `more` is the number of unpicked headings

// rows(): order is now Tag, NoteLink, Heading (was Heading, Tag, NoteLink)

impl FacetBar {
    /// Fuzzy search over every kind at once, kinds in the order tag, link, heading,
    /// each kind in its `more_list` order. Empty query returns every facet.
    pub fn search(&self, facets: &NoteFacets, query: &str) -> Vec<Pill>;
    /// One phrase per kind that has picks, in the order tag, link, heading:
    /// "tagged #a or #b", "linking to x or y", "in d1 or d2". Labels come from `facets`.
    pub fn phrases(&self, facets: &NoteFacets) -> Vec<String>;
    /// "Showing text tagged #run or #garden, in 2026-07-03 · 12 pieces".
    /// Phrases joined by ", ", then " · N pieces" ("1 piece" for one). `None` without picks.
    pub fn summary(&self, facets: &NoteFacets, pieces: usize) -> Option<String>;
    /// When picks are made and nothing is shown: "No text tagged #run and in 2026-07-05."
    /// (the phrases joined by " and "). `None` when picks are empty or something is shown.
    pub fn empty_reason(&self, facets: &NoteFacets) -> Option<String>;
    /// The most recent pick.
    pub fn last_pick(&self) -> Option<&Facet>;
}
```

- [ ] **Step 1: Write the failing tests:** `rows_are_ordered_tag_link_heading`, `the_heading_row_collapses_over_the_pill_cap_and_keeps_picked_headings` (400 headings, one picked: one pill, `more == 399`, `collapsed`), `a_short_heading_row_is_not_collapsed`, `search_matches_across_kinds_in_kind_order`, `search_with_an_empty_query_returns_everything`, `phrases_use_labels_and_join_a_kind_with_or`, `summary_names_picks_and_counts_pieces` (also the singular), `summary_is_none_without_picks`, `empty_reason_is_none_when_something_shows`, `empty_reason_joins_phrases_with_and`, `last_pick_is_the_most_recent`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-notes logic::facet_bar` fails to compile.
- [ ] **Step 3: Implement** the changes. `more_list` keeps working for the collapsed heading row.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-notes`. Fix the slice 2 GUI tests that assumed the old row order (`cargo test -p kimun-gui workspace::facet`), changing only the expectations.

### Task 3: Pinned filter bar with summary and clear

**Files:**
- Modify: `gui/src/workspace/facet.rs` (new `render_bar`, move the rows out of the scroll column)
- Test: `gui/src/workspace/facet_tests.rs`

**Interfaces:**
- Consumes: Task 2's `FacetBar` methods, `Row.collapsed`, and the existing `chip`, `pill`, `toggle`, `toggle_more` helpers.
- Produces: a bar that is a fixed child above the scrolling column, with ids `FACET_BAR_ID`, `SUMMARY_ID`, `CLEAR_ID`, and `row_leader_id(kind)` (all `pub(crate)`).

Layout of the bar, top to bottom: the summary line (only when there are picks) with a `Clear` chip at its right end; then one row per kind, each starting with its icon leader (tag, link, outline). A collapsed heading row shows the picked headings as pills, then one chip `Sections N` (N = total headings) that opens the same list as the `+N more` chip (Task 5 turns that list into a popover). The bar is `flex_none`, has `max_h` of 40 percent of the view height and `overflow_y_scroll` inside itself, and a hairline bottom divider (`theme::divider`). `Clear` calls the bar's `clear` and re-plans, and emits `PicksChanged`.

- [ ] **Step 1: Write the failing tests:** `the_bar_stays_while_the_column_scrolls` (scroll the column, the bar's bounds do not move), `the_bar_never_exceeds_forty_percent_of_the_view` (a window about 10 rows high with many pills), `the_summary_line_names_the_picks_and_the_piece_count`, `clear_removes_every_pick_and_emits_picks_changed`, `no_picks_shows_no_summary_and_no_clear`, `each_row_has_a_leading_icon_for_its_kind`, `the_heading_row_collapses_to_a_sections_chip_for_a_long_note` (400 headings), `sections_chip_opens_the_heading_list`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui workspace::facet` fails.
- [ ] **Step 3: Implement.** Use `Icon::new(IconName::Tag)` and `IconName::Link`; find the outline icon in the rail definition and reuse it. Label every leader for screen readers ("Tags", "Links", "Sections").
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui workspace::facet`, then `cargo clippy -p kimun-gui --all-targets`.

### Task 4: Piece presentation: breadcrumb, no frames, calmer gaps

**Files:**
- Modify: `gui/src/workspace/facet.rs` (`render_chunk`, `render_gap`, `icon_chip`), `gui/src/workspace/facet_group.rs` only if the event wiring needs it
- Test: `gui/src/workspace/facet_tests.rs`

**Interfaces:**
- Consumes: `ChunkPlan.crumbs`, `reveal_gap`, `GAP_SHOW_ALL_MAX` (Task 1), the existing `FacetEvent::OpenSource`.
- Produces: ids `crumb_id(chunk, index)`, `show_all_id(gap)` (`pub(crate)`); `open_id(i)` stays.

Each piece loses its full border and rounded corners and is separated by spacing (`gap_3` in the column) instead. Above each piece is one slim row: the crumbs on the left as muted text joined by ` › `, each crumb clickable and toggling its heading facet (the same toggle as a pill), and on the right a text-style `Open source` button (the existing event, no more icon-only row). The row is always drawn, so the layout is stable when a piece has no crumbs.

The gap row text becomes `{n} hidden` (no word "block"), with the two arrows. Arrow buttons are `size_6` with visible tooltips ("Show the next block", "Show the block before"). When the gap is `GAP_SHOW_ALL_MAX` blocks or fewer, a third `Show all` text button calls `reveal_gap`. Reveal still resets on a change of picks or text.

- [ ] **Step 1: Write the failing tests:** `a_piece_shows_its_breadcrumb_above_it`, `a_piece_with_no_headings_still_draws_the_source_row`, `clicking_a_crumb_toggles_that_heading_facet`, `a_repeated_heading_crumb_toggles_the_merged_facet` (both sections show), `open_source_is_a_labelled_text_button_in_the_breadcrumb_row`, `pieces_have_no_border`, `the_gap_row_says_n_hidden_without_the_word_block`, `show_all_appears_for_a_gap_of_three_or_fewer_and_not_for_four`, `show_all_fills_the_gap_and_merges_the_pieces`, `gap_arrows_are_at_least_24_px`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui workspace::facet` fails.
- [ ] **Step 3: Implement.** Keep the soft-wrap sizing logic from slice 2 working: the chunk height still comes from the editor's visual row count, and the breadcrumb row is outside that height.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui`.

### Task 5: The "more" list as a popover

**Files:**
- Modify: `gui/src/workspace/facet.rs` (`render_more`, `toggle_more`, `pick_more`)
- Test: `gui/src/workspace/facet_tests.rs`

**Interfaces:**
- Consumes: Task 2's `more_list` and `search`, the kit's popover (check `gpui-component` and how `gui/src/workspace/ask.rs` or `theme.rs` use it).
- Produces: `FacetView::open_list(kind: Option<FacetKind>, window, cx)` where `None` means the cross-kind search of Task 6.

The list opens anchored to the chip that opened it (the `+N more` chip, the `Sections N` chip), floats over the content so nothing is pushed down, has the filter field focused, closes on Escape and on an outside click, and returns focus to the chip. A pick in the list toggles the facet and keeps the list open so several can be picked; Escape or an outside click closes it.

- [ ] **Step 1: Write the failing tests:** `the_list_opens_over_the_content_without_moving_it`, `escape_closes_the_list_and_returns_focus_to_the_chip`, `an_outside_click_closes_the_list`, `picking_in_the_list_toggles_and_keeps_it_open`, `the_filter_field_is_focused_when_the_list_opens`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui workspace::facet` fails.
- [ ] **Step 3: Implement.** If the kit has no popover that fits, report NEEDS_CONTEXT with what you found.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui workspace::facet`.

### Task 6: Keyboard model

**Files:**
- Modify: `gui/src/workspace/facet.rs` (key handling, tab stops), `gui/src/workspace/facet_group.rs` (key context if needed)
- Test: `gui/src/workspace/facet_tests.rs`

**Interfaces:**
- Consumes: Task 5's `open_list(None, ..)`, Task 2's `search` and `last_pick`, the key context the workspace already gives a facet group (vim off).
- Produces: key handling inside `FacetView` only, with no new global chord.

Keys, when the facet view has focus and no text field has focus: `/` opens the cross-kind search list. In the list, Up and Down move the highlight and Enter toggles the highlighted facet. `j` and `k` scroll to the next or previous piece (smooth enough, one piece per press). `Escape` clears the picks, but if a list is open it closes the list first. Pills and chips are tab stops in visual order with a visible focus ring (`theme::focus_border`), and Enter or Space on a focused pill toggles it. None of these keys reach the hidden editor or the group keymap.

- [ ] **Step 1: Write the failing tests:** `slash_opens_the_search_list_and_focuses_its_field`, `enter_in_the_list_toggles_the_highlighted_facet`, `j_and_k_move_between_pieces`, `escape_closes_the_list_first_then_clears_the_picks`, `plain_letters_do_nothing_while_a_text_field_has_focus`, `tab_reaches_every_pill_and_shows_a_focus_ring`, `enter_on_a_focused_pill_toggles_it`, `keys_do_not_reach_the_hidden_editor`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui workspace::facet` fails.
- [ ] **Step 3: Implement.** Check `key_ctx` in `gui/src/workspace.rs` to be sure the facet group does not claim these keys elsewhere, and say what you found.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui`.

### Task 7: Find it and recognize it

**Files:**
- Modify: `gui/src/workspace/group_header.rs` (button, title), `gui/src/workspace/tab_strip.rs` (tab marker), `gui/src/workspace/palette.rs`, `gui/src/keymap.rs`, `tui/src/logic/actions.rs`, `tui/src/keys/action_shortcuts.rs` and the dispatch in `gui/src/workspace.rs` (a new action)
- Test: `gui/src/workspace/facet_tests.rs`, `note_menu_tests.rs`, `gui/src/keymap/tests.rs`, `tabs_tests.rs`

**Interfaces:**
- Consumes: `Workspace::open_facet_view(group, note, picks, cx)`, `close_facet_view(group, cx)`, `render_group_header`, `menu_button`, `group_name`, the `NewTab` action as the model for the plumbing (`ActionShortcuts` variant, name tables, ordering id, group lists, default chord, dispatch, palette row and its refusal guard).
- Produces: `ActionShortcuts::ToggleFacetView` with no default chord, its palette row "Toggle facet view", a header button, and a mark on the tab and header title.

The header gets a small ghost icon button beside the `...` menu button for a group that shows a note or a facet view (not for an empty group or an attachment). Its icon is a filter icon from the kit, its tooltip says "Facet view" (note) or "Back to the editor" (facet), it shows a pressed look while the group is a facet view, and a click calls `open_facet_view` or `close_facet_view` (for a note group the picks start empty). The same toggle is the new action. The title of a facet group, in the header and in the tab strip, gets the same icon before the note title (an icon element, not a text prefix; if the tab strip can only draw text, report NEEDS_CONTEXT).

- [ ] **Step 1: Write the failing tests:** `the_header_button_opens_the_facet_view_for_a_note_group`, `the_header_button_returns_to_the_editor_from_a_facet_group`, `the_button_is_absent_for_an_empty_group_and_an_attachment`, `the_toggle_action_works_from_the_palette`, `the_action_has_no_default_chord_and_can_be_bound` (keymap tests), `a_facet_group_title_and_tab_show_the_mark`, `the_menu_entries_still_work`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui` fails.
- [ ] **Step 3: Implement** through the four plumbing places, as `NewTab` does.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui` and `cargo test -p kimun-notes`.

### Task 8: Empty states that teach

**Files:**
- Modify: `gui/src/workspace/facet.rs` (empty and hint rendering)
- Test: `gui/src/workspace/facet_tests.rs`

**Interfaces:**
- Consumes: Task 2's `empty_reason`, `last_pick`, Task 3's `Clear`.
- Produces: ids `HINT_ID`, `REMOVE_LAST_ID`.

When picks are made and nothing shows, the message is `empty_reason` (for example "No text tagged #run and in 2026-07-05.") followed by one text button, `Remove last pick` (`Clear` is already in the pinned bar, which draws its Clear line whenever picks exist). For a note with no content at all the message stays "This note is empty." When there are no picks and the note has at least one facet, a one-line hint sits under the bar: "Pick a tag, link or section to narrow this note." The hint disappears after the first pick made in this view and is not shown again for that view (not saved to the session).

- [ ] **Step 1: Write the failing tests:** `an_empty_result_names_the_combination`, `remove_last_pick_undoes_only_the_latest_pick`, `the_hint_shows_with_no_picks_and_some_facets`, `the_hint_goes_after_the_first_pick_and_stays_gone`, `a_note_with_no_facets_shows_no_hint`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui workspace::facet` fails.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui workspace::facet`.

### Task 9: Docs, glossary and checks

**Files:**
- Modify: `docs/content/using-kimun/facet-view.md`, `docs/content/using-kimun/desktop-app.md` (the header button and the new palette action), `CONTEXT.md` (Facet view entry only if wording changes; add **Breadcrumb** only if it is a term the user sees)
- No new test files.

- [ ] **Step 1: Update the docs** to match what the code does after Tasks 1 to 8: the pinned bar and its summary, Clear, the section picker, the keys (`/`, `j`, `k`, Escape, Tab, Enter), the header button and the palette action, the breadcrumb, "Show all" for small gaps, and the empty messages. Verify every claim against the code. Keep the page's word rules ("piece", "block").
- [ ] **Step 2: Run the checks** and report each result honestly: `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `python3 .github/scripts/check-host-fs.py`, `bash .github/scripts/check-logic-layer.sh`, the docs build (`.github/workflows/docs.yml`), and any other gate in `.github/workflows/check.yml` that runs locally. List gates not run with the reason.
- [ ] **Step 3: Write a manual check list** for the owner (no automated test covers drawing), using `example/personal/journal/2026-07-summer-log.md` or the moved copy: pick `#run` and read the breadcrumbs, scroll and confirm the bar stays, pick a day and see the summary, make a tag and a day that never meet and read the message, press `/` and pick by keyboard, press Escape twice, open and leave the view from the header button, check the tab mark in a split, narrow the window, and make the window about 10 rows high.
