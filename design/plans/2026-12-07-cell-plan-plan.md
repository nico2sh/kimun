# One Cell Plan per Row Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One module decides what each logical character of a markdown row draws as. The renderer, the wrap mask and both column mappings read it.

**Architecture:** A new module `tui/src/logic/editor/markdown/cell_plan.rs` holds a `RowPlan` for one row and its caret. Its interface is small: the wrap mask, an iterator of placed characters from a slice start, and the two column mappings. The four walks keep their signatures and become adapters over the plan, so no caller in either app changes. A test-only oracle is a verbatim copy of today's walks. It proves that the plan gives the same answers before each walk moves onto it.

**Tech Stack:** Rust, `unicode-segmentation`, `proptest`, `criterion`.

**Spec:** `design/adr/0076-one-cell-plan-decides-what-each-character-draws.md`. The request is candidate 1 of the 2026-12-07 architecture review: one cell plan per row, read by all four character walks.

## Global Constraints

- Start a new branch `cell-plan` from `footnotes`, so that `footnotes` can merge first.
- Nothing that the user sees changes, and no caret or click behavior changes. The user decided on three exceptions (see the amendment in ADR 0076). The first two date from 2026-12-07, and the third from 2026-12-08:
  - The caret is on a wrapped blockquote row, on a later visual line of it. There, the caret and a click measure the `>` markers that the row draws.
  - An image placeholder hides whenever any char of its image source draws, so a row never shows both.
  - A rule line inside a code fence draws as plain code text, not as a horizontal rule. A rule line is `---`, `***` or `___`. Task 5 makes this change.
  If an existing test fails only because of these three changes, update it and name it in the handoff.
- Every existing test passes unchanged. If a test needs a change, stop and hand off to leader with the test name and the reason.
- The oracle test in Task 2 can find a row where the plan and the oracle disagree. In that case, stop and hand off to leader with the smallest failing row. Do not choose a side.
- The editor benches in `tui/benches/editor_parse.rs` must not get slower. Each bench gate follows this rule:
  - The gate compares the new code with commit 4044eea5, the base of the branch. Build the base in a separate worktree, for example `git worktree add ../kimun-bench-base 4044eea5`.
  - The base has no `mixed_markdown` benches. Copy the branch's `tui/benches/editor_parse.rs` into the worktree before each gate. The benches use only the public API, so the copy builds on the base.
  - Run old and new in turns, three pairs: old, new, old, new, old, new. Run the benches that the task names, plus `frame_mixed_markdown_80x40` and `clicks_mixed_markdown_80x40`.
  - Take the lowest of the three medians on each side. A new lowest median more than 5% above the old one counts as slower.
  - The 5% limit is for the whole refactor, not for each task. Each gate compares with the base, so the cost of earlier tasks counts.
  - Record each pair and the machine load in `.superpowers/cell-plan-bench.md`.
  - If a bench is slower, stop and hand off to leader with the numbers.
  - One exception, accepted by the user on 2026-12-08: In Task 5, `render_runs` moved onto the cell plan, and `frame_mixed_markdown_80x40` rose 26.6% (60.6 µs against 48.0 µs). The 5% limit holds for every other bench.
- `bash .github/scripts/check-logic-layer.sh` passes. The new module names no UI crate and no TUI layer.
- ADR 0075 and the earlier render ADRs stay as they are.
- The developer does not commit. The user commits.
- After each task, the developer hands off to reviewer. The reviewer hands each result back to leader.
- TUI tests run with `cargo test -p kimun-notes --lib`. GUI tests run with `cargo test -p kimun-gui --bin kimun-gui`.

## Review Focus

- A grapheme cluster of more than one char, such as `é` written as `e` and U+0301, or a flag emoji. Today the mask decides per char, and the other walks decide per cluster start. The plan keeps both, so the mask and the cells stay as they are. Task 2's generator includes such clusters.
- A tab after a hidden sigil or after an image placeholder. Its width depends on the cell where it starts, so the placeholder width must count before the tab. Task 2's generator includes tabs after both.
- A wrapped row whose slice starts inside a hidden run, such as inside `**` or inside `[^label]`. The mappings must skip the hidden chars before the slice start. Task 2's round-trip test uses every cluster boundary as a slice start.
- A row that the caret reveals in full, such as `[](u)` with the caret at the end. Every char draws, no placeholder draws and no footnote digit draws. Task 2 has a fixed test for it.
- The caret on a wrapped `> <div>…` row, at the end of the row. The blockquote sigil region is then the whole row. Today `render_runs` and the mask reveal it on every visual line. Both column mappings reveal it only on the first visual line. The plan follows the caret, as `render_runs` and the mask do. The oracle test in Task 2 shows whether today's walks really differ here. If they differ, the global constraint applies: stop and report.

## The interface

The module is `tui/src/logic/editor/markdown/cell_plan.rs`, declared as `pub(crate) mod cell_plan;` in `markdown/mod.rs`. This is its whole interface:

```rust
/// How a row draws as a whole.
pub(crate) enum RowKind {
    /// Markdown with concealment.
    Markdown,
    /// Inside a code fence, or a frontmatter property: every char as written.
    Raw,
    /// `---`, `***` or `___`: every char counts as drawn. `render_runs`
    /// draws the rule on the first visual line with the caret off the row.
    Rule,
}

/// What one placed item draws.
pub(crate) enum Draw<'a> {
    /// A hidden char: no cell.
    Hidden,
    /// The char as written. A tab draws as spaces to the next tab stop.
    Source,
    /// A substitute glyph of the same width: a list bullet or a footnote digit.
    Glyph(char),
    /// An image placeholder, drawn before the image's first char.
    Placeholder(&'a str),
}

/// The style key of a placed char. `render_runs` starts a new run when it changes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Look {
    /// The innermost element, as `ParsedLine::elem_at` gives it.
    pub(crate) elem: Option<usize>,
    pub(crate) sigil: bool,
    pub(crate) revealed: bool,
    pub(crate) mods: u8,
}

/// One grapheme cluster, or one placeholder, placed in a visual slice.
pub(crate) struct Placed<'a> {
    /// The logical char position where the cluster starts.
    pub(crate) pos: usize,
    /// The cluster's source text. Empty for a placeholder.
    pub(crate) text: &'a str,
    /// The first cell, counted from the slice start.
    pub(crate) cell: usize,
    /// The cells it takes. Zero for a hidden cluster.
    pub(crate) width: usize,
    pub(crate) draw: Draw<'a>,
    pub(crate) look: Look,
    /// The logical column that a click on this item lands on.
    pub(crate) snap: usize,
}

pub(crate) struct RowPlan<'a> { /* private */ }

impl<'a> RowPlan<'a> {
    /// The plan for `line`, parsed as `parsed`, with the caret at `caret`
    /// (`None` when the caret is on another row).
    pub(crate) fn new(line: &'a str, parsed: &'a ParsedLine, caret: Option<usize>, force_raw: bool) -> Self;
    pub(crate) fn kind(&self) -> RowKind;
    /// The caret's row draws in full: see today's `row_reveals_whole`.
    pub(crate) fn reveals_whole_row(&self) -> bool;
    /// The blockquote depth when the row draws the `│` gutter: the caret is off the row.
    pub(crate) fn gutter_depth(&self) -> Option<u8>;
    /// The wrap mask: per char of the row, whether it draws.
    pub(crate) fn visible(&self) -> Vec<bool>;
    /// Every cluster and placeholder from `start_col` to the end of the row, in order.
    pub(crate) fn placed(&self, start_col: usize) -> impl Iterator<Item = Placed<'a>> + '_;
    /// The cell of logical column `col`, counted from `start_col`.
    pub(crate) fn cell_of(&self, start_col: usize, col: usize) -> usize;
    /// The logical column for `cell`, counted from `start_col`.
    pub(crate) fn col_at(&self, start_col: usize, cell: usize) -> usize;
}
```

`Placed` and `Look` are the module's only data. Callers do not see the flags behind them. That is the depth: the rule for every concealment kind sits behind `new` and `placed`.

### The rule

The rule is today's rule, gathered in one place. The oracle test in Task 2 checks every line of it against today's walks.

- `Raw`: every cluster draws `Source`, with `Look` all `None` or `false`.
- `Rule`: the trimmed row is `---`, `***` or `___`, and `force_raw` is false. On the slice that starts at 0, every cluster draws `Source`, and both mappings count one cell per char. As today, they do not clamp to the row end: `cell_of(0, col)` is `col`, and `col_at(0, cell)` is `cell`. A slice that does not start at 0 uses the `Markdown` placement and mapping below. A rule row never wraps in practice.
- `Markdown`, for the char at `pos`:
  - `expanded` is `caret.and_then(|c| parsed.elem_at(c))`.
  - `revealed`: the row reveals in full, or `pos` is inside the `expanded` element.
  - `in_sigil`: `pos` is before `heading_sigil_end` or `list_sigil_end`. Or `pos` is before `blockquote_sigil_end`, and the caret is on the row.
  - The char draws for any one of these: `parsed.shows_content(pos)`, `in_sigil`, `revealed`, `!parsed.in_any_element(pos)`.
  - `Look.sigil` is `in_sigil && !shows_content(pos) && !revealed`. `Look.elem` is `elem_at(pos)` and `Look.mods` is `modifiers_at(pos)`.
  - A drawn cluster is a `Glyph(LIST_BULLET)` for all four of these: `Look.sigil`, `pos` before `list_sigil_end`, the caret off the row, the cluster `-`, `*` or `+`.
  - Otherwise, a drawn cluster that is not revealed and has `parsed.glyph_at(pos)` is a `Glyph` of that digit. Every other drawn cluster is `Source`.
  - `snap` is `parsed.stamp_start_at_slot(pos)` for a digit, else `pos`.
- The whole-row reveal needs three things. The caret is on the row. The row is not empty. No char draws by the rule above.
- An image placeholder comes before the cluster at its `start_char`. It draws unless the row reveals in full or the `expanded` element has the image's exact range. Its width is `placeholder_width` and its `snap` is the image's `start_char`.
- A cluster's width is `cluster_width_at(text, cell)`, with `cell` counted from the slice start. A hidden cluster has width 0.
- `visible()` decides per char, not per cluster, as the mask does today. On a row that reveals in full, every char is visible.

`cell_of` and `col_at` keep today's walk order exactly. `cell_of(s, col)` sums the widths of the items that start at or after `s` and before `col`. `col_at(s, cell)` walks the items in order and returns the `snap` of the first match. A drawn char with its cell at or past `cell` matches. A placeholder with its last cell at or past `cell` matches. Past the last item, `col_at` returns the row's char count.

### Per call, no cache

`RowPlan::new` computes the row facts once: the element under the caret, the three sigil ends and the whole-row reveal. With the caret off the row, it does not allocate and does not walk the row. With the caret on the row, it walks the row once to decide the whole-row reveal. `row_reveals_whole` does the same today, but it fills a `Vec`. `placed` decides each cluster as it goes. So each call costs what today's walk costs, or less, and no cache needs to be invalidated. The benches in Task 1 and the gate at the end of each task check this.

## File Structure

- Create `tui/src/logic/editor/markdown/cell_plan.rs`: the module, its unit tests and its property tests.
- Create `tui/src/logic/editor/markdown/cell_plan_oracle.rs`, under `#[cfg(test)]`: a verbatim copy of today's four walks. Task 6 deletes it.
- Modify `tui/src/logic/editor/markdown/mod.rs`: declare the two modules.
- Modify `tui/src/logic/editor/markdown/reveal.rs`: the mask and both mappings become adapters.
- Modify `tui/src/logic/editor/markdown/runs.rs`: `render_runs` reads `placed`.
- Modify `tui/benches/editor_parse.rs`: two frame benches.
- Create `.superpowers/cell-plan-bench.md`: the bench numbers. It is scratch output and stays out of `design/`.

---

### Task 1: Branch and bench baseline

**Files:**
- Modify: `tui/benches/editor_parse.rs`
- Create: `.superpowers/cell-plan-bench.md`

**Interfaces:**
- Consumes: `warmed_view`, `EditorDisplay::frame(width, focused)` and `EditorDisplay::click_at_screen(row, col)`, which `MarkdownEditorView` exposes through `Deref`.
- Produces: the baseline medians that every later gate compares with.

- [ ] **Step 1: Create the branch**

Run: `git switch -c cell-plan footnotes`
Expected: `Switched to a new branch 'cell-plan'`

- [ ] **Step 2: Add `make_mixed_markdown_buffer() -> Vec<String>` and two benches**

The buffer has 5000 rows that repeat one block of every concealment kind. The block has these rows:

- a heading, a `-` list item, an ordered item and a nested blockquote
- bold, italic, strike, inline code, a link, a wiki link and an image
- a footnote marker and its definition
- a tab after a sigil and a CJK word
- a paragraph long enough to wrap three times at 80 columns

- `frame_mixed_markdown_80x40`: a `warmed_view` of the buffer at 80 by 40, with the caret on a wrapped paragraph row. Time `view.frame(80, true)`.
- `clicks_mixed_markdown_80x40`: the same view. Time one `view.click_at_screen(row, col)` for each cell of the 80 by 40 viewport.

- [ ] **Step 3: Run the benches three times and record the medians**

Run: `cargo bench -p kimun-notes --bench editor_parse`
Expected: every bench runs. Write the three medians of each bench in `.superpowers/cell-plan-bench.md`. Add the date and the machine load. The baseline of a bench is the lowest of its three medians.

- [ ] **Step 4: Run the gates**

Run: `cargo test -p kimun-notes --lib` and `cargo clippy -p kimun-notes --all-targets -- -D warnings`
Expected: PASS, no warnings.

---

### Task 2: The cell plan module beside the old walks

**Files:**
- Create: `tui/src/logic/editor/markdown/cell_plan.rs`
- Create: `tui/src/logic/editor/markdown/cell_plan_oracle.rs`
- Modify: `tui/src/logic/editor/markdown/mod.rs`

**Interfaces:**
- Consumes: `ParsedLine::{shows_content, glyph_at, stamp_start_at_slot, elem_at, in_any_element, modifiers_at, heading_sigil_end, list_sigil_end, blockquote_sigil_end, blockquote_depth, image_placeholders}`, `cluster_width_at`, `runs::LIST_BULLET`.
- Produces: the interface in "The interface" above. Tasks 3 to 5 use it.

- [ ] **Step 1: Copy the oracle**

Copy six functions into `cell_plan_oracle.rs`, with no change to their bodies: `render_runs`, `visible_positions_with`, `row_reveals_whole`, `visible_positions_raw`, `rendered_col_with_reveal` and `rendered_col_to_logical_with`. Prefix each name with `oracle_`. Declare the module as `#[cfg(test)] mod cell_plan_oracle;`.

- [ ] **Step 2: Write the fixed tests**

In `cell_plan.rs`, write one test per concealment kind. Each test builds the plan for one row and asserts the drawn text and `visible()`. The drawn text is the `Source` text, each `Glyph` and each `Placeholder`, in order:

```rust
fn drawn(plan: &RowPlan, start: usize) -> String; // test helper

#[test] fn a_heading_hides_nothing_and_marks_its_sigil()          // "# Title": drawn "# Title", Look.sigil on "# "
#[test] fn bold_hides_its_stars_off_the_caret()                   // "a **b** c": drawn "a b c"
#[test] fn the_caret_reveals_the_element_under_it()               // "a **b** c", caret 4: drawn "a **b** c"
#[test] fn a_list_marker_draws_a_bullet_off_the_caret()           // "- item": drawn "• item"; caret 0: drawn "- item"
#[test] fn a_blockquote_marker_hides_off_the_caret()              // "> q": drawn "q", gutter_depth Some(1); caret 2: drawn "> q", gutter_depth None
#[test] fn an_image_draws_its_placeholder()                       // "![a](u) x": one Placeholder at pos 0, then " x"
#[test] fn a_stamped_marker_draws_its_digits_and_snaps_to_its_start() // "a[^woz]b" stamped 12: drawn "a¹²b", both digits snap 1
#[test] fn a_row_revealed_in_full_draws_every_char()              // "[](u)", caret 5: reveals_whole_row, drawn "[](u)", every visible() true
#[test] fn a_rule_row_draws_every_char()                          // "---": kind Rule, drawn "---"
#[test] fn a_raw_row_draws_every_char_and_expands_tabs()          // "a\tb", force_raw: kind Raw, width of "\t" is 3: the tab stop is 4 (`Metrics::DEFAULT_TAB_WIDTH`) and the tab starts at cell 1
```

- [ ] **Step 3: Write the oracle test**

```rust
proptest! {
    #[test]
    fn the_plan_agrees_with_the_old_walks(case in row_case()) {
        // For the row, its caret, force_raw and every slice start:
        // plan.visible() == oracle_visible_positions_with(..)
        // plan.reveals_whole_row() == oracle_row_reveals_whole(..)
        // for every col in start..=len: plan.cell_of(start, col) == oracle_rendered_col_with_reveal(..)
        // for every cell in 0..=total + 2: plan.col_at(start, cell) == oracle_rendered_col_to_logical_with(..)
        // for kind Markdown: drawn(&plan, start) == the joined text of oracle_render_runs(..) without its gutter run
    }
}
```

`row_case()` builds a row from 1 to 8 fragments behind an optional prefix:

- Prefixes: none, `# `, `## `, `- `, `* `, `1. `, `> `, `> > `, `[^a]: `, and `> <div>`.
- Markup fragments: `**b**`, `*i*`, `~~s~~`, `` `c` ``, `[l](u)`, `[[w]]`, `![a](u)`, `[^n]` and `[](u)`.
- Text fragments: plain words, a tab, `世界`, `e` with U+0301, and a flag emoji.
- Whole rows: `---`, `***` and `___`, each also with two leading spaces and with one trailing space.

For each footnote element, the case stamps 1, 12 or 123 with `set_footnote_numbers`. The caret is `None` or any column in `0..=len`. `force_raw` is true in one case of ten. Each oracle call takes `is_first` as the display passes it. It is true for the slice that starts at 0, and false for the others.

The old walks used `is_first` to gate the blockquote reveal in both mappings. If that gate makes the oracle disagree with the plan, the global constraint applies: stop and report the smallest failing row to leader.

- [ ] **Step 4: Write the round-trip tests**

```rust
proptest! {
    #[test]
    fn a_drawn_char_maps_to_its_cell_and_back(case in row_case()) {
        // For every start and every drawn Placed p (not a placeholder):
        // plan.cell_of(start, p.pos) == p.cell
        // plan.col_at(start, p.cell) == p.snap
    }
    #[test]
    fn both_mappings_never_go_back(case in row_case()) {
        // cell_of(start, col) never falls as col grows over start..=len.
        // col_at(start, cell) never falls as cell grows over 0..=total + 2.
    }
    #[test]
    fn a_cell_maps_to_a_column_at_or_past_it(case in row_case()) {
        // For every cell in 0..total, with col = col_at(start, cell):
        // col == len, or cell_of(start, col) >= cell, or col is a stamp
        // start whose first digit's cell is below `cell`, or col is an
        // image start and `cell` falls inside that image's placeholder.
    }
    #[test]
    fn the_drawn_cells_add_up(case in row_case()) {
        // The sum of `width` over placed(start) equals the display width
        // of drawn(&plan, start), with tabs expanded from the slice start.
    }
}
```

- [ ] **Step 5: Run the tests and see them fail**

Run: `cargo test -p kimun-notes --lib cell_plan`
Expected: FAIL to compile, because `RowPlan` does not exist.

- [ ] **Step 6: Implement `RowPlan` in `cell_plan.rs`**

Follow "The rule" above. Keep the row facts in private fields. Decide each cluster in a private `fn place(&self, pos: usize, text: &'a str, cell: usize) -> Placed<'a>` that `placed`, `cell_of` and `col_at` share. Mark the module `#[allow(dead_code)]` until Task 3 uses it, and remove the allow in Task 3.

- [ ] **Step 7: Run the tests and see them pass**

Run: `cargo test -p kimun-notes --lib cell_plan`
Expected: PASS. If the oracle test fails, read the failing row. A bug in the plan gets a fix. A real difference between today's walks is a stop: hand off to leader.

- [ ] **Step 8: Run the gates**

Run: `cargo test -p kimun-notes --lib`, `cargo clippy -p kimun-notes --all-targets -- -D warnings` and `bash .github/scripts/check-logic-layer.sh`
Expected: PASS. No production code reads the plan yet, so the benches do not change.

---

### Task 3: The wrap mask reads the plan

**Files:**
- Modify: `tui/src/logic/editor/markdown/reveal.rs`

**Interfaces:**
- Consumes: `RowPlan::new`, `RowPlan::visible`, `RowPlan::reveals_whole_row`.
- Produces: `visible_positions_with` and `row_reveals_whole` with the same signatures, as adapters.

- [ ] **Step 1: Make the two functions adapters**

`visible_positions_with` returns `RowPlan::new(line, parsed, cursor_col, force_raw).visible()`. `row_reveals_whole` returns `RowPlan::new(..).reveals_whole_row()`. Delete `visible_positions_raw` and `draws_nothing`, and with them the rule-row test `matches!(trimmed, "---" | "***" | "___")` in `visible_positions_raw`. Leave `render_runs` and both mappings on their old code for now. They call `row_reveals_whole`, which now reads the plan.

- [ ] **Step 2: Run the tests**

Run: `cargo test -p kimun-notes --lib`
Expected: PASS, with no test changed. This includes the oracle test and the display's mask and wrap tests.

- [ ] **Step 3: Run the gate**

Run: `cargo bench -p kimun-notes --bench editor_parse` three times.
Expected: no bench is slower, by the rule in Global Constraints. Record the medians in `.superpowers/cell-plan-bench.md`. If a bench is slower, stop and hand off to leader with the numbers.

---

### Task 4: Both column mappings read the plan

**Files:**
- Modify: `tui/src/logic/editor/markdown/reveal.rs`

**Interfaces:**
- Consumes: `RowPlan::cell_of`, `RowPlan::col_at`.
- Produces: `rendered_col_with_reveal`, `rendered_cursor_col_with` and `rendered_col_to_logical_with` with the same signatures, as adapters.

- [ ] **Step 1: Make the mappings adapters**

`rendered_col_with_reveal(line, parsed, slice, col, reveal)` returns `RowPlan::new(line, parsed, reveal, slice.force_raw).cell_of(slice.start_col, col)`. `rendered_col_to_logical_with` returns `.col_at(slice.start_col, rendered_col)` on the same plan. `rendered_cursor_col_with` already calls `rendered_col_with_reveal` and does not change. Delete the rule-row test `matches!(trimmed, "---" | "***" | "___")` in both mappings, because `RowPlan` decides the rule row. `VisualSlice::is_first` is now unused by the mappings. Keep the field, because `render_runs` reads it for the rule row.

- [ ] **Step 2: Run the tests**

Run: `cargo test -p kimun-notes --lib`
Expected: PASS, with no test changed. This includes the click tests in `display.rs`, such as `click_on_barred_blockquote_maps_past_gutter`. It also includes the test that compares the TUI mapper with `Layout::position_at_cell`.

- [ ] **Step 3: Run the gate**

Run the bench gate of Global Constraints on the two `mixed_markdown` benches. `clicks_mixed_markdown_80x40` is the bench to watch.
Expected: no bench is slower. The pairs are in `.superpowers/cell-plan-bench.md`.

---

### Task 5: The renderer reads the plan

**Files:**
- Modify: `tui/src/logic/editor/markdown/runs.rs`

**Interfaces:**
- Consumes: `RowPlan::new`, `kind`, `gutter_depth`, `placed`.
- Produces: `render_runs` with the same signature and the same `Run`s.

- [ ] **Step 1: Rewrite the body of `render_runs` over the plan**

Build one `RowPlan` from `logical_line`, `parsed`, `cursor_col` and `slice.force_raw`. Then:

- `RowKind::Rule` on the first visual line keeps today's two outputs. `plan.kind()` replaces the rule-row test `matches!(trimmed, "---" | "***" | "___")`, which goes. The two outputs are the raw text as `Role::Sigil` with the caret on the row, else the rule.
- `RowKind::Raw` keeps today's single `Role::CodeText` run, with tabs expanded.
- `RowKind::Markdown` walks `plan.placed(slice.start_col)` while `pos` is below `slice.start_col` plus the char count of `content`. It skips `Hidden` items. As today, a change of `Look` flushes a run. A `Placeholder` flushes and pushes its own `Role::Element(ElementKind::Image)` run. A revealed `Look` makes `Role::Revealed`, and any other `Look` makes `Role::for_style(look.elem.map(kind), look.sigil)` with `look.mods`. A tab pushes spaces to its `width`.
- `plan.gutter_depth()` replaces today's `bq_gutter` test, and the gutter run comes first, as today.

Delete the local flag code. `render_runs` must no longer call `shows_content`, `glyph_at`, `heading_sigil_end`, `list_sigil_end` or `blockquote_sigil_end`.

- [ ] **Step 2: Run the tests**

Run: `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`
Expected: PASS, with no test changed. The GUI row-paint and row-cache tests check the runs that the desktop app paints. If a GUI test fails, re-run it once, because a few GUI tests fail at random under load.

- [ ] **Step 3: Run the gate**

Run the bench gate of Global Constraints on the two `mixed_markdown` benches. `frame_mixed_markdown_80x40` is the bench to watch.
Expected: no bench is slower. The pairs are in `.superpowers/cell-plan-bench.md`.

---

### Task 6: Remove the oracle and the leftovers

**Files:**
- Delete: `tui/src/logic/editor/markdown/cell_plan_oracle.rs`
- Modify: `tui/src/logic/editor/markdown/mod.rs`, `cell_plan.rs`, `reveal.rs`, `runs.rs`

**Interfaces:**
- Consumes: everything above.
- Produces: one place that decides what a char draws as.

- [ ] **Step 1: Add the test that stays in place of the oracle**

```rust
proptest! {
    #[test]
    fn the_runs_draw_what_the_plan_places(case in row_case()) {
        // For kind Markdown and every slice start: the joined text of
        // render_runs, without its gutter run, equals drawn(&plan, start),
        // with tabs expanded. The display width of that text equals
        // plan.cell_of(start, len).
    }
}
```

- [ ] **Step 2: Delete the oracle and its test**

Delete `cell_plan_oracle.rs`, its `mod` line and `the_plan_agrees_with_the_old_walks`. Find the callers of `shows_content`, `glyph_at` and `stamp_start_at_slot`. If all of them are in the `markdown` module, make the three functions `pub(super)`.

- [ ] **Step 3: Make sure that no walk keeps a flag of its own**

Run: `grep -n -E "shows_content|glyph_at|heading_sigil_end|list_sigil_end|blockquote_sigil_end|in_any_element|\"---\" \| \"\*\*\*\"" tui/src/logic/editor/markdown/reveal.rs tui/src/logic/editor/markdown/runs.rs`
Expected: no match outside `#[cfg(test)]` code.

- [ ] **Step 4: Update the module docs**

The docs of `reveal.rs` and `runs.rs` say that the plan decides, and point to `cell_plan` and ADR 0076. Remove each comment that asks a reader to keep a walk "matching `render_runs`" or "kept consistent with" another walk. The plan now makes that true.

- [ ] **Step 5: Run every gate**

Run: `cargo test -p kimun-notes --lib`, `cargo test -p kimun-gui --bin kimun-gui`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, `bash .github/scripts/check-logic-layer.sh` and `python3 .github/scripts/check-design-records.py`
Expected: PASS.

- [ ] **Step 6: Run the final bench**

Run the bench gate of Global Constraints on every bench in `tui/benches/editor_parse.rs`.
Expected: no bench is slower than the base. Record the final table in `.superpowers/cell-plan-bench.md`, with the change against the base for each bench. Then remove the worktree with `git worktree remove ../kimun-bench-base`.

- [ ] **Step 7: Hand check list for the user**

Give the user this list in the handoff. In both apps, open a note with every concealment kind and make sure that each one draws as before:

- the bullets and the ordered markers
- the blockquote bar, and the raw `>` with the caret on the row
- an image placeholder
- the footnote digits
- a row that the caret reveals in full

Also make sure that a click on each hidden region puts the caret where it went before. Use a wrapped paragraph with a footnote. Make sure that arrow keys, clicks and a selection highlight land on the drawn text.
