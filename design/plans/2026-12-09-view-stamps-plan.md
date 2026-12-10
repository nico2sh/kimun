# View Stamps Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The two view stamps (the table grid and the footnote numbers) move off `ParsedLine` into the row-look store. The readers take `RowFacts`. A footnote number that changes width updates only its own rows, not the whole note.

**Architecture:** A new markdown module, `markdown/stamps.rs`, holds the stamps of one row (`ViewStamps`) and the bundle `RowFacts { parsed, stamps }`. The cell plan, the reveal functions and `render_runs` read the bundle. The store `RowLooks` owns the table `RowStamps`, one `ViewStamps` per row. It renumbers that table across a change in the line count, and its write methods report the rows that changed. Those rows become candidates of the existing compare-and-report rule.

**Tech Stack:** Rust, the `kimun-notes` crate (`tui/`), criterion benches.

**Spec:** Two amendments of 2026-12-09. The first is "the store owns the view stamps" in `design/adr/0078-one-row-look-store-decides-which-rows-to-lay-out-again.md`. The second is "the plan reads row facts" in `design/adr/0076-one-cell-plan-decides-what-each-character-draws.md`. The terms "View stamp" and "Row facts" are in `CONTEXT.md`.

## Global Constraints

- The decisions 1 to 5 of the ADR 0078 amendment and the ADR 0076 amendment are decided. Do not change them.
- The write order stays: footnote stamps first, then the tables are measured, because measuring reads the footnote stamps.
- The oracle (`display/oracle.rs`), both fuzz variants and the store tests stay green after every task, with the same `KNOWN_SHARED_FAILURES` list.
- Speed gate: the new bench `footnote_renumber_5000_lines` (Task 1) gets clearly faster than its baseline at eb7f832e. If it does not, the developer stops and reports why. Every other gated bench in `tui/benches/editor_parse.rs` stays within 5% of the baseline, `footnote_insert_5000_lines` included.
- The ADR 0078 amendment named `footnote_insert_5000_lines` as the bench that must get faster. A one-line amendment fix in the same section now names `footnote_renumber_5000_lines`. The planner made that edit on 2026-12-09.
- If a visible change improves speed, usability or correctness, it is allowed. Other visible changes are bugs. It must be named in the ADR 0078 amendment list, covered by a test, and reported at its commit point. No such change is planned.
- Out of scope: the walk over every row in footnote stamping, the walk over every row in table stamping, the double `tables.rebuild`, and candidate 3.
- The desktop app paints the runs from `EditorDisplay::frame` only, so its code does not change.
- Branch `view-stamps` from `tables` at eb7f832e, in the worktree `.claude/worktrees/view-stamps`. Use your own cargo target dir outside `/tmp`, for example `CARGO_TARGET_DIR=$HOME/.cache/kimun-view-stamps-target`. Do not share it with another checkout.
- Run clippy and the tests through `rtk proxy`. Use `--lib` for the TUI tests and `--bin kimun-gui` for the desktop tests.
- The user makes every commit. The developer stops at each commit point and reports.

## Review Focus

1. A row that stops being a table row, for example after a blank row splits a table. Before this change, the parse dropped its grid stamp. Now the stamp stays in the store, so table stamping must clear it. Task 3 tests it.
2. A full parse with no change in the line count (a fence typed far above). The old stamps stay in the store, and the walks must correct every row that changed. The oracle and the fuzz cover it. Task 3 adds one named test.
3. A row insert or delete above stamped rows. The stamps follow their rows. Task 3 tests a grid and a footnote number below an inserted row.
4. A footnote number that grows from 9 to 10 in a table cell. The table is measured again, and only its rows lay out again. Task 4 tests it.
5. A facet chunk that gets a new footnote source. The rows change on the call, with no update between, as image lines do. Task 4 tests it with the oracle.

## File structure

- Create `tui/src/logic/editor/markdown/stamps.rs`: `ViewStamps`, `RowFacts`, the footnote stamp builder and the stamp readers.
- Create `tui/src/logic/editor/display/row_stamps.rs`: `RowStamps`, the per-row table that the store owns, with its renumbering and its write methods.
- Modify `tui/src/logic/editor/markdown/mod.rs`: `ParsedLine` loses its stamps and the stamp methods.
- Modify `tui/src/logic/editor/markdown/cell_plan.rs`, `reveal.rs`, `runs.rs`: the readers take `RowFacts`.
- Modify `tui/src/logic/editor/display.rs`, `display/row_looks.rs`, `display/tables.rs`, `display/oracle.rs`: the writers and the display readers.
- Modify the callers outside the display: `components/text_editor/markdown/spanner.rs`, `components/text_editor/markdown_style.rs`, `tui/tests/editor_render_snapshots.rs`.

---

### Task 1: Worktree and speed baseline

- [ ] **Step 1: Make the worktree and the branch**

```bash
git worktree add .claude/worktrees/view-stamps -b view-stamps eb7f832e
```

Expected: the worktree is on `view-stamps` at eb7f832e. Set `CARGO_TARGET_DIR` as the Global Constraints say, in every later command.

- [ ] **Step 2: Add the renumber bench**

In `tui/benches/editor_parse.rs`, add `fn bench_footnote_renumber_5000_lines(c: &mut Criterion)` next to `bench_footnote_insert_5000_lines`, in the same style, and add it to `criterion_group!`. It uses `make_footnote_buffer()` and `warmed_view` with the cursor on row 0. The timed edit appends ` [^new]` to row 0, with `note_damage(0..1, 0)` and revision 2. The new marker comes first, so every later number grows by one. The numbers 9 and 99 then grow a digit on rows far from the edit, so the code at eb7f832e takes the far-change full rebuild. A doc comment says this. Change no other code in this task.

Run: `rtk proxy cargo bench -p kimun-notes --bench editor_parse --no-run`
Expected: builds.

- [ ] **Step 3: Take the speed baseline**

Before any other code change, run:

```bash
cargo bench -p kimun-notes --bench editor_parse -- --save-baseline view-stamps-base
```

Expected: criterion saves the baseline `view-stamps-base`. Record the times of `footnote_renumber_5000_lines`, `footnote_insert_5000_lines`, every `full_view_update_*` bench, the `typing` and `newline` group, `keystroke_in_table_300_rows`, `frame_mixed_markdown_80x40`, `frame_table_80x40` and `clicks_mixed_markdown_80x40`.

- [ ] **Step 4: Record the test count**

Run: `rtk proxy cargo test -p kimun-notes --lib`
Expected: all pass. Record the pass count.

- [ ] **Step 5: Commit point**

The user commits the new bench. Suggested message: `bench: renumber every footnote of a long note`.

### Task 2: Row facts (slice a)

The readers switch to `RowFacts`. The stamps still live on `ParsedLine`, in one field of the new type. No behavior changes.

**Files:**
- Create: `tui/src/logic/editor/markdown/stamps.rs`
- Modify: `markdown/mod.rs`, `cell_plan.rs`, `reveal.rs`, `runs.rs`, every caller listed in File structure

**Interfaces:**
- Produces in `markdown/stamps.rs`, exported from `markdown`:

```rust
/// The view stamps of one row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewStamps {
    grid: Option<TableGrid>,
    footnotes: Vec<FootnoteNumber>,
}
impl ViewStamps {
    pub const EMPTY: ViewStamps;                       // no grid, no numbers
    pub(crate) fn grid(&self) -> Option<&TableGrid>;
    pub(crate) fn set_grid(&mut self, grid: Option<TableGrid>) -> bool;      // changed
    pub(crate) fn footnotes(&self) -> &[FootnoteNumber];
    pub(crate) fn set_footnotes(&mut self, parsed: &ParsedLine, line: &str,
                                numbers: &[(usize, usize)]) -> StampChange;
    pub(crate) fn shows_content(&self, parsed: &ParsedLine, pos: usize) -> bool;
    pub(crate) fn glyph_at(&self, pos: usize) -> Option<char>;
    pub(crate) fn stamp_start_at_slot(&self, pos: usize) -> Option<usize>;
}

/// Everything that decides what each character of one row draws as.
#[derive(Debug, Clone, Copy)]
pub struct RowFacts<'a> {
    pub parsed: &'a ParsedLine,
    pub stamps: &'a ViewStamps,
}
impl<'a> RowFacts<'a> {
    /// A row with no view stamps: a test, or a caller with no display.
    pub fn unstamped(parsed: &'a ParsedLine) -> Self;
}
```

- `StampChange`, `FootnoteNumber`, `footnote_stamp` and the readers `stamp_at`, `shows_content`, `glyph_at` and `stamp_start_at_slot` move from `markdown/mod.rs` into `stamps.rs`. The bodies stay the same. `set_footnotes` keeps the return rule of today's `set_footnote_numbers`.
- During this task only, `ParsedLine` has one field `stamps: ViewStamps` in place of `footnote_numbers` and `table_grid`, and the accessors `pub(crate) fn stamps(&self) -> &ViewStamps` and `stamps_mut`. `RowFacts::of_line(parsed)` borrows them. Task 3 removes all three.
- The new signatures: `RowPlan::new(line, facts: RowFacts<'a>, caret, force_raw)`, `RowPlan::flat(line, facts)`, the five functions in `reveal.rs` and `render_runs` take `facts: RowFacts<'_>` in place of `parsed: &ParsedLine`. The `RowPlan.parsed` field becomes `facts: RowFacts<'a>`, and `GridPlan::new` and the inner walks read `facts`.

- [ ] **Step 1: Write the failing stamp tests in `stamps.rs`**

Move the stamp tests to `stamps.rs` and rewrite them against `ViewStamps`. They now live in `runs.rs`, about lines 1250 to 1290, and in `cell_plan.rs`, about lines 1505 to 1565. Add:

```rust
#[test] fn an_unstamped_row_shows_its_content_as_the_parse_says()
#[test] fn the_same_numbers_again_report_no_change()        // StampChange::None
#[test] fn a_digit_of_the_same_width_reports_glyphs()       // [^1] 3 -> 4: StampChange::Glyphs
#[test] fn a_number_that_grows_a_digit_reports_slots()      // 9 -> 10: StampChange::Slots
```

- [ ] **Step 2: Run them and see them fail to compile**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown::stamps`
Expected: FAIL, `ViewStamps` not found.

- [ ] **Step 3: Move the types and switch the readers**

Switch every reader and caller. Each test helper that builds a stamped line now builds a `ViewStamps` and passes `RowFacts { parsed, stamps }`. These helpers sit in `cell_plan.rs`, about lines 891 to 908 and 1340 to 1360, and in `runs.rs`, about lines 529, 707 and 1158. Callers with no display pass `RowFacts::unstamped`.

- [ ] **Step 4: Run the suite and the gates**

```bash
rtk proxy cargo test -p kimun-notes --lib
cargo fmt --all -- --check
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
```

Expected: the Task 1 pass count plus the new stamp tests, and no warnings.

- [ ] **Step 5: Commit point**

Suggested message: `refactor: the cell plan reads row facts`.

### Task 3: The store owns the stamps (slice b)

The stamps move into the store. A far footnote width change still forces a full change in this task, so the behavior stays the same.

**Files:**
- Create: `tui/src/logic/editor/display/row_stamps.rs`
- Modify: `markdown/mod.rs`, `markdown/parsed_buffer.rs`, `display.rs`, `display/row_looks.rs`, `display/tables.rs`, `display/oracle.rs`

**Interfaces:**
- Produces in `display/row_stamps.rs`:

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct RowStamps { rows: Vec<ViewStamps> }
impl RowStamps {
    pub fn row(&self, row: usize) -> &ViewStamps;       // ViewStamps::EMPTY past the end
    /// Follow an edit of `rows` (new numbering) with `delta` more rows. The
    /// new rows of the edit get empty stamps. With delta 0 nothing moves.
    pub fn follow_edit(&mut self, rows: &Range<usize>, delta: isize, row_count: usize);
    /// A change with no known edit: every row starts with empty stamps.
    pub fn reset(&mut self, row_count: usize);
    pub fn set_grid(&mut self, row: usize, grid: Option<TableGrid>) -> bool;
    pub fn set_footnotes(&mut self, row: usize, parsed: &ParsedLine, line: &str,
                         numbers: &[(usize, usize)]) -> StampChange;
    /// The rows that hold a grid stamp now, in order.
    pub fn grid_rows(&self) -> impl Iterator<Item = usize> + '_;
    /// The rows that hold footnote numbers now, in order.
    pub fn footnote_rows(&self) -> impl Iterator<Item = usize> + '_;
}
```

- `RowLooks` gains the field `stamps: RowStamps` with `pub(super) fn stamps(&self) -> &RowStamps` and `pub(super) fn stamps_mut(&mut self) -> &mut RowStamps`. `RowLooks::look` reads the no-wrap flag from `self.stamps.row(row).grid()`, and the mask from `visible_positions_with` with the row's `RowFacts`.
- `EditorDisplay` gains `fn facts(&self, row: usize) -> RowFacts<'_>`, built from the parse and `self.looks.stamps()`. Every display reader uses it.
- `TableState::stamp(&mut self, stamps: &mut RowStamps, cursor_row: usize) -> Vec<usize>`. It clears the grid of each row in `stamps.grid_rows()` that no grid table covers now.
- `TableState::rebuild` and `patch` take `stamps: &RowStamps`, because measuring reads the footnote stamps through `RowPlan::flat`.
- `ParsedLine` loses `stamps`, `stamps()` and `stamps_mut()`. `ParseState::buf_mut` gets `#[cfg(test)]`.

- [ ] **Step 1: Write the failing tests**

In `row_stamps.rs`:

```rust
#[test] fn a_row_insert_moves_the_stamps_below_it()
#[test] fn a_row_delete_drops_the_stamps_of_the_deleted_row()
#[test] fn an_edit_with_no_line_change_keeps_every_stamp()
#[test] fn a_reset_clears_every_stamp()
```

In `display.rs` tests, each ending with `assert_fresh_view`:

```rust
#[test] fn a_blank_row_that_splits_a_table_clears_the_grid_of_the_rows_below()
#[test] fn a_row_inserted_above_a_table_keeps_its_grid_on_the_moved_rows()
#[test] fn a_row_inserted_above_a_footnote_keeps_its_number_on_the_moved_row()
#[test] fn a_fence_typed_above_a_table_clears_its_grid()
    // a full parse with the same line count: the table rows become code
```

- [ ] **Step 2: Run them and see them fail to compile**

Run: `rtk proxy cargo test -p kimun-notes --lib row_stamps`
Expected: FAIL, `RowStamps` not found.

- [ ] **Step 3: Write `RowStamps` and move the writers**

- Gate 1 of `update_sized`: right after the parse, and before footnote stamping, call `follow_edit` with the reported edit and delta. If the line count changed with no reported edit, call `reset`. This is the order that decision 5 needs: the stamps are in the new numbering before anything writes them.
- `stamp_footnote_numbers` writes through `self.looks.stamps_mut().set_footnotes`. It clears a row in `footnote_rows()` that holds no footnote now. It still returns the far-change bool in this task.
- `update_sized` and `scroll_table_at` call `self.tables.stamp(self.looks.stamps_mut(), cursor_row)`.
- The oracle compares `looks.stamps()` with the fresh view's, in place of the per-row stamp compare. Its break tests write through `stamps_mut()`.

- [ ] **Step 4: Check that only tests write the parse**

Run: `/usr/bin/grep -rn "buf_mut" tui/src`
Expected: hits only in `#[cfg(test)]` code.

- [ ] **Step 5: Run the suite and the gates**

```bash
rtk proxy cargo test -p kimun-notes --lib
cargo fmt --all -- --check
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
KIMUN_FUZZ_SEEDS=100 rtk proxy cargo test -p kimun-notes --lib random_edits_on_a_mixed_note
```

Expected: all pass.

- [ ] **Step 6: Commit point**

Suggested message: `refactor: the row-look store owns the view stamps`.

### Task 4: Footnote rows in place of a full change (slice c)

**Files:**
- Modify: `display.rs`, `display/tables.rs`, `display/row_stamps.rs`

**Interfaces:**
- `fn stamp_footnote_numbers(&mut self, text: &Text, parsed: Option<&Range<usize>>) -> Vec<usize>` returns the rows whose stamp changed its slots (`StampChange::Slots`). A row with `StampChange::Glyphs` is not returned, because a digit of the same width needs no layout.
- `rebuild_footnotes` returns the same rows.
- `TableState::measure_rows(&mut self, parsed: &ParsedBuffer, stamps: &RowStamps, text: &Text, rows: &[usize])` measures again each table that holds one of `rows`.
- `set_footnote_source(&mut self, source) -> bool` keeps its signature and its return value. It no longer sets `full_rebuild_pending` or `last_layout_generation`.

- [ ] **Step 1: Write the failing tests in `display.rs`**

```rust
#[test] fn a_marker_added_far_above_renumbers_only_the_rows_that_change_width()
    // 9 markers, a 10th added at the top: the old 9th becomes 10. The
    // report holds the edit run and the row of that marker, not All.
    // assert_fresh_view passes.
#[test] fn a_digit_of_the_same_width_lays_out_nothing()
    // a marker added in the middle renumbers 3 -> 4 below it: those rows
    // are not laid out again (their visual lines are the same objects as
    // before), and assert_fresh_view passes
#[test] fn a_number_that_grows_in_a_table_cell_measures_the_table_again()
#[test] fn a_new_footnote_source_changes_the_rows_at_once()
    // set_footnote_source with a model whose numbers change width, then
    // assert_fresh_view with no update between
```

Add the speed lever as a test in `row_stamps.rs`:

```rust
#[test] fn the_same_numbers_on_a_row_outside_the_parse_skip_the_rebuild()
```

- [ ] **Step 2: Run them and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib footnote`
Expected: the new tests FAIL. The far marker test gets `All`.

- [ ] **Step 3: Use the rows**

- `update_sized`: the rows from `rebuild_footnotes` become candidates. Then `tables.measure_rows` with those rows runs before `tables.stamp`. The forced `TextChangeKind::Full` on a far change goes.
- `set_footnote_source` follows the shape of `set_image_lines`:
  1. Stamp the footnotes with the new source.
  2. Measure the tables of the returned rows again, and stamp the tables.
  3. Call `refresh` with those rows and the restamped grid rows as candidates.
  4. Call `apply`.
- `install_full_parse` keeps its full rebuild. A placeholder that becomes a real parse is a real full change.

- [ ] **Step 4: Add the speed lever**

`RowStamps::set_footnotes` keeps the `(start, number)` pairs that it last built each row from. Some rows lie outside the parsed range of this update and have the same pairs. For such a row, it returns `StampChange::None` before it reads the row text or builds the stamp. The row text is the same outside the parsed range, so the stamp is the same. The walk over every row stays (out of scope). Only the work per row gets smaller.

- [ ] **Step 5: Run the suite and the gates**

```bash
rtk proxy cargo test -p kimun-notes --lib
cargo fmt --all -- --check
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
KIMUN_FUZZ_SEEDS=100 rtk proxy cargo test -p kimun-notes --lib random_edits_on_a_mixed_note
```

Expected: all pass.

- [ ] **Step 6: Check the footnote bench early**

Run: `cargo bench -p kimun-notes --bench editor_parse -- footnote_ --baseline view-stamps-base`
Expected: `footnote_renumber_5000_lines` is clearly faster than the baseline, and `footnote_insert_5000_lines` is within 5%. If the renumber bench is not clearly faster, stop and report to the leader with a profile of the bench.

- [ ] **Step 7: Commit point**

Suggested message: `perf: a footnote number refreshes only its own rows`.

### Task 5: Gates, speed and closing notes (slice d)

**Files:**
- Modify: this plan, the section "Closing notes"

- [ ] **Step 1: Run the full gates**

```bash
cargo fmt --all -- --check
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
rtk proxy cargo test -p kimun-notes --lib
KIMUN_FUZZ_SEEDS=500 rtk proxy cargo test -p kimun-notes --lib random_edits_on_a_mixed_note
SOAK_CASES=2000 rtk proxy cargo test -p kimun-notes --lib an_incremental_splice_agrees -- --ignored
rtk proxy cargo test -p kimun-notes --test editor_render_snapshots
rtk proxy cargo test -p kimun-gui --bin kimun-gui
python3 .github/scripts/check-host-fs.py
```

Then run the logic-layer, design-records and agent-guidance checks as `.github/workflows/check.yml` runs them.
Expected: all pass. If one desktop test fails, run the desktop suite again before you debug. A known flake fails one random test in about a third of full runs.

- [ ] **Step 2: Compare the speed**

```bash
cargo bench -p kimun-notes --bench editor_parse -- --baseline view-stamps-base
```

Expected: `footnote_renumber_5000_lines` is clearly faster. No other gated bench is more than 5% slower, `footnote_insert_5000_lines` included.

- [ ] **Step 3: Write the closing notes**

Fill the section below with these facts:

- The bench times against the baseline, `footnote_renumber_5000_lines` first.
- The fuzz time in a debug build, and the deep-run time.
- Each function and field that went away.
- Anything that the amendments asked for and the code does not do.

- [ ] **Step 4: Commit point**

Suggested message: `docs: closing notes of the view stamps`.

## Closing notes

Written on 2026-12-09, after Task 5.

### Speed

The benches ran against the baseline `view-stamps-base` of Task 1. The machine load was below 2.0 at the start, but other work raised it to 3.5 during the full run. The benches near the limit ran a second time.

| Bench | Baseline | Now | Change |
|---|---|---|---|
| `footnote_renumber_5000_lines` | 3.653 ms | 1.533 ms | -58.0% |
| `footnote_insert_5000_lines` | 1.404 ms | 1.085 ms | -22.7% |
| `full_view_update_5000_lines_incremental` | 0.643 ms | 0.589 ms | -8.4% |
| `full_view_update_blockquotes_400_typing` | 0.061 ms | 0.050 ms | -17.9% |
| `full_view_update_heavy_lists_571_typing` | 0.081 ms | 0.072 ms | -10.6% |
| `full_view_update_5000_lines_first_parse` | 4.920 ms | 4.876 ms | -0.9% (second run, +4.2% in the first) |
| `keystroke_in_table_300_rows` | 3.162 ms | 3.279 ms | +3.7% (second run, +4.3% in the first) |

Every other bench changed by less than 4%. No bench is more than 5% slower. `keystroke_in_table_300_rows` was slower in both runs, but it stayed inside the limit. The review found the cause: `TableState::stamp` walked every grid row on every frame, to clear a grid that no table holds. That walk now runs only after `rebuild` or `patch`, which alone change the spans. After that fix, the bench ran at 3.245 ms, +2.6% on the baseline. The load reached 2.7 during that run.

### Test times, debug build

- The default fuzz, `random_edits_on_a_mixed_note_match_a_fresh_view`: 1.95 s.
- `KIMUN_FUZZ_SEEDS=500`: 81.9 s.
- The deep run, `SOAK_CASES=2000` on `an_incremental_splice_agrees`: 2.78 s.

### What went away

- The fields `footnote_numbers` and `table_grid` of `ParsedLine`, with `footnote_numbers()`, `set_footnote_numbers()`, `table_grid()` and `set_table_grid()`. The stamps live in `RowStamps`, owned by `RowLooks`.
- The interim field `ParsedLine::stamps`, with `stamps()`, `stamps_mut()` and `RowFacts::of_line`. Task 2 added them and Task 3 removed them.
- The `std::mem::take` of the stamps in the footnote writer.
- `ParseState::buf_mut` outside tests. Only the break tests of the oracle use it now.
- The forced `TextChangeKind::Full` when a far footnote number changes width.
- `full_rebuild_pending` in `set_footnote_source`. Only `install_full_parse` still sets it.
- The `&mut [ParsedLine]` argument of `TableState::stamp`. It takes `&mut RowStamps` now.

### What the amendments asked for and the code does not do

- The spanner keeps its `&ParsedLine` interface and passes `RowFacts::unstamped`. The spanner reads no stamp, so its output is the same.
- Footnote stamping returns only the rows whose stamp changed its slots. A row whose digit changed with the same width is not a candidate. It draws again, because the frame reads the digits from the stamp each time. Decision 4 asks for this.
- The three items that the amendment names as out of scope stay as they are.

### Known limits of the incremental parse

The skip list `KNOWN_SHARED_FAILURES` names two known limits of the incremental parse: a repeated footnote label, and an empty list item left by a delete. The review of 2026-12-09 found a third, with the message `row N content_vis diverge`.

- A fuzz variant with more footnotes failed on 33 of 800 seeds. It adds markers in table cells and pastes of repeated labels.
- Most of the 33 fail with `elem_index diverge`, 2 with `lazy_depth differ` and 9 with `content_vis diverge`.
- All 33 fail at the same step, with the same message, on the base 1e114483. So none comes from this change.
- The likely trigger of `content_vis diverge` is the pastes of repeated labels.
- The stock fuzz at 800 seeds fails on the 12 seeds of the skip list and on seeds 511, 530, 634 and 705. All four fail with `elem_index diverge`, as on the base.

Each early parse failure stops its seed. So a deep run can miss a later stamp fault in the same seed.

### Other notes

- A placeholder parse clears every footnote stamp and returns those rows as candidates. The plan did not name this case. Before, a placeholder had no stamps, because each parse made new lines.
- `stamp_footnote_numbers` takes an enum `ChangedText { All, Only(range), Nothing }` in place of `Option<&Range<usize>>`. The source change needs "no row changed text", so that the skip of unchanged rows also works there.
- The skip of unchanged rows runs in the display, before it reads the row text. The plan put it in `RowStamps::set_footnotes`.
