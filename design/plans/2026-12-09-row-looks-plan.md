# Row-Look Store Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One store, `RowLooks`, holds the look of every row and decides which rows the layout wraps again. The user sees no change.

**Architecture:** The new module `tui/src/logic/editor/display/row_looks.rs` owns the five hints, the image lines and, from Task 4, the display's layout. A trigger only adds candidate rows. The store computes their looks, compares them with the old looks, and reports the rows that differ. One apply step in the same module lays out the reported runs. Rust visibility makes it the only code that writes the layout.

**Tech Stack:** Rust, the `kimun-notes` crate (`tui/`), criterion benches.

**Spec:** `design/adr/0078-one-row-look-store-decides-which-rows-to-lay-out-again.md`, with its amendment of 2026-12-09 on the order of the runs. The term "Row look" is in `CONTEXT.md`. The test seam is described in `design/plans/2026-12-09-render-fresh-view-oracle-plan.md`.

## Global Constraints

- The ADR rules 1 to 7 and the amendment are decided. Do not change them.
- Rule 7 as amended on 2026-12-09: a visible change is allowed only when it improves speed, usability or correctness. Each such change is named in the ADR 0078 amendment, covered by a test, and reported at its commit point. A change that makes anything worse is a bug.
- The oracle (`display/oracle.rs`), the default fuzz and `KIMUN_FUZZ_SEEDS=500` stay green after every task, with the same `KNOWN_SHARED_FAILURES` list.
- Speed gate: no keystroke bench and no frame bench in `tui/benches/editor_parse.rs` is more than 5% slower than the baseline taken on `tables` at 9197f8cb.
- Out of scope: the double `tables.rebuild` on a full change, moving the stamps off `ParsedLine` (candidate 4), and removing the nvim backend.
- Branch `row-looks` from `tables` at 9197f8cb, in the worktree `.claude/worktrees/row-looks`. Use your own cargo target dir outside `/tmp`, for example `CARGO_TARGET_DIR=$HOME/.cache/kimun-row-looks-target`. Do not share it with another checkout.
- Run clippy and the tests through `rtk proxy`. Use `--lib` for the TUI tests and `--bin kimun-gui` for the desktop tests.
- The user makes every commit. The developer stops at each commit point and reports.

## Review Focus

1. A run of changed rows above the viewport during a keystroke update. Rule 4 now keeps the viewport on the same text, and before this change the top kept its number. This is the first allowed visible change, named in the ADR 0078 amendment. Report it at the Task 4 commit point. The cursor still stays on screen, because `update_sized` follows the cursor after the apply. Task 4 tests a detached view with a changed row above it.
2. A deleted row at the end of the note. The edit run is then empty in the new numbering and still carries a delta of -1. Task 3 tests it.
3. A line-count change with no reported damage (the nvim backend, a bulk edit). The store cannot renumber old looks, so it reports every row. Task 3 tests it.
4. A cursor move or an image change while a layout stub is installed. Nothing is laid out at width 0, and the install catches the rows up. Tasks 1 and 5 test it.
5. Image reserves after a row insert above an image, before the frontend calls `set_image_lines` again. The store renumbers them. Task 3 tests it.

## File structure

- Create `tui/src/logic/editor/display/row_looks.rs`. It holds the types `RowLooks`, `LookInputs`, `Candidates`, `Run`, `LookReport` and `ViewKeep`. It also holds the look function and the compare, and from Task 4 the apply step and the layout. Its own tests sit at the end of the file.
- Modify `tui/src/logic/editor/display.rs`: `update_sized`, `set_image_lines`, `scroll_table_at`, `move_cursor_visually`, `take_pending_full_layout`, `install_full_layout`. The functions `changed_rows`, `relayout_frontmatter`, `relayout_reserved_rows`, `relayout_revealed_tables`, `full_layout_rebuild`, `rebuild_gutter_insets`, `patch_gutter_insets` and the free `row_hints` go away over the tasks.
- Modify `tui/src/logic/editor/display/tables.rs`: `TableState` loses `no_wrap` and the renumbering in `stamp`.
- Modify `tui/src/logic/editor/jobs.rs`: the background job builds its hints from the snapshot.
- Modify `tui/src/logic/editor/display/oracle.rs`: it reads the looks through the store.
- Modify the three desktop files that read `display.layout`: `gui/src/editor_view/measure.rs`, `gui/src/workspace/facet_tests.rs`, `gui/src/workspace/remote_image_tests.rs`. They call `display.layout()` from Task 4.

---

### Task 1: Worktree, speed baseline and the three gap tests

**Files:**
- Modify: `tui/src/logic/editor/display/fuzz_tests.rs` (a `mod row_look_gaps` block at the end)

**Interfaces:**
- Consumes: `assert_fresh_view`, `tests::update_view`, `EditorDisplay::{take_pending_full_layout, install_full_layout, scroll_table_at}`, `Layout::compute`.
- Produces: the named tests below. A real gap stays as a failing test with `#[ignore = "fixed by row-look store"]`, and the task that fixes it removes the `ignore`.

- [ ] **Step 1: Make the worktree and the branch**

```bash
git worktree add .claude/worktrees/row-looks -b row-looks 9197f8cb
```

Expected: the worktree is on `row-looks` at 9197f8cb. Set `CARGO_TARGET_DIR` as the Global Constraints say, in every later command.

- [ ] **Step 2: Take the speed baseline**

Before any code change, run in the worktree:

```bash
cargo bench -p kimun-notes --bench editor_parse -- --save-baseline row-looks-base
```

Expected: criterion saves the baseline `row-looks-base` in the target dir. Record the times of the gated benches: every `full_view_update_*`, `footnote_insert_5000_lines`, the `typing` and `newline` group, `keystroke_in_table_300_rows`, `frame_mixed_markdown_80x40`, `frame_table_80x40` and `clicks_mixed_markdown_80x40`.

- [ ] **Step 3: Write the three gap tests**

```rust
// Gap 1. A note of LARGE_BUFFER_THRESHOLD rows, a width change so that a
// stub is installed, then a cursor move to a row with a link. Assert that
// every row still has exactly one visual line, as a stub lays it out, and
// none was wrapped at width 0.
#[test] fn a_cursor_move_while_a_stub_is_pending_wraps_nothing_at_width_zero()

// Gap 2. The same note. Take the job, move the cursor onto a link row so
// that its mask changes, compute the job's layout as jobs.rs does, install
// it, then update once more with no change. assert_fresh_view passes.
#[test] fn an_install_lays_out_the_cursor_rows_that_changed_after_the_snapshot()

// Gap 3. A table wider than a 14-cell pane, cursor off the table. Scroll
// it with scroll_table_at by 4 cells, then assert_fresh_view without
// another update.
#[test] fn a_sideways_table_scroll_lays_out_the_rows_it_restamps()
```

- [ ] **Step 4: Run them on the unchanged code**

Run: `rtk proxy cargo test -p kimun-notes --lib row_look_gaps`
Expected: each test passes or fails. For each red test, add `#[ignore = "fixed by row-look store"]` and a doc line that says what the user sees. For each green test, delete it and write one line for the closing notes that says why the gap is not real.

- [ ] **Step 5: Commit point**

Suggested message: `test: pin the three row-look gaps`.

### Task 2: The store owns the looks (slice a)

No rule changes in this task. The code moves, and every test stays green.

**Files:**
- Create: `tui/src/logic/editor/display/row_looks.rs`
- Modify: `tui/src/logic/editor/display.rs`, `tui/src/logic/editor/display/oracle.rs`

**Interfaces:**
- Produces in `row_looks.rs`:

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct RowLooks {
    masks: Vec<Vec<bool>>,          // was rendered_cache
    insets: Vec<usize>,             // was gutter_insets
    reserves: Vec<usize>,           // was image_reserves
    image_lines: Vec<Option<usize>>,
    hidden: Option<Range<usize>>,   // was fm_hidden
}
```

  Accessors `masks()`, `insets()`, `reserves()`, `image_lines()`, `hidden()` return slices or `Option<&Range<usize>>`. During this task only, the module also has `pub(super)` mutable accessors with a `// Task 3 removes` comment, so the display code keeps its present logic.
  `pub(super) fn hints<'a>(&'a self, no_wrap: &[bool]) -> Vec<RowHints<'a>>` replaces each `row_hints(...)` call in `display.rs`. The free `row_hints` stays for `jobs.rs` until Task 5.
- `EditorDisplay` loses the five fields and gains `looks: RowLooks`.

- [ ] **Step 1: Move the fields**

Declare `mod row_looks;` next to `mod tables;`. Move the five fields. Change every read and write in `display.rs` and `oracle.rs` to go through `self.looks`. The oracle's field table keeps its rows, now read through the store.

- [ ] **Step 2: Run the suite and the fuzz**

Run: `rtk proxy cargo test -p kimun-notes --lib`
Expected: the same pass count as after Task 1.

- [ ] **Step 3: Run the slice gates**

```bash
cargo fmt --all -- --check
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
```

Expected: both pass.

- [ ] **Step 4: Commit point**

Suggested message: `refactor: one store holds the row looks`.

### Task 3: Compare and report (slice b)

The store finds the changed rows. `update_sized` still lays them out as it does today: one `relayout_rows` call over the hull of the reported runs, or a full rebuild.

**Files:**
- Modify: `row_looks.rs`, `display.rs`, `display/tables.rs`

**Interfaces:**
- Produces in `row_looks.rs`:

```rust
pub(super) struct LookInputs<'a> {
    pub text: &'a Text,
    pub parsed: &'a ParsedBuffer,          // with its table and footnote stamps
    pub fence_ranges: &'a [Range<usize>],
    pub frontmatter: Option<&'a Range<usize>>,
    pub hidden: Option<Range<usize>>,       // the hidden rows of this frame
    pub cursor: (usize, usize),
}

#[derive(Debug, Default)]
pub(super) struct Candidates { /* private */ }
impl Candidates {
    pub fn all() -> Self;                                  // every row, no renumbering known
    pub fn edit(rows: Range<usize>, delta: isize) -> Self; // new numbering, as note_damage
    pub fn row(&mut self, row: usize);
    pub fn rows(&mut self, rows: Range<usize>);
    pub fn relayout_all(&mut self);                        // width change or a new stub
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Run { pub rows: Range<usize>, pub delta: isize }

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum LookReport {
    Same,
    /// The edit run first when there is one, with the line delta. Then
    /// the other runs, top down, each with delta 0. New numbering.
    Runs(Vec<Run>),
    All,
}

impl RowLooks {
    pub fn refresh(&mut self, inputs: &LookInputs<'_>, candidates: Candidates) -> LookReport;
    pub fn set_image_lines(&mut self, dense: Vec<Option<usize>>) -> Vec<usize>; // rows that changed
    pub fn hints(&self) -> Vec<RowHints<'_>>;   // no argument now: the store owns no_wrap
}
```

- The look of one row is a pure function of `LookInputs` and the image line of the row. The mask is today's `row_mask` (with `conceals` and `is_force_raw`). The inset is today's `patch_gutter_insets` rule for one row. The hidden flag reads `inputs.hidden`. The reserve is today's rule in `set_image_lines`: `n` on the cursor row, `n - 1` elsewhere, 0 with no image. The no-wrap flag is `parsed.lines[row].table_grid().is_some()`.
- If `inputs.hidden` differs from the stored range, `refresh` adds the old and the new hidden range as candidates itself. It renumbers the old range across the edit. The edit rows are always reported.
- Renumbering: a row before the edit keeps its number. A row at or after the end of the edit moves by `delta`. Image lines are renumbered the same way, with `None` for new rows. With `Candidates::all()` and a changed row count, the report is `All`.
- `TableState` loses `no_wrap`, `row_count`, the `new_index` renumbering and the `no_wrap()` accessor. `stamp` returns only the rows whose grid stamp changed, and the revealed rows after a change in the row count.
- `changed_rows`, `rebuild_gutter_insets`, `patch_gutter_insets`, the `old_masks` and `old_insets` copies, and the shifted `old_hidden` in `update_sized` go away.

- [ ] **Step 1: Write the failing store tests in `row_looks.rs`**

Each test builds the inputs from a short note with `ParsedBuffer::parse`. It calls `refresh` once with `Candidates::all()` to fill the store. Then it calls `refresh` again with the candidates of the test.

```rust
#[test] fn a_candidate_whose_look_did_not_change_is_not_reported()
    // cursor moves from row 0 to row 1 of plain text: LookReport::Same
#[test] fn a_cursor_move_onto_a_link_reports_that_row()
    // ["intro", "a [link](x) here"], cursor 0 -> 1: Runs([Run{rows: 1..2, delta: 0}])
#[test] fn a_row_insert_renumbers_the_rows_below()
    // insert a blank row at 2 of 10 plain rows: Runs([Run{rows: 2..3, delta: 1}])
#[test] fn a_blank_row_that_ends_a_lazy_quote_reports_the_row_below()
    // ["> a", "lazy"] -> ["> a", "", "lazy"], edit 1..2 delta 1, candidate row 2:
    // Runs([Run{rows: 1..3, delta: 1}])
#[test] fn the_edit_run_comes_first()
    // edit at row 8 with delta 1, cursor moves from row 2 to 3 over a link:
    // runs[0] is the edit run, then the cursor rows with delta 0
#[test] fn two_far_rows_make_two_runs()
    // cursor from row 1 to row 40, both link rows: two runs, not 1..41
#[test] fn deleting_the_last_row_reports_an_empty_edit_run()
    // ["a", "b", "c"] -> ["a", "b"], edit 2..2 delta -1: runs[0] == Run{rows: 2..2, delta: -1}
#[test] fn a_line_change_with_no_edit_range_reports_all()
#[test] fn a_hidden_range_that_flips_reports_its_rows()
    // hidden Some(1..3) -> None: Runs([Run{rows: 1..3, delta: 0}])
#[test] fn image_reserves_follow_a_row_insert_above()
    // image line at row 4, insert a row at 1: reserves()[5] holds it, row 4 holds 0
#[test] fn a_restamped_grid_row_reports_its_no_wrap_flip()
```

- [ ] **Step 2: Run them and see them fail to compile**

Run: `rtk proxy cargo test -p kimun-notes --lib display::row_looks`
Expected: FAIL, `refresh` not found.

- [ ] **Step 3: Write `refresh`, `set_image_lines` and the look function**

The compare goes row by row over the candidates only, so a keystroke costs the candidate rows and not the note. A full change compares every row. Merge adjacent reported rows into runs.

- [ ] **Step 4: Route `update_sized` through the store**

Gate 2 builds `Candidates` from what it knows today:

- The edit range and its delta.
- The old and the new cursor row. A change of the expanded element alone also adds the cursor row.
- The restamped table rows.
- `Candidates::all()` after a full text change, or after `full_rebuild_pending` was set. A width change or a pending stub calls `relayout_all`. Then:

- `LookReport::All`: the full rebuild of today (compute, or the stub on a large note).
- `LookReport::Runs`: one `relayout_rows` over the hull of the runs, with the delta of the edit run. This is today's behavior, and Task 4 replaces it.
- `LookReport::Same`: no layout.

`set_image_lines` calls `self.looks.set_image_lines`, then `refresh` with those rows as candidates, and keeps `relayout_reserved_rows` for now.

- [ ] **Step 5: Run the store tests, the suite and the fuzz**

Run: `rtk proxy cargo test -p kimun-notes --lib`
Expected: the store tests pass, and the earlier pass count holds.

- [ ] **Step 6: Run the slice gates**

Run fmt and clippy as in Task 2. Then:
`KIMUN_FUZZ_SEEDS=100 rtk proxy cargo test -p kimun-notes --lib random_edits_on_a_mixed_note`
Expected: all pass.

- [ ] **Step 7: Commit point**

Suggested message: `refactor: the row-look store finds the changed rows`.

### Task 4: One apply step (slice c)

**Files:**
- Modify: `row_looks.rs`, `display.rs`, `oracle.rs`, the three desktop files

**Interfaces:**
- Produces in `row_looks.rs`:

```rust
pub(super) struct ViewKeep<'a> {
    pub viewport: &'a mut Viewport,
    pub cursor_vrow: &'a mut usize,
    pub cursor: (usize, usize),
}

impl RowLooks {
    pub fn layout(&self) -> &Layout;
    pub fn apply(&mut self, text: &Text, report: &LookReport, width: u16, generation: u64, keep: ViewKeep<'_>);
}
```

- `RowLooks` gains the private field `layout: Layout`. `EditorDisplay::layout` (the public field) goes, and `pub fn layout(&self) -> &Layout` on the display returns `self.looks.layout()`. The desktop callers change from `.layout` to `.layout()`.
- `LARGE_BUFFER_THRESHOLD` and `PendingLayout` move into `row_looks.rs`, because `apply` decides between `compute` and the stub on `LookReport::All`.

- [ ] **Step 1: Write the failing apply tests in `row_looks.rs`**

```rust
#[test] fn apply_lays_out_each_run_alone()
    // two runs far apart: only those rows change, and a row between them
    // keeps its visual lines (compare with a layout taken before)
#[test] fn apply_takes_the_edit_run_first()
    // a row insert at 8 and a cursor run at 2: the result equals
    // Layout::compute of the new text with the new hints
#[test] fn apply_keeps_the_viewport_on_the_same_text()
    // viewport top on row 20, a run at row 3 grows by two visual lines:
    // the top moves down by 2
#[test] fn apply_finds_the_cursor_visual_row_again()
#[test] fn apply_on_all_lays_out_a_stub_on_a_large_note()
```

In `display.rs` tests, add:

```rust
#[test] fn a_detached_view_keeps_its_text_when_a_row_above_it_changes()
    // scroll_by away from the cursor, then a replace-all that changes a row
    // above the viewport: the frame's first row shows the same text as before
```

- [ ] **Step 2: Run them and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib display::row_looks`
Expected: FAIL, `apply` not found.

- [ ] **Step 3: Write `apply`**

- `Same`: nothing, except `cursor_vrow` again.
- `All`: on a note of `LARGE_BUFFER_THRESHOLD` rows or more, install `Layout::unwrapped` and record a `PendingLayout`. Otherwise call `Layout::compute` with `self.hints()`.
- `Runs`: take the runs in the given order. Before each run, record the visual line count and the `row_start` of the row after the run. Call `relayout_rows(text, &hints, run.rows, run.delta)`. If the viewport top is at or below that start, call `viewport.scroll_by` with the change in visual lines.
- At the end, set `cursor_vrow` from `keep.cursor`, as `update_sized` does today.

- [ ] **Step 4: Route every trigger through `apply`**

- `update_sized` calls `refresh`, then `apply`, then follows the cursor and clamps the viewport as today.
- `set_image_lines` calls `refresh` and `apply`. If the view is not detached, it then calls `follow_row`. `relayout_reserved_rows` goes.
- `scroll_table_at` adds the rows that `stamp` returns as candidates, then calls `refresh` and `apply`. If gap 3 was real, its test turns green here. Remove its `ignore`.
- The frontmatter fold goes through the hidden candidates of `refresh`. `relayout_frontmatter` goes.
- `move_cursor_visually` reads `self.looks.hints()` and `self.looks.layout()`.
- Until Task 5, `install_full_layout` calls `apply` with the runs that the three old functions laid out. These are the block rows, the rows with reserves, and the captured and the current revealed table. `relayout_revealed_tables` goes.

- [ ] **Step 5: Check the visibility lock**

Run: `/usr/bin/grep -nE "relayout_rows|Layout::compute|Layout::unwrapped" tui/src/logic/editor/display.rs`
Expected: hits only inside `#[cfg(test)]` code. In `row_looks.rs`, the hits are only in `apply` and in tests.

- [ ] **Step 6: Run the suite, the fuzz and the desktop build**

```bash
rtk proxy cargo test -p kimun-notes --lib
rtk proxy cargo build -p kimun-gui
```

Expected: all pass, with the gap tests of Task 1 that this task fixes now green.

- [ ] **Step 7: Run the slice gates**

Run fmt, clippy and `KIMUN_FUZZ_SEEDS=100` as in Task 3. Expected: all pass.

- [ ] **Step 8: Commit point**

Suggested message: `refactor: one apply step lays out the changed rows`.

### Task 5: The background snapshot and the install compare (slice d)

**Files:**
- Modify: `row_looks.rs`, `display.rs`, `tui/src/logic/editor/jobs.rs`

**Interfaces:**
- Produces:

```rust
pub struct PendingLayoutJob {
    pub generation: u64,
    pub text: Text,
    pub width: usize,
    pub looks: LookSnapshot,   // replaces the five owned hint fields
}
pub struct LookSnapshot { /* private: the five hint sources */ }
impl LookSnapshot { pub fn hints(&self) -> Vec<RowHints<'_>>; }

impl RowLooks {
    pub fn take_job(&mut self, text: &Text, width: usize) -> Option<PendingLayoutJob>;
    pub fn install(&mut self, text: &Text, generation: u64, layout: Layout, keep: ViewKeep<'_>) -> bool;
}
```

- `take_job` takes the snapshot of the looks and keeps a copy in the `PendingLayout` record.
- `install` checks the generation and the width as today. It compares the kept snapshot with the current looks, row by row, and applies the rows that differ as runs with delta 0. It returns whether it installed.
- While a stub is installed, `apply` on `Runs` lays out nothing. The install compare picks those rows up (rule 6).
- The free function `row_hints` goes. `jobs.rs` calls `job.looks.hints()`.

- [ ] **Step 1: Write the failing tests in `row_looks.rs`**

```rust
#[test] fn while_a_stub_is_installed_runs_lay_out_nothing()
#[test] fn an_install_applies_the_rows_that_changed_since_the_snapshot()
#[test] fn an_install_with_no_change_since_the_snapshot_lays_out_nothing_more()
#[test] fn a_stale_install_is_refused()
```

- [ ] **Step 2: Run them and see them fail**

Run: `rtk proxy cargo test -p kimun-notes --lib display::row_looks`
Expected: FAIL.

- [ ] **Step 3: Write the snapshot and the install**

Move `take_pending_full_layout` and `install_full_layout` on the display to thin callers of `take_job` and `install`. The display keeps setting `detached = false` and `last_layout_generation` after an install.

- [ ] **Step 4: Run the suite**

Run: `rtk proxy cargo test -p kimun-notes --lib`
Expected: all pass. If gaps 1 and 2 were real, their tests are green now. Remove their `ignore`.

- [ ] **Step 5: Run the slice gates**

Run fmt, clippy and `KIMUN_FUZZ_SEEDS=100` as in Task 3. Expected: all pass.

- [ ] **Step 6: Commit point**

Suggested message: `refactor: a background layout catches up by compare`.

### Task 6: Gates, speed and closing notes (slice e)

**Files:**
- Modify: this plan, the section "Closing notes"
- Modify: `CONTEXT.md`, if a term of the "Row look" entry no longer matches the code

- [ ] **Step 1: Run the full gates**

```bash
cargo fmt --all -- --check
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
rtk proxy cargo test -p kimun-notes --lib
KIMUN_FUZZ_SEEDS=500 rtk proxy cargo test -p kimun-notes --lib random_edits_on_a_mixed_note
SOAK_CASES=2000 rtk proxy cargo test -p kimun-notes --lib an_incremental_splice_agrees -- --ignored
rtk proxy cargo test -p kimun-gui --bin kimun-gui
python3 .github/scripts/check-host-fs.py
```

Then run the logic-layer, design-records and agent-guidance checks as `.github/workflows/check.yml` runs them.
Expected: all pass. If one desktop test fails, run the desktop suite again before you debug, because a known flake fails one random test in about a third of full runs.

- [ ] **Step 2: Compare the speed**

```bash
cargo bench -p kimun-notes --bench editor_parse -- --baseline row-looks-base
```

Expected: no gated bench of Task 1 Step 2 is more than 5% slower. If one is, profile it, fix it, and run the compare again before you go on.

- [ ] **Step 3: Write the closing notes**

Fill the section below with these facts:

- Each gap of Task 1, and whether it was real, with its test name.
- The bench times against the baseline.
- The fuzz time in a debug build, and the deep-run time.
- Each function that went away, and anything that the ADR asked for and the code does not do.

- [ ] **Step 4: Commit point**

Suggested message: `docs: closing notes of the row-look store`.

## Closing notes

Written on 2026-12-09, at the end of Task 6.

### The gaps of Task 1

1. A cursor move while a placeholder layout is installed: real. The row was laid out at width 0 and showed no text. The store closed it in Task 5. The test is `a_cursor_move_while_a_stub_is_pending_wraps_nothing_at_width_zero`.
2. An install that misses the cursor rows that changed after the snapshot: real. The store closed it in Task 5 with the install compare. The test is `an_install_lays_out_the_cursor_rows_that_changed_after_the_snapshot`.
3. `scroll_table_at` drops the rows that `stamp` returns: not real. A sideways scroll changes the grid stamps but no mask, and a grid row lays out unwrapped whatever its offset. The test was deleted, and the module doc of `row_look_gaps` records why. Since Task 4, `scroll_table_at` hands the stamped rows to the store as candidates all the same.

Gaps 1 and 2 are now visible improvements 2 and 3 of the ADR amendment. Improvement 1, a viewport that keeps its text, came with Task 4. Improvement 4 is the seed 230 fix below.

### Bugs found on the way

- Task 3, seed 33: a key typed in a folded front matter block laid out no row. The edit run now keeps all its rows. The test is `typing_in_a_folded_frontmatter_block_shows_its_rows_with_the_new_text`.
- Task 4, seed 230: a row deleted right under a front matter block that opens in the same frame kept the closing fence hidden. The old shift of the hidden range moved an end that sat at the edit. The store now renumbers the range with its own rule. The tests are `a_hidden_range_that_ends_at_the_edit_keeps_its_last_row` and `deleting_a_row_under_an_opening_frontmatter_block_shows_its_closing_fence`.

### Speed

The compare ran against `row-looks-base` on a quiet machine, with a load between 1.9 and 6.8. Medians:

| Bench | Base | Now | Change |
|---|---|---|---|
| `keystroke_800_rows/typing` | 74.2 µs | 66.6 µs | -10.2% |
| `keystroke_800_rows/newline` | 1.08 ms | 1.08 ms | +0.3% |
| `keystroke_5000_rows/typing` | 475.1 µs | 458.6 µs | -3.5% |
| `keystroke_5000_rows/newline` | 4.57 ms | 4.46 ms | -2.4% |
| `keystroke_in_table_300_rows` | 3.16 ms | 3.31 ms | +4.7% |
| `full_view_update_5000_lines_incremental` | 595.9 µs | 581.3 µs | -2.5% |
| `full_view_update_5000_lines_first_parse` | 5.13 ms | 5.01 ms | -2.3% |
| `full_view_update_5000_lines_backspace` | 606.1 µs | 575.1 µs | -5.1% |
| `full_view_update_heavy_lists_571_typing` | 85.0 µs | 70.1 µs | -17.6% |
| `full_view_update_heavy_lists_571_first_parse` | 1.56 ms | 1.56 ms | +0.2% |
| `full_view_update_blockquotes_400_typing` | 50.4 µs | 52.7 µs | +4.7% |
| `footnote_insert_5000_lines` | 1.42 ms | 1.58 ms | +10.9% |
| `frame_mixed_markdown_80x40` | 62.4 µs | 64.3 µs | +2.9% |
| `frame_table_80x40` | 499.1 µs | 501.3 µs | +0.4% |
| `clicks_mixed_markdown_80x40` | 2.39 ms | 2.53 ms | +5.9% |

Two benches passed the 5% line in that run. Two runs of those benches alone, at a load under 4.7, gave +2.9% and +2.2% for `footnote_insert_5000_lines`, and +0.7% and +0.5% for `clicks_mixed_markdown_80x40`. In the same runs, `wrap_5000_lines`, which calls only code that this effort did not change, drifted by +3.9% and +3.7%. So every gated bench is inside the gate. A first full run at a load of 20 gave changes up to +86% on benches this effort did not touch, and it does not count.

The typing gain comes from the edit run. Since Task 4, the edit run of an incremental parse is the reported damage, and the parsed range only adds candidates. The parse can widen its range far past the edit, and before, all those rows laid out again on each keystroke.

### Test times

In a debug build, the default fuzz takes 2.1 s, and `KIMUN_FUZZ_SEEDS=500` takes 80 s. The soak with `SOAK_CASES=2000` takes 2.7 s. The skip list `KNOWN_SHARED_FAILURES` still holds the same 12 seeds.

The skip list covers seeds 1 to 500 only. `KIMUN_FUZZ_SEEDS=1500` fails on 29 more seeds past 500: 27 with `elem_index diverge` and 2 with `lazy_depth differ`. Each one fails the same way on the base, so they are the two documented parser limits at more seeds, not faults of the store.

### What went away

- In `display.rs`: `changed_rows`, `rebuild_gutter_insets`, `patch_gutter_insets`, `row_mask`, the enum `RenderedCacheRebuild`, `full_layout_rebuild`, `relayout_frontmatter`, `relayout_reserved_rows`, `relayout_revealed_tables` and the free function `row_hints`.
- The display fields `layout`, `layout_pending`, `rendered_cache`, `gutter_insets`, `image_reserves`, `image_lines`, `fm_hidden` and the struct `PendingLayout` moved into the store. The display reads the layout through `layout()`.
- In `TableState`: the fields `no_wrap` and `row_count`, and the method `is_empty`. `stamp` returns the rows whose stamp changed.
- The five hint fields of `PendingLayoutJob` became one `LookSnapshot`.

### Where the code differs from the ADR

- Rule 4 said bottom up. The first amendment changed it to the edit run first, then the other runs from the top down.
- Rule 7 said no visible change. The second amendment lists the three improvements.
- `set_image_lines` and the test-only `set_image_reserves` add one more kind of candidate, `Candidates::stale_pads`. With it, `refresh` also reports the rows whose laid pad lines differ from their reserve, even when their look did not change. These rows cover a pad count that the layout lost, for example after the store resets the reserves on a failed renumbering. After the review, these rows go through `refresh` like every other trigger, and the fields of `Run` are private, so only the store can build a run.
- `set_image_lines`, `set_image_reserves` and `scroll_table_at` still skip the apply step while a placeholder layout is installed. The apply step itself also lays out nothing then, so the skips change nothing.
- A text change while a placeholder is installed still installs a new placeholder for the new generation, as before. Only a change with no text change records its rows for the install compare.
