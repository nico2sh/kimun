# Facet kind menus (slice 5) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the fitted one-line pill bar with the original Option C. The bar gets one menu chip per facet kind and a search chip. The picked facets get their own wrapping row.

**Architecture:** The bar measures nothing. Row 1 is a fixed set of chips. Each chip opens a filterable list of the unpicked facets of its kind. The search chip opens one list of all kinds. Row 2 holds the picked pills, each with its remove mark, and it wraps freely. A pick is never out of reach. The summary line with `Clear` stays under it. All width fitting code goes away: `fit_count`, the measured-width cache, the room probe, and the correcting frame for the line.

**Tech Stack:** Rust, GPUI + gpui-kit (`gui/`), shared logic in `tui/src/logic/facet_bar.rs`.

**Spec:** `design/adr/0061-facet-view-is-a-read-only-editor-group-content-kind.md`, `design/plans/2026-11-20-facet-design-polish-slice-4.md` (the slice this replaces in part), and the Option C mock in `/tmp/claude-1000/-home-nico-Development-kimun/4197e813-98fe-41a2-9ad0-dc3c93b74481/scratchpad/facet-design-options.html`. The owner chose Option C with "the selections in their own row" after reviewing slice 4.

## Global Constraints

- The look stays quiet, muted and monospace. No side stripes. No gradient text. Chips and pills reuse `facet_ui::chip` and `facet_ui::pill`.
- Nothing is measured. No text shaping to size the bar. No cache keyed by pill. No `canvas` probe. No correcting frame for the bar. The piece sizing in `painted()` and `resize_check` stays.
- No click in a piece changes the filter. This slice 4 rule stays. Ctrl/Cmd+click still follows.
- Core owns vault content logic and paths. Shared logic stays in `tui/src/logic/facet_bar.rs`. The GUI only draws.
- The user commits. Implementers never commit, never `git add`, never stash and never checkout.
- `docs/` is end-user documentation only. `CONTEXT.md` is a glossary with no implementation detail.
- Every implementer runs `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` before reporting.
- Known red test: `core/tests/extraction_snapshot` (sample note). Known flaky tests: the session gone-flash test and a `query_builder` "no reactor" test.
- Packages: `kimun-gui`, `kimun-notes`, `kimun_core`.

## Review Focus

- A note with 5000 distinct tags: the bar draws three chips and the picks. The Tags list stays fast. The list draws at most `LIST_CAP` matches and says how many more the filter reveals.
- A pane about 40 columns wide with ten long picked facets: the picks row wraps onto as many lines as it needs. Every pick keeps its remove mark and stays reachable by mouse and by Tab. The bar scrolls inside its 40 percent cap.
- Every facet of a kind is picked: that kind's chip is gone. The keyboard never ends in an empty list. Focus returns to the view.
- `/` with picks and without, in a note with only headings, only tags, or no facets: if anything is left unpicked, it opens the all-kinds list. Otherwise it opens nothing.
- Keyboard: the Tab order is the kind chips, the search chip, the picks, `Clear`, then the column. Enter on a pick unpicks it and the keyboard moves on with no dead focus ring. `Esc` in an open list closes the list first.

---

### Task 1: The shared bar model

**Files:**
- Modify: `tui/src/logic/facet_bar.rs`

**Interfaces:**
- Produces `pub struct KindCounts { pub tags: usize, pub links: usize, pub sections: usize }` and `FacetBar::menus(&self, &NoteFacets) -> KindCounts`. Each count is the number of UNPICKED facets of that kind. A picked heading no longer counts toward `sections`.
- Produces `FacetBar::picked(&self, &NoteFacets) -> Vec<Pill>`. It returns the picks the note still holds, in pick order, each with `picked: true`. Any kind can appear, headings included.
- Produces `FacetBar::kind_list(&self, &NoteFacets, FacetKind, query: &str) -> Vec<Pill>`. It returns the unpicked facets of one kind that match `query` with the same fuzzy match as today. Tags and links go by count (high first), then label. Headings stay in document order.
- Produces `FacetBar::all_grouped(&self, &NoteFacets, query: &str) -> Vec<(FacetKind, Vec<Pill>)>`. The order is tags, links, headings. Each group is unpicked and filtered. Empty groups are left out.
- Keeps `picks`, `set_picks`, `toggle`, `clear`, `prune`, `phrases`, `summary`, `empty_reason` and `last_pick`.
- The old API (`BarLine`, `line`, `fit_count`, `grouped`, `more_list`, `search`) stays in this task so the workspace compiles. Task 2 deletes it in its last step.

- [ ] **Step 1: Write failing tests** in the existing `#[cfg(test)]` module:
  - `menus_count_only_unpicked_facets`: a note with 3 tags, 2 links and 4 headings. Pick one tag and one heading. Expect tags 2, links 2, sections 3.
  - `picked_is_in_pick_order_and_holds_headings`
  - `picked_drops_a_pick_the_note_lost`
  - `kind_list_ranks_tags_by_count_then_label`
  - `kind_list_keeps_headings_in_document_order`
  - `kind_list_fuzzy_filters_and_skips_picked`
  - `all_grouped_orders_tag_link_heading_and_skips_empty_groups`
- [ ] **Step 2: Run** `cargo test -p kimun-notes facet_bar`. Expect the new tests to fail because the functions are missing.
- [ ] **Step 3: Implement** the four functions. Compose the existing `ordered`, `unpicked_ranked` and `is_subsequence` helpers. Do not copy their logic.
- [ ] **Step 4: Run** `cargo test -p kimun-notes facet_bar`. Expect all tests to pass.

### Task 2: The bar in the GUI

**Files:**
- Modify: `gui/src/workspace/facet.rs`, `facet/line.rs`, `facet/keys.rs`, `facet_ui.rs`, `facet_list.rs`, `facet_tests.rs`, `facet_line_tests.rs`
- Modify: `collection_tests.rs` only where it reads the old bar
- Modify: `tui/src/logic/facet_bar.rs` (delete the old API in the last step)

**Interfaces:**
- Consumes the Task 1 functions `menus`, `picked`, `kind_list` and `all_grouped`.
- `ListKind` becomes `Tags`, `Links`, `Sections`, `All`.
- `Stop::Menu(ListKind)` replaces `Stop::More` and `Stop::Sections`. The element ids are `facet-menu-tags`, `facet-menu-links`, `facet-menu-sections` and `facet-menu-all`. If no test needs `MORE_ID` and `SECTIONS_ID`, delete them.
- Row 1 (`LINE_ID`) holds the chips `Tags N`, `Links N` and `Sections N` with the menu caret from the mock. A chip is hidden at 0. A spacer follows, then the search chip (`⌕ /`, tooltip `Search facets (/)`). When all three counts are 0, the search chip is hidden. Each chip hangs its list popover (`list_popover`) the way `Sections N` does today. Row 1 does not wrap and nothing in it is measured.
- Row 2 (`PICKS_ID = "facet-picks"`) is drawn only while there are picks. It holds the picked pills with their remove marks (reuse `pill` and `Stop::Pill(facet)`) in a `flex_wrap` row with `gap_1`. The existing summary line (the "Showing text ..." text and `Clear`) is kept as it is. It sits under the picks row.
- `LIST_CAP: usize = 200` lives in `line.rs`. A list draws at most that many matches. When more match, a muted last line reads `N more. Type to filter.` That line is not a tab stop and the highlight skips it.
- If `all_grouped(merged, "")` is not empty, `/` opens `ListKind::All`. Otherwise it opens nothing. The highlight runs over the flattened pills in group order.

- [ ] **Step 1: Write failing tests.** Replace the width tests in `facet_line_tests.rs`. Keep every behavior test that still applies and rewrite it for the new ids.
  - `row_one_holds_a_chip_per_kind_with_unpicked_counts`
  - `a_kind_with_nothing_unpicked_has_no_chip`
  - `the_bar_has_no_search_chip_without_facets`
  - `picks_draw_in_their_own_row_with_a_remove_mark`
  - `picks_wrap_in_a_narrow_pane_and_every_one_can_be_removed`: a 320 px window and ten long picks. Each pick exists and a click on its remove mark unpicks it.
  - `a_menu_chip_opens_only_its_kinds_list`
  - `slash_opens_the_all_kinds_list_with_three_groups`
  - `slash_opens_nothing_when_everything_is_picked`
  - `the_list_closes_when_its_last_facet_is_picked`: the keyboard goes to the view.
  - `a_list_draws_at_most_the_cap_and_says_how_many_more`: 500 tags.
  - `tab_order_is_chips_search_picks_clear`: read it from `Stops.drawn`.
  - `enter_on_a_pick_unpicks_it_and_the_keyboard_moves_on_without_a_dead_ring`
  - `escape_closes_an_open_list_first`
  - `drawing_5000_facets_asks_for_no_correcting_frame_for_the_bar`
- [ ] **Step 2: Run** `cargo test -p kimun-gui workspace::facet`. Expect the new tests to fail.
- [ ] **Step 3: Implement.** Write `render_chips` (replaces `render_line`) and `render_picks`. Write one list per chip with today's `render_list`, `list_groups`, `list_pills`, `pick_more`, `open_list` and `close_list`, changed for the new `ListKind`. `close_list` returns the keyboard to the opening chip's stop (`Stop::Menu(kind)`). If that chip is gone, it returns the keyboard to the view. When the last facet in the open list's scope is picked, the list closes as it does today. The scope is the kind for a kind list and everything for `All`.
- [ ] **Step 4: Delete the measurement.** Remove these items: `PillWidths`, `TextWidth`, `room_probe`, `MAX_CACHED`, `FIT_SLACK_PX`, `line_room`, `room_used`, `widths`, `more_count`, the room part of `painted()`, `pill_width` and `chip_width`. In `facet_bar.rs` remove `fit_count`, `BarLine`, `line`, `grouped`, `more_list` and `search` with their tests. Keep the piece resize logic in `painted()` and `resize_check`.
- [ ] **Step 5: Run** the full `cargo test -p kimun-gui` and `cargo test -p kimun-notes`. Then run `cargo clippy --workspace --all-targets`, `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`. Expect green apart from the known red and flaky tests.

### Task 3: Docs, glossary and final checks

**Files:**
- Modify: `docs/content/using-kimun/facet-view.md`, `CONTEXT.md`, and the module docs of `facet.rs`, `facet/line.rs` and `facet/keys.rs`

- [ ] **Step 1:** Rewrite the filter section of `facet-view.md`.
  - The bar has a chip per kind (`Tags`, `Links`, `Sections`), each with the number left to pick, and a search chip.
  - Each chip opens a list with a filter field. `/` opens the list of all kinds.
  - Picked facets show in their own row under the chips, each with a remove mark. The summary line with `Clear` sits under that row.
  - Update the keys table: Tab order, `/`, Enter, Esc, and Up and Down in a list.
  - A long list shows the first 200 matches and says so.
  - Remove every sentence about pills ranked on a line, `+N`, fitting, clipping, and "the line never wraps".
  - Keep the dateline, piece-click and copy sections. Use the page's word rules (piece, note).
- [ ] **Step 2:** If the Facet view entry of `CONTEXT.md` names the old line, update it. Fix the three module docs so no sentence describes measuring, fitting or `+N`.
- [ ] **Step 3:** Run the gates that earlier slices ran: fmt, clippy, workspace tests, rustdoc `-D warnings`, `.github/scripts/check-host-fs.py`, `check-logic-layer.sh` and the zola docs build. Report any gate you did not run.

## Manual check

Nobody tests the drawing. Open the July journal at three sizes: wide, about 40 columns, and a short window. Check these items. The chips line. A long picks row that wraps. Each menu open with its filter. `/`. The Tab order. The dateline and the collection view.
