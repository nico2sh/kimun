# Facet clarity and interaction (slice 6) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the facet view clearer and easier to discover. The lists show context-aware counts. Cleared picks can be undone. A plain click follows a tag or link in read-only pieces. Every focus ring is visible. `Open note` lands on the piece. Muted text meets contrast.

**Architecture:** Core gets one function that counts a facet inside the pieces now shown. The shared bar model uses it to build list rows that carry that count and a picked flag. The GUI draws the lists as vertical rows with a tick and a count. The view keeps a small undo stack of pick sets. The read-only editor follows a target on a click that does not drag. A theme helper guarantees muted text contrast. A collection gets one meta line.

**Tech Stack:** Rust, GPUI + gpui-kit (`gui/`), shared logic in `tui/src/logic/facet_bar.rs`, content logic in `core/src/note/`.

**Spec:** The review at `design/plans/facet-ux-review-2026-11-20.md`. It covers findings 1 to 4, 6 to 9, 11, 12 and part of 14. Also read `design/adr/0061-facet-view-is-a-read-only-editor-group-content-kind.md`, and `design/plans/2026-11-20-facet-kind-menus-slice-5.md` for the bar this slice builds on. Owner decisions in this session: context-aware counts, undo, contrast included, and plain click follows in read-only views only.

## Global Constraints

- The look stays quiet, muted and monospace. No side stripes. No gradient text. Reuse `facet_ui::chip` and `facet_ui::pill` where they still fit.
- Core owns vault content logic. The counting function lives in core (`core/src/note/`). Do not hardcode `.md` or `/`. Use `VaultPath`.
- In a read-only piece, a press and release on the same follow target without a drag follows the target. A drag of more than a few pixels selects text and does not follow. A double click on a target follows once and does not select the word. A double click on plain text selects the word. Ctrl/Cmd+C copies. A click on plain text never changes the filter. Normal editors do not change.
- The user commits. Implementers never commit, never `git add`, never stash and never checkout.
- `docs/` is end-user documentation only. `CONTEXT.md` is a glossary with no implementation detail.
- Every implementer runs `cargo fmt --check` and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace` before reporting.
- Known red test: `core/tests/extraction_snapshot` (sample note). Known flaky tests: the session gone-flash test and a `query_builder` "no reactor" test.
- Packages: `kimun-gui`, `kimun-notes`, `kimun_core`.
- Words on screen: use "section" for the heading kind and "block" for the hidden unit. Do not add the word "facet" to new visible text.

## Review Focus

- A collection of 500 notes and a note with 5000 tags: counts are computed once per plan or per pick, not per frame. An open list with a typed filter stays fast.
- Pick `#run`, then open `Links`. Each link shows how many pieces it gives inside the current view. Links that give none are dimmed and last. Picking a dimmed link still works and shows the empty-result message.
- One rule counts every row. The view for a row leaves out the picks of the row's own kind. The number is how many pieces the row's facet gives in that view. So picks of a row's own kind never change its number. A kind with a pick still shows the pieces each facet gives under the other kinds' picks. Two hits in one piece count once.
- Picked items stay in their list with a tick. Enter on a ticked row unpicks it. The list stays open for several picks.
- `Esc` clears picks. `Ctrl+Z` (`Cmd+Z`) brings them back. Two clears in a row keep both on the stack. A real new pick after a clear drops the redo-only state. The `Undo` button shows in the summary row after a clear and goes away after the next pick.
- A click without drag on a tag or link in a read-only piece follows it. A drag that starts on a tag selects text and does not follow. A double click on a tag follows once, on the first click, and does not select the word. A double click on plain text selects the word. The pointer is the hand over every target. The old modifier tracking is gone.
- Tab onto a picked pill, a chip, a crumb and a text button: the 2 px ring is visible in Gruvbox Dark and Gruvbox Light.
- `Open note` opens the note in a new tab with the caret and the view at the piece's first line. When the note is already open in the same group, it reuses that tab and jumps.
- Muted text reaches 4.5:1 against its background in every built-in theme without changing the theme files.

---

### Task 1: Context-aware counts in core and the shared bar model

**Files:**
- Modify: `core/src/note/facets.rs` (or a new `core/src/note/facet_counts.rs` re-exported from `core/src/note/mod.rs`), `core/src/note/collection.rs`
- Modify: `tui/src/logic/facet_bar.rs`

**Interfaces:**
- Produces `pub fn in_view_count(facets: &NoteFacets, picks: &[Facet], facet: &Facet) -> usize`. First drop every pick of `facet.kind` from `picks`. The result is the number of the facet's `scopes` that touch at least one block of `select_blocks` under the remaining picks. A facet the note lacks counts 0.
- Produces `pub fn in_view_counts(notes: &[&NoteFacets], picks: &[Facet]) -> HashMap<Facet, usize>`. It counts every facet of the notes at once, with at most one selection per note and kind. The GUI caches this map in `Members` and rebuilds it on each select and each member change.
- Produces `pub fn in_view_count_collection(notes: &[&NoteFacets], picks: &[Facet], facet: &Facet) -> usize` as the sum of `in_view_count` over the notes.
- `Pill` gains `pub in_view: usize` and keeps `count` for the number of hits in the whole note. `Pill.picked` stays.
- `FacetBar::kind_list(facets, kind, query)` now returns picked and unpicked pills of that kind (picked pills carry `picked: true` and sort first in pick order). Unpicked tags and links sort by `in_view` desc, then `count` desc, then label. Facets with `in_view == 0` come last. Headings stay in document order. The fuzzy filter stays. It runs before any count.
- `FacetBar::all_grouped(...)` follows the same rules for each group.
- `KindCounts` counts unpicked facets of a kind that have `in_view > 0`. A new field `any: bool` per kind (or a second struct) says whether the kind has any unpicked facet at all. If a kind has no unpicked facet, the GUI hides its chip.
- The bar model needs the merged facets and the notes for a collection. Take a count function as an argument: `FacetBar::menus(&self, facets, count_in_view: &dyn Fn(&Facet) -> usize)`. The GUI passes a lookup into its cached `in_view_counts` map. Apply the same argument to `kind_list` and `all_grouped`. Keep the unit tests free of the GUI.

- [ ] **Step 1: Write failing tests** in core:
  - `a_kind_without_picks_counts_only_occurrences_inside_the_shown_pieces`
  - `a_kind_with_picks_counts_under_the_other_kinds_picks`
  - `a_facet_the_note_lacks_counts_zero`
  - `collection_counts_sum_over_notes`
  - `a_facet_never_picked_with_no_picks_counts_its_occurrences`

  Write failing tests in `facet_bar.rs`:
  - `kind_list_keeps_picked_pills_first_in_pick_order`
  - `kind_list_ranks_by_in_view_count_and_puts_zero_last`
  - `menus_counts_only_facets_with_results_and_reports_any`
  - `headings_keep_document_order_with_in_view_counts`
- [ ] **Step 2: Run** `cargo test -p kimun_core facet` and `cargo test -p kimun-notes facet_bar`. Expect failures for the new items.
- [ ] **Step 3: Implement.** Compose `select_blocks` and the entry `scopes`. Do not copy the selection logic.
- [ ] **Step 4: Run** both test commands. Expect all green.

### Task 2: Lists as vertical rows with a tick and a count

**Files:**
- Modify: `gui/src/workspace/facet/line.rs`, `facet_list.rs`, `facet_ui.rs`, `facet/keys.rs`, `facet.rs`, and their tests

**Interfaces:**
- Consumes Task 1's pills and counts.
- A list is a vertical list of rows. A row has the label on the left and the in-view count on the right. A picked row has a tick before the label. A row with `in_view == 0` and not picked is dimmed (muted foreground, not hidden). A press on a row toggles it. The list stays open.
- Up and Down move the highlight one row at a time through the flattened rows, in the order they are drawn. Enter toggles. Esc closes.
- A filter that matches nothing shows one muted line: `No tags match "xyz"`, `No links match ...` or `No sections match ...` (`No matches` for the all-kinds list).
- `LIST_CAP` stays 200. The "N more. Type to filter." line stays.
- Chip numbers come from `menus`: the number of facets with results. If its kind has no unpicked facet at all, the chip is hidden. A chip with zero results but some facets shows `Tags 0` in the dimmed style.
- The popover trigger reports its open state: the chip of an open list is drawn selected, and its aria state says expanded.
- The picks row and the summary line do not change in this task.

- [ ] **Step 1: Write failing tests** (rewrite the list tests that read pill clouds):
  - `a_list_row_shows_label_count_and_a_tick_when_picked`
  - `a_row_with_no_result_in_view_is_dimmed_and_last`
  - `picking_in_a_list_ticks_the_row_and_keeps_the_list_open`
  - `enter_on_a_ticked_row_unpicks_it`
  - `up_and_down_move_one_row_in_drawn_order`
  - `an_empty_filter_says_what_found_nothing`
  - `the_open_chip_is_drawn_selected_and_reports_expanded`
  - `chip_numbers_count_facets_with_results`
  - `picking_a_tag_changes_the_counts_in_the_links_list`
- [ ] **Step 2: Run** `cargo test -p kimun-gui workspace::facet`. Expect the new tests to fail.
- [ ] **Step 3: Implement.** Reuse `list_popover`, `scope`, `cap` and the highlight code. Replace the pill cloud with rows.
- [ ] **Step 4: Run** the full `cargo test -p kimun-gui` and `cargo test -p kimun-notes`, plus clippy, fmt and rustdoc. Expect green apart from the known red and flaky tests.

### Task 3: Undo, plain click, focus ring, Open note

**Files:**
- Modify: `gui/src/workspace/facet.rs`, `facet/keys.rs`, `facet/line.rs`, `facet_ui.rs`, `facet_group.rs`, `gui/src/editor_view.rs`, `gui/src/editor_element.rs` and their tests.
- Modify: `collection_group.rs`, in the case that the host handles the event there.

**Interfaces:**
- Undo: the view keeps `undo: Vec<Vec<Facet>>`, capped at 20. Every action that clears all picks (the `Clear` button, `Esc`) pushes the picks it removes. `Ctrl+Z` (`Cmd+Z` on macOS) pops the stack and restores those picks. The keymap action goes through the existing facet key handling. A new pick, an unpick or a refresh that prunes picks does not touch the stack. A note or collection reload that makes a stored pick set invalid prunes it with `prune` on restore. After a clear the summary row shows `Picks cleared` and an `Undo` button (a tab stop) in place of the summary text. The row goes back to normal after the next pick or after 8 seconds. Session records do not store the stack.
- Plain click: in a read-only editor, a press and release on the same follow target without movement beyond the click slop emits `EditorEvent::ReadOnlyFollow { target }` on release. A drag from the target, a double click and a press on plain text emit nothing. Ctrl or Cmd+click on a target follows too (same result). The pointer is the hand over any target at all times. Remove the primary-modifier tracking: the `primary_held` flag, the `on_modifiers_changed` listener and its redraw. Update the module docs. Normal editors keep the current behavior.
- Focus ring: every tab stop draws a 2 px ring in `focus_border`. The ring sits outside the element, drawn with a wrapper or a box shadow. This way it shows on picked pills whose border is the accent color. The ring contrasts 3:1 against the bar background in every built-in theme. One ring helper serves chips, pills, crumbs, text buttons and gap arrows.
- Open note: rename the visible label and aria label from `Open source` to `Open note`. Add `EditorEvent`/`FacetEvent` plumbing so the host opens the note at the piece's first line: `FacetEvent::OpenSource { note, line }` already carries it. In `facet_group.rs` call a new `open_note_at(path, line, in_new_tab, cx)` in `gui/src/workspace/note.rs` that opens or reuses the tab and calls `view.editor.jump_to_row(row)` (see `outline.rs` `jump_to_heading`). If a tab for the note is open in the group, activate it and jump. Otherwise open a new tab and jump after the note loads.

- [ ] **Step 1: Write failing tests:**
  - `clear_pushes_the_removed_picks_and_ctrl_z_restores_them`
  - `escape_clears_and_ctrl_z_restores`
  - `two_clears_in_a_row_keep_both_sets_on_the_stack`
  - `a_new_pick_after_a_clear_removes_the_undo_button`
  - `the_undo_stack_holds_at_most_twenty_sets`
  - `the_undo_button_is_a_tab_stop_and_restores`
  - `a_click_on_a_tag_in_a_read_only_piece_follows_it`
  - `a_click_on_plain_text_in_a_read_only_piece_emits_nothing`
  - `a_drag_that_starts_on_a_tag_selects_and_does_not_follow`
  - `a_double_click_on_a_tag_selects_the_word_and_does_not_follow`
  - `ctrl_click_on_a_target_still_follows_in_a_read_only_piece`
  - `a_normal_editor_click_on_a_tag_only_places_the_caret` (guards that normal editors do not change)
  - `the_focus_ring_is_two_pixels_and_outside_a_picked_pill`
  - `the_focus_ring_has_three_to_one_contrast_in_every_builtin_theme`
  - `open_note_opens_the_note_at_the_pieces_first_line`
  - `open_note_reuses_an_open_tab_and_jumps`
- [ ] **Step 2: Run** `cargo test -p kimun-gui` for the new tests. Expect failures.
- [ ] **Step 3: Implement.** Delete the modifier tracking code and its tests that no longer apply. Say in the report which tests you rewrote or deleted and why.
- [ ] **Step 4: Run** the full `cargo test -p kimun-gui`, `cargo test -p kimun-notes`, clippy, fmt and rustdoc. Expect green apart from the known red and flaky tests.

### Task 4: Collection meta line, contrast, chrome and copy

**Files:**
- Modify: `gui/src/theme.rs`, `gui/src/workspace/facet.rs`, `facet/collection.rs`, `facet_ui.rs`, `group_header.rs`, `collection_group.rs`, and their tests

**Interfaces:**
- Collection line: under the bar, one muted line always shows in a collection. With no picks it reads `23 notes`. With picks it reads `12 pieces in 5 of 23 notes`. When the piece cap cuts the column it adds `showing 100 of 340`. When the query hit the note cap it adds `first 500 of N`. It adds the age of the list: `list from 10:42` (local time, 24-hour). While a query loads it reads `Loading...`. For 6 seconds after a refresh it reads `Refreshed: 2 notes added, 1 removed`. If a pick was pruned, it adds `1 pick dropped`. This line replaces the separate "first N of M" line. The summary line stays and is not duplicated: the collection line holds the note numbers and the summary line holds the filter text and `Clear`. The `Show N more` row repeats `100 of 340 pieces shown`.
- Contrast: If the theme's `gray` has at least 4.5:1 contrast against the theme's background, `theme::muted(t)` returns it. Otherwise it moves the color toward the foreground in small steps until the contrast is 4.5:1. Interactive labels (chip labels, `Clear`, `Show all`, crumbs, `Open note`, `Undo`) use the normal foreground and keep `muted` for meta text only: counts, hint, dateline meta, collection line. The dateline title uses the editor's body size or one step above, semibold, and is not smaller than the pieces under it.
- Funnel and Refresh buttons in a lone pane draw at the normal muted opacity, not 35 percent. If a chord is bound, the funnel uses `tooltip_with_chord`.
- Copy: hidden-block text reads `3 blocks hidden` (singular `1 block hidden`). Gap tooltips read `Show next block` and `Show previous block`. The summary joins kinds with `, and`: `tagged #run or #garden, and in 2026-07-03`. The search chip reads `⌕ Find` with `/` kept in its tooltip and aria label. The list aria label reads `Tags`, `Links`, `Sections` and `Find` (no word "facets").

- [ ] **Step 1: Write failing tests:**
  - `muted_text_reaches_four_and_a_half_to_one_in_every_builtin_theme`
  - `muted_keeps_the_theme_gray_when_it_already_passes`
  - `a_collection_always_shows_its_note_count`
  - `the_collection_line_counts_matched_notes_with_picks`
  - `the_collection_line_shows_showing_n_of_m_when_the_cap_cuts`
  - `the_collection_line_shows_the_age_of_the_list`
  - `the_collection_line_shows_loading_while_the_query_runs`
  - `a_refresh_reports_added_removed_and_dropped_picks_then_clears`
  - `hidden_text_says_blocks_hidden_with_the_right_plural`
  - `the_summary_joins_kinds_with_and`
  - `interactive_labels_use_the_foreground_color`
  - `the_dateline_title_is_not_smaller_than_the_piece_text`
  - `the_lone_pane_funnel_is_not_dimmed`
- [ ] **Step 2: Run** `cargo test -p kimun-gui` for the new tests. Expect failures.
- [ ] **Step 3: Implement.** Keep every change inside the facet view and `theme::muted`. A theme file never changes.
- [ ] **Step 4: Run** the full `cargo test -p kimun-gui`, `cargo test -p kimun-notes`, clippy, fmt and rustdoc. Expect green apart from the known red and flaky tests.

### Task 5: Docs, glossary and final checks

**Files:**
- Modify: `docs/content/using-kimun/facet-view.md`, `CONTEXT.md`, and the module docs of the files the earlier tasks changed

- [ ] **Step 1:** Update the page for the new behavior. Lists are rows with a tick and an in-view count. Rows with no result are dimmed. The empty filter shows text. Undo works with `Ctrl+Z` or `Cmd+Z` and the `Undo` button. A plain click follows a tag or link and a drag selects text. `Open note` lands on the piece. Describe the collection line, the new copy and the focus ring. Remove every sentence about the modifier hand cursor and Ctrl+click as the only way to follow. Keep the dateline, copy and other sections that are still true. Use the page's word rules.
- [ ] **Step 2:** If the Facet view entry of `CONTEXT.md` names behavior that changed, update it. Fix the module docs so they match the code.
- [ ] **Step 3:** Run the gates that earlier slices ran: fmt, clippy, workspace tests for `kimun_core`, `kimun-notes` and `kimun-gui`, rustdoc `-D warnings`, `.github/scripts/check-host-fs.py`, `check-logic-layer.sh`, and the zola docs build. Report any gate you did not run.

## Manual check

Nobody tests the drawing. Open the July journal at three sizes and check the items below. Pick a tag, then open Links and read the counts. Click a tag in a piece. Clear with Esc and undo. Tab across the picks row in both Gruvbox themes. Press `Open note` on a piece deep in a long note. Read a collection's meta line before and after a refresh. Read the muted text on both Gruvbox themes.
