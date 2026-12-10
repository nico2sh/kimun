# 0078. One row-look store decides which rows to lay out again

Date: 2026-12-09

## Status

Accepted on 2026-12-09. This is candidate 1 of the render architecture review of 2026-12-09. It is an internal refactor with no visible change, so it has no spec.

## Context

The layout wraps each row from five per-row hints (`RowHints` in `tui/src/ropetext/layout.rs`): the visible cells, the inset, the hidden flag, the reserve and the no-wrap flag. `row_hints()` in `tui/src/logic/editor/display.rs` builds them from five separate sources: `rendered_cache` for the masks, `gutter_insets`, `fm_hidden`, `image_reserves` and `tables.no_wrap()`.

Eight triggers refresh these sources, and each trigger picks its own rows. Six production calls of `Layout::relayout_rows` each name their own range. `relayout_rows` has a rule that nothing checks: a row outside the range must not change in content or in hints. Three pieces of code compute which rows changed across a change in the line count: `changed_rows`, the renumbering in `TableState::stamp`, and the shift of the hidden front matter range. Image reserves are never renumbered.

Three fixes on the `tables` branch broke the unchecked rule: the stale wrap fix 6fc2f5f7, the lazy splice fix e6a698a7, and the front matter fix in d099aa65. Each time, a trigger missed a row whose look had changed, and the layout kept a stale wrap.

## Decision

1. One module, `tui/src/logic/editor/display/row_looks.rs`, holds the type `RowLooks`. A row look is everything that the layout needs to know about one row: the visible cells, the inset, the hidden flag, the reserve and the no-wrap flag.
2. `RowLooks` owns the five hints and `image_lines`, because `image_lines` is written together with the reserves and some masks. It reads, but does not own, the parse with its table and footnote stamps, `fence_ranges`, the front matter block and the cursor. `code_box_width` stays outside, because the layout does not read it.
3. One refresh rule: compare and report. A trigger only adds candidate rows. The candidates are the edit range, the old and the new cursor row, and the restamped table rows. A front matter block with a flipped hidden state and each row with flipped image lines are also candidates. A full change makes every row a candidate. The store computes the look of each candidate row and compares it with the old look, renumbered across the change in the line count. It reports every row that differs, in the new numbering. This replaces the three copies of the renumbering, and it renumbers the image reserves too.
4. One apply step lays out the reported rows. Rust visibility makes it the only caller of `relayout_rows` and `compute` on the display's layout. It lays out each run of changed rows on its own, not one range that spans them all, and it works from the bottom up. The run that holds the edit carries the change in the line count, and the other runs carry zero. For every run, the apply step also keeps the viewport in place and computes `cursor_vrow` again. `move_cursor_visually` can read hints, but it cannot lay out.
5. At its start, a background layout takes a snapshot of `RowLooks`. When its result is installed, the install compares the snapshot with the current looks and applies the rows that differ. This replaces `relayout_frontmatter`, `relayout_reserved_rows` and `relayout_revealed_tables` as re-applies after an install. It also covers cursor rows that changed after the snapshot.
6. While a placeholder layout (`Layout::unwrapped`) is installed, the apply step records changes but lays out nothing. The install compare of rule 5 picks them up.
7. The refactor changes nothing that the user sees.

## Considered options

- A runtime check inside `relayout_rows` that the rows outside the range did not change. Rejected. It finds a missed row only after the fact, and it costs a walk over the rows outside the range on every edit. Each trigger still picks its own rows.
- Callers keep naming their rows, with one shared helper for the renumbering. Rejected. It removes the three copies, but a trigger that forgets a row still leaves a stale wrap. In the chosen design, the store finds every row that changed, and a trigger can only add too many candidates.
- One apply that lays out a single range from the first to the last changed row. Rejected. Two changed rows far apart, such as the old and the new cursor row, then lay out every row between them.

## Consequences

- A caller can no longer lay out rows itself. It adds candidate rows, and the store decides. A missed candidate is still possible, but a candidate that is too many costs only a compare.
- The background layout job still computes a whole new layout from its own snapshot. The rule of one caller applies to the display's live layout.
- The test seam is the fresh-view oracle, `tui/src/logic/editor/display/oracle.rs`, and the mixed fuzz in `display/fuzz_tests.rs`. The plan for both is `design/plans/2026-12-09-render-fresh-view-oracle-plan.md`. The oracle, both fuzz variants and `KIMUN_FUZZ_SEEDS=500` must stay green, with the same skip list.
- Before the refactor, oracle tests cover three gaps found by reading the code:
  - A cursor move while a placeholder is pending lays rows out at width 0.
  - An install does not lay out again the cursor rows that changed after the snapshot.
  - `scroll_table_at` drops the rows that `stamp` returns.

  A gap that the oracle shows to be real becomes a named test that fails on the current code and that the refactor must turn green.
- The speed gate: no keystroke bench and no frame bench (the `warmed_view` benches) is more than 5% slower than the `tables` branch.
- The double `tables.rebuild` on a full change is out of scope.
- The stamps on `ParsedLine` stay where they are. Moving them off is a separate later step, candidate 4 of the same review.
- ADR 0041 (the engine knows nothing of Markdown), ADR 0076 (one cell plan) and ADR 0077 (tables as a grid) still hold. The store sits between the cell plan and the layout, and the layout still sees only hints.

## Amendment, 2026-12-09: the order of the runs

Rule 4 said that the apply step works from the bottom up. That order does not work with `Layout::relayout_rows`. Until the run with the change in the line count is applied, the layout has the old row count. A run applied before it fails the check that the layout and the text have the same row count. A run below the edit also names its rows in the new numbering, which the layout does not use yet.

The apply step now lays out the run that holds the edit first, with the change in the line count. After that run, the layout uses the new numbering. Then it lays out every other run with a change of zero, from the top down. The user chose this order on 2026-12-09. The layout engine does not change.

## Amendment, 2026-12-09: visible changes that improve the editor

Rule 7 said that the refactor changes nothing that the user sees. The user relaxed it on 2026-12-09. The refactor can change visible behavior when the change makes the editor faster, easier to use, or more correct. Each such change must meet three conditions:

1. This section names it.
2. A test covers it.
3. The developer reports it at its commit point.

A change that makes anything worse is still a bug.

The changes so far:

1. The viewport keeps its text. The apply step keeps the viewport on the same text for every run it lays out, also during a keystroke update. Before, a run above the viewport kept the number of the top visual line, so the text in view moved by the change in visual lines. The cursor still stays on screen, because the update follows the cursor after the apply. The test is `a_detached_view_keeps_its_text_when_a_row_above_it_changes` in `tui/src/logic/editor/display.rs`.
2. A cursor move keeps the text of its row while a background layout runs. Before, a cursor move onto a link while the placeholder layout was installed laid that row out at width 0, and the row showed no text until the background layout landed. Now the apply step lays out nothing on a placeholder. The test is `a_cursor_move_while_a_stub_is_pending_wraps_nothing_at_width_zero` in `tui/src/logic/editor/display/fuzz_tests.rs`.
3. A background layout catches up with the cursor. Before, when the cursor moved onto a link while the background layout ran, the landed layout kept the old wrap of that row. The caret's visual row was then off until the cursor left the row. Now the install lays out every row whose look changed after the snapshot. The test is `an_install_lays_out_the_cursor_rows_that_changed_after_the_snapshot` in `tui/src/logic/editor/display/fuzz_tests.rs`.
4. A deleted row under an opening front matter block no longer hides the closing fence. Before, when a row right under the block was deleted in the same frame that the block opened, the closing fence stayed hidden. The old shift of the hidden range moved a range end that sat at the edit. The store now renumbers the range with its own rule. The tests are `deleting_a_row_under_an_opening_frontmatter_block_shows_its_closing_fence` in `tui/src/logic/editor/display/fuzz_tests.rs` and `a_hidden_range_that_ends_at_the_edit_keeps_its_last_row` in `tui/src/logic/editor/display/row_looks.rs`.
5. A footnote number refreshes only its own rows. Before, a number that changed width outside the edited rows turned the update into a full change. Every look, the whole layout and every table were then built again. A new footnote source, as a facet chunk hands it over, waited for the next update and then did the same. Now only the rows whose number changed width are laid out again, and only the tables that hold them are measured again. A new source changes those rows at once. A new source also keeps the sideways scroll of each table, where before every table went back to its first column. On a note with 5000 rows, a renumber of every footnote went from 3.65 ms to 1.53 ms. The tests are in `tui/src/logic/editor/display.rs`:
   - `a_marker_added_far_above_renumbers_only_the_rows_that_change_width`
   - `a_digit_of_the_same_width_lays_out_nothing`
   - `a_number_that_grows_in_a_table_cell_measures_the_table_again`
   - `a_new_footnote_source_changes_the_rows_at_once`
   - `the_tenth_label_rewraps_a_far_row`

## Amendment, 2026-12-09: the store owns the view stamps

The user decided this on 2026-12-09, as candidate 4 of the render architecture review of 2026-12-09. It is the separate later step that the Consequences named, and it replaces the consequence "The stamps on `ParsedLine` stay where they are". ADR 0076 has a matching amendment.

### Context

`ParsedLine` carries two view stamps that the display writes, not the parser. `table_grid` says that the row draws as a grid, with its column widths and its scroll offset. `footnote_numbers` holds the drawn number of each footnote marker. A splice, a full parse and a placeholder all make new parsed lines, so the stamps are dropped and the same update stamps them again. `ParseState::buf_mut` exists only to write them. Footnote stamping walks every row and returns one bool. If a number changes width outside the parsed range, the whole update becomes a full change: every look, the whole layout and every table. `set_footnote_source` forces the same full rebuild on any change of width.

### Decision

1. Both stamps move together.
2. `RowLooks` owns a second table with one entry per row, `RowStamps`. It holds the grid stamp and the footnote numbers of each row. The store renumbers it across a change in the line count, as it renumbers the looks. Table stamping and footnote stamping write through store methods. Each method returns the rows that changed, and those rows become candidates. The parse cache is read-only for the display, and `ParseState::buf_mut` exists only in tests.
3. The cell plan, the reveal functions and `render_runs` read a bundle, `RowFacts { parsed, stamps }`, in place of a bare `&ParsedLine`.
4. Footnote stamping reports the rows whose number changed width, not one bool. Those rows are candidates. A table that holds such a row is measured again. `update_sized` and `set_footnote_source` no longer force a full rebuild. `set_footnote_source` becomes a refresh outside the frame, as `set_image_lines` is. A digit that changes but keeps its width needs no layout.
5. The order of the writes stays: the footnote stamps come first, then the tables are measured. Table measuring reads the footnote stamps.

### Consequences

- The gates of this ADR still hold: the oracle, both fuzz variants, `KIMUN_FUZZ_SEEDS=500` and the 5% limit on the `warmed_view` benches. The `footnote_renumber_5000_lines` bench, which renumbers every footnote of a long note, must also get clearly faster. `footnote_insert_5000_lines` only stays inside the 5% limit (fixed on 2026-12-09).
- Visible changes follow the rule of the amendment "visible changes that improve the editor". Each one is named in that amendment, tested and reported at its commit point. This step adds one change, item 5 of that list.
- Out of scope, for later work:
  - Footnote stamping still walks every row on a change of the content.
  - Table stamping still walks every table row on every frame.
  - The double `tables.rebuild` after a background parse stays.
