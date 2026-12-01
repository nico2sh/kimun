# Facet view design polish (slice 4) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the facet view quieter and easier to read: one calm filter line instead of wrapping rows, one dateline per note in a collection, and text in a piece that behaves like text (it can be selected) while filtering stays on the pills, the list and the breadcrumb buttons.

**Architecture:** Pure logic stays in shared crates (`tui/src/logic/facet_bar.rs`: the ranked line, the grouped list and a width-fitting function). The GUI (`gui/src/workspace/facet*.rs`) measures pill widths, draws the line, draws the dateline, and changes what a press in a piece does. No core change.

**Tech Stack:** Rust, GPUI with the kit, the facet code from slices 1 to 3 and the UX polish (all uncommitted in the working tree).

**Spec:** the design review of 2026-11-19 and 2026-11-20 and the visual options file `facet-design-options.html` (chosen: Option B for the pills, Option D for the note boundaries), `design/adr/0061-facet-view-is-a-read-only-editor-group-content-kind.md`, and the Facet and Collection entries in `CONTEXT.md`.

## Global Constraints

- Quiet look: Catppuccin-style theme colours from `gui/src/theme.rs` only. No gradient text, no coloured side stripes (border-left or border-right wider than 1px), no fills or boxes around a note, no new bright colours. Notes in a collection share one surface.
- 24 px minimum for every button, a tooltip and an aria label on every icon-only button (existing rules).
- Wording: "piece", "note", "block" only for hidden counts.
- **The filter line (Option B).** The bar is ONE line, whatever the note holds. Order of pills: picked pills first (in pick order, each with a small remove mark), then unpicked tags and links ranked by count, highest first, ties by label. Headings never appear inline unless picked. The kind is shown by its syntax: a tag reads `#name`, a link reads `[[name]]` (lowercase clean name, as the core gives it), a picked heading reads its text with the outline icon in front. No leader icons, no per-kind rows. At the right end of the line: the `+N` chip (N = facets not shown inline; it opens the list), the `Sections N` chip (headings menu, unchanged), nothing else. The separate search button goes away: `/` and the `+N` chip open the same cross-kind list (filter field focused, grouped by kind: Tags, then Links; headings stay in the Sections menu). Picked pills are always shown; if they do not fit the line, the line clips and the summary line still names every pick.
- How many pills fit is decided by measured widths (`fit_count`): the line never wraps and never shows a half pill; the `+N` chip reserves its own width.
- **The dateline (Option D).** In a collection, each note starts with one row, the dateline: the note title (bright, semibold), a one-pixel hairline (`theme::divider`) that fills the rest of the line, and a muted meta text on the right (the note's folder and its piece count, for example `journal · 2 pieces`). Space above every dateline except the first (`gap` of 24 px). No fill, no box. The note title is removed from every piece's breadcrumb row; breadcrumbs now show only the headings inside the note, and the row keeps `Open source` at the right. The dateline sits ABOVE that note's first gap row (so the first gap's hidden count belongs visibly to its own note), and the previous note's last gap row sits above it. A single-note view has no dateline and is unchanged. The dateline is plain text: not a tab stop, not clickable.
- **Clicks in a piece.** A click in a piece never changes the filter, with or without a modifier. Plain click, drag and double-click behave as in read-only text: a caret and a selection that can be copied. Primary+click (Ctrl, or Cmd on macOS) on a link or tag still follows it, unchanged (it does not filter, and it matches the editor). There is no Alt+click and no other inline way to toggle a facet. Filtering happens only on the pills, in the `+N` and Sections lists, and on the breadcrumb buttons. The mouse cursor over an inline tag or link is the text cursor; it becomes the pointing hand only while the primary modifier is held. The first-use hint stays "Pick a tag, link or section to narrow this note."
- Everything else from the earlier plans holds: read-only, a follow and a jump to source open a new tab, `/` focuses the list, keys never leak, the pinned bar is capped at 40 percent of the view, the lone-pane corner padding for the buttons stays.
- Package names: `kimun-gui`, `kimun-notes`, `kimun_core`. The user commits themselves, so tasks end at green tests with no commit step. Every task must also pass `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` before it reports.
- Known and unrelated: `core/tests/extraction_snapshot` fails because the sample note `example/personal/2026-07-summer-log.md` is in the scanned corpus. Ignore it and say so.
- Put new tests in `gui/src/workspace/collection_tests.rs` and `facet_tests.rs` as fits; both are large, so a new `gui/src/workspace/facet_line_tests.rs` is fine for the filter line.

## Review Focus

- A note with 400 headings and 60 tags: the line stays one line; the `+N` list and the Sections menu stay fast and searchable.
- A narrow pane (about 40 columns) and a very short group: the line never wraps, never shows a half pill, picked pills stay visible, the corner padding still clears the lone-pane buttons.
- A collection of one note, of many notes, and where one note has pieces far apart: the dateline marks every start, the last gap marks every end, the first gap is under its own dateline.
- Selecting text across a tag in a piece and copying it works; double-click selects a word; Ctrl/Cmd+click follows; no click or gesture in a piece changes the filter.
- Existing keyboard behavior (`/`, `j`, `k`, Escape, Tab, Enter on pills) still works with the new line.

---

### Task 1: The ranked line and the width fit (shared crate)

**Files:**
- Modify: `tui/src/logic/facet_bar.rs`
- Test: inline tests

**Interfaces:**
- Consumes: `NoteFacets`, `FacetEntry`, `Facet`, `FacetKind`, the existing `Pill`, `FacetBar::{picks, search, more_list, summary, phrases, empty_reason, last_pick, prune, toggle, clear}`.
- Produces:

```rust
pub struct BarLine {
    /// Picked pills first (pick order), then unpicked tags and links by count (desc), ties by label.
    /// A picked heading is included as a picked pill. Unpicked headings never appear here.
    pub pills: Vec<Pill>,
    /// Total headings in the note (the `Sections N` chip).
    pub sections: usize,
}
impl FacetBar {
    pub fn line(&self, facets: &NoteFacets) -> BarLine;
    /// For the list: unpicked tags then unpicked links (each in the `line` order), filtered by the
    /// same fuzzy match as `search`; headings are excluded. Empty groups are left out.
    pub fn grouped(&self, facets: &NoteFacets, query: &str) -> Vec<(FacetKind, Vec<Pill>)>;
}

/// The number of pills that fit one line. `widths` are the pills' widths in order, `gap` the space
/// between items, `available` the room for pills plus the `+N` chip, `more_width` the width of the
/// `+N` chip. Returns the largest n such that the first n pills (with gaps) fit, leaving room for the
/// `+N` chip when n < widths.len(). Never returns less than `keep` (the picked pills).
pub fn fit_count(widths: &[f32], gap: f32, available: f32, more_width: f32, keep: usize) -> usize
```

The old `rows`, `Row` and the per-kind collapse logic are removed (the GUI no longer uses them); update every caller in the same task so the workspace compiles, with the GUI drawing the old way until Task 2 (a temporary adapter that builds the old rows from `line` is not allowed: update the GUI call sites to the new API with a minimal one-line rendering, and Task 2 refines it).

- [ ] **Step 1: Write the failing tests:** `line_puts_picked_first_in_pick_order`, `line_ranks_unpicked_tags_and_links_together_by_count`, `line_breaks_ties_by_label`, `an_unpicked_heading_is_never_inline_and_a_picked_one_is`, `sections_counts_every_heading`, `grouped_lists_tags_then_links_and_leaves_headings_out`, `grouped_filters_with_the_fuzzy_match`, `grouped_leaves_out_an_empty_group`, `fit_count_fits_what_it_can_and_reserves_the_more_chip`, `fit_count_returns_all_when_everything_fits_without_the_more_chip`, `fit_count_never_goes_below_keep`, `fit_count_of_nothing_is_zero`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-notes logic::facet_bar` fails to compile.
- [ ] **Step 3: Implement** reusing the existing ordering helper and `search`; do not copy the matcher.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-notes`, then `cargo check --workspace --all-targets`.

### Task 2: One filter line in the bar (GUI)

**Files:**
- Modify: `gui/src/workspace/facet.rs`, `facet_ui.rs`, `facet_list.rs`, `facet/keys.rs`
- Test: `gui/src/workspace/facet_line_tests.rs` (new) and the existing facet tests that assume rows, leaders or the search button (update only what the new line requires and list them)

**Interfaces:**
- Consumes: Task 1's `line`, `grouped`, `fit_count`; the existing `pill`, `chip`, popover list (`open_list`), keyboard stops.
- Produces: ids `LINE_ID`, `MORE_ID` (the `+N` chip), and the existing `SECTIONS_ID`, `SUMMARY_ID`, `CLEAR_ID`, `pill_id(facet)`.

Draw the bar as: the summary line with `Clear` exactly as today (only with picks), then the single filter line: a clipped container with the fitted pills, then the `+N` chip (only when some facets are not shown inline; tooltip "More facets (/)", opens the list), then the `Sections N` chip (only when the note has headings). The leader icons, the per-kind rows and the search icon button are removed; the corner padding stays. Link pills display `[[name]]`, tag pills `#name`, a picked heading pill its text with the outline icon in front (reuse the rail icon the leaders used). Picked pills carry the small remove mark. Measure each pill's width with the same text system the pill draws with (a pill's width = text + count + padding + border) once per frame (cache by label), call `fit_count` with the line's measured available width, and show that many pills. The list (`+N` and `/`) shows `grouped(..)` under two small muted group labels "Tags" and "Links", filter field first, as the search list does today. Keep the keyboard model: pills, `+N`, `Sections N`, `Clear` are tab stops in visual order; `/` opens the list and focuses its filter; focus returns to the `+N` chip on close (or to the view when the chip is hidden). The width of the line must not change the width of the piece column.

- [ ] **Step 1: Write the failing tests:** `the_bar_is_one_line_with_many_facets` (a note with 60 tags and 20 links: the line's height is one pill row and nothing wraps), `picked_pills_come_first_and_always_show`, `the_more_chip_counts_the_facets_not_shown`, `the_more_chip_is_absent_when_everything_fits`, `link_pills_read_as_wikilinks_and_tag_pills_as_hashtags`, `a_picked_heading_shows_as_a_pill_with_the_outline_icon`, `the_list_groups_tags_then_links_and_filters`, `slash_opens_the_same_list_as_the_more_chip`, `the_line_clips_instead_of_wrapping_in_a_narrow_pane` (narrow window, no half pill drawn: every drawn pill's right edge is inside the line), `no_leaders_rows_or_search_button_remain`, `tab_order_follows_the_line`, `the_line_does_not_change_the_piece_column_width`, `the_corner_padding_still_clears_the_lone_pane_buttons`, `sections_chip_still_opens_the_heading_list`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui workspace::facet` fails.
- [ ] **Step 3: Implement.** If measuring in GPUI needs the window text system, do it in the render of the bar and cache widths; report how.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui`, clippy, fmt and the doc gate.

### Task 3: A dateline per note (GUI)

**Files:**
- Modify: `gui/src/workspace/facet.rs`, `facet/collection.rs`, `facet/members.rs`, `facet_ui.rs`
- Test: `gui/src/workspace/collection_tests.rs`

**Interfaces:**
- Consumes: the member model and flat addressing (`ChunkRef`, `GapRef`) of slice 3, `Member.title`, `Member.path`.
- Produces: id `dateline_id(member)` and `pub(crate)` helpers for the meta text.

In a collection (never in a single-note view), draw a dateline above the first gap row (or the first piece, when it has no first gap) of every member that has at least one drawn piece. The dateline is a row: the title (`theme::bright`, semibold, 13 px), a flexible one-pixel hairline in `theme::divider`, and a muted meta text on the right: the note's folder (the parent path of `Member.path` through the existing `VaultPath` API, never string-splitting on `/`; the vault root shows nothing) joined by " · " with the count of that note's drawn pieces ("1 piece", "2 pieces"). Spacing: 24 px above every dateline except the very first row of the column. Remove the note title segment from the breadcrumb row of every piece in a collection (`note_title_id` and its test go away or become a negative assertion); the breadcrumb row keeps the heading crumbs and `Open source`. A piece with no crumbs still draws the row (so `Open source` stays). The dateline is plain: no click, no hover, not a tab stop, `Role::Heading` is fine for screen readers with the title as label.

- [ ] **Step 1: Write the failing tests:** `every_note_starts_with_a_dateline_and_the_first_has_no_extra_space`, `the_dateline_sits_above_its_notes_first_gap`, `the_previous_notes_last_gap_sits_above_the_next_dateline`, `the_dateline_shows_folder_and_piece_count` (singular and plural, root folder shows only the count), `the_dateline_has_a_hairline_that_fills_the_line`, `breadcrumbs_no_longer_start_with_the_note_title`, `a_single_note_view_has_no_dateline`, `a_note_with_no_drawn_piece_has_no_dateline`, `the_dateline_is_not_a_tab_stop_and_not_clickable`, `the_dateline_follows_a_cap_that_cuts_inside_a_note` (the note whose pieces are cut keeps its dateline and its count of drawn pieces).
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui workspace::collection` fails.
- [ ] **Step 3: Implement** using the existing flat addressing; do not recompute plans.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui`, clippy, fmt, doc gate.

### Task 4: Clicks in a piece are text clicks (GUI)

**Files:**
- Modify: `gui/src/editor_view.rs` (the read-only press path and the cursor), `gui/src/editor_element.rs` (cursor style), `gui/src/workspace/facet.rs` and `facet/keys.rs` (the press handler)
- Test: `gui/src/ui_tests.rs`, `gui/src/workspace/facet_tests.rs`, `collection_tests.rs`

**Interfaces:**
- Consumes: `EditorEvent::ReadOnlyPress { target, line, primary }` and the read-only editor, `FollowTarget`, `pressed_facet`.
- Produces: the read-only press path emits `ReadOnlyPress` only for a primary press (the follow), and the view's press handler only follows; `pressed_facet` and the toggle-from-press code are removed.

Rules: a plain press in a read-only editor places the caret and may start a drag selection exactly as read-only text would, and a double press selects a word; neither emits an event or changes the filter. `Ctrl`/`Cmd` plus `C` copies the selected text of a piece (verify it works in the read-only editor and the facet view; if the copy action does not reach the selection, fix it in the smallest way and test it). A primary press on a link or tag emits the press with `primary: true` and the view follows it exactly as today (a new tab for notes and attachments, the browser for URLs, a search for a tag). Remove the press-to-toggle behavior for tags, note links and heading lines: delete `pressed_facet` and its helpers and the tests that asserted plain-press toggles and the double-press-toggles-twice rule; keep the crumb buttons, which toggle their heading. The mouse cursor over a follow target in a read-only editor is the text cursor; it becomes the pointing hand only while the primary modifier is held (and the text cursor again when released). The hint text is unchanged. Update every doc comment that describes press-to-toggle.

- [ ] **Step 1: Write the failing tests:** `a_plain_press_on_a_tag_in_a_piece_does_not_change_the_filter`, `a_plain_press_on_a_note_link_does_not_change_the_filter`, `a_plain_press_on_a_heading_line_does_not_change_the_filter`, `an_alt_press_does_not_change_the_filter_either`, `a_double_press_selects_a_word_and_emits_nothing`, `dragging_across_a_tag_selects_text`, `copy_copies_the_selected_text_of_a_piece`, `primary_click_on_a_link_still_follows_in_a_new_tab`, `primary_click_on_a_tag_still_searches`, `the_cursor_is_the_text_cursor_over_a_tag_and_a_hand_only_while_primary_is_held`, `crumb_clicks_still_toggle`, `the_first_pick_still_clears_the_hint` (through a pill click), and in ui_tests: `a_plain_read_only_press_emits_no_event` and `a_primary_read_only_press_emits_a_primary_event`.
- [ ] **Step 2: Run to verify failure:** `cargo test -p kimun-gui` fails.
- [ ] **Step 3: Implement** in the read-only branch of `pointer_down`; leave normal editors untouched.
- [ ] **Step 4: Run to verify they pass:** `cargo test -p kimun-gui`, clippy, fmt, doc gate.

### Task 5: Docs, glossary and checks

**Files:**
- Modify: `docs/content/using-kimun/facet-view.md` (and `desktop-app.md` only where it mentions the removed controls), `CONTEXT.md` (Facet view and Collection entries only if wording changes; no implementation detail)

- [ ] **Step 1: Update the docs** to match the code after Tasks 1 to 4: the single filter line and what `+N`, `Sections N` and `/` do, how pills read (`#tag`, `[[note]]`), picked pills first with a remove mark, the summary line; the dateline per note in a collection (title, folder, piece count) and breadcrumbs showing only headings; the click rules (plain click, drag and double-click select text and never change the filter; Ctrl or Cmd+click follows a link or tag; filtering happens on the pills, in the lists and on the breadcrumb buttons). Remove statements about rows, leader icons, the search button, and the note title inside breadcrumbs. Verify every sentence against the code.
- [ ] **Step 2: Run the checks** and report each honestly: `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `python3 .github/scripts/check-host-fs.py`, `bash .github/scripts/check-logic-layer.sh`, the docs build (`.github/workflows/docs.yml`), and other local gates of `.github/workflows/check.yml` (list those not run).
- [ ] **Step 3: Write a manual check list** for the owner: a note with many tags (the July journal): the filter line stays one line when the pane is resized from wide to narrow; pick and unpick; open `+N` and `/`; Sections; a collection from `#reading`: datelines, hairlines, folder and counts, the first gap under its own dateline, long collection scrolling; select text across a tag and copy it; double-click a word; click a tag and confirm the filter does not change; Ctrl/Cmd+click a link; hover cursors; a 10-row-high window; a lone pane (corner buttons) and a split.
