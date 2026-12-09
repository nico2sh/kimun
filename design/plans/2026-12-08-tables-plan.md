# Markdown tables in the editor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Off the cursor, both apps draw a top-level Markdown table as an aligned grid. If the cursor enters the table, the table reveals its raw text. A wide grid scrolls sideways. Both apps take every Markdown color from one shared style table.

**Architecture:** The editor parser turns on GFM tables and records, per row, the table row facts: role, pipe positions, trimmed cell ranges, alignments and nesting. The display measures the column widths of each top-level table. It decides which table the cursor reveals. On the rows of every other table it stamps a grid (widths and scroll offset), as it stamps footnote numbers today. The cell plan (ADR 0076) reads the stamp. It hides the spaces around cell text and draws pipes as line glyphs. It also adds fill items for padding. So the wrap mask, the renderer, the caret and the clicks agree. A new layout hint keeps a grid row on one visual line. The terminal app and the desktop app feed sideways wheel input to one display method, and the desktop app paints the line glyphs as strokes.

**Tech Stack:** Rust. The `kimun-notes` crate is `tui/`, with the shared logic layer in `tui/src/logic`. The `kimun-gui` crate is `gui/`, on GPUI with gpui-kit. Also pulldown-cmark 0.13.6, ratatui, crossterm, and criterion 0.5 for the benches.

**Spec:** `design/specs/2026-12-08-tables-design.md`, with its amendment of 2026-12-08. ADR: `design/adr/0077-tables-draw-as-an-aligned-grid-off-the-cursor.md`, and ADR 0076 for the cell plan and the 5% bench limit. Glossary: Table grid and Table scroll in `CONTEXT.md`.

## Global Constraints

- Work on a branch named `tables`, made from `main` before Task 1. The user makes every commit. No task commits.
- If the tests of a task pass and these gates are green, the task is done. Run clippy and the tests through `rtk proxy`, and read the tail of the output:
  - `cargo fmt --all -- --check` (run it again last)
  - `rtk proxy cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo check --profile bench --workspace --all-targets`
  - `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`
  - `python3 .github/scripts/check-host-fs.py`
  - `bash .github/scripts/check-logic-layer.sh`
  - `python3 .github/scripts/check-design-records.py`
  - `python3 .github/scripts/check-agent-guidance.py`
  - Re-read `.github/workflows/check.yml` for any gate added since.
- Run the terminal tests with `rtk proxy cargo test -p kimun-notes --lib <filter>`. Run the desktop tests with `rtk proxy cargo test -p kimun-gui --bin kimun-gui <filter>`. Never `--lib` for the desktop crate.
- Code in `tui/src/logic/` names no ratatui, crossterm or GPUI type. `kimun_notes::settings::themes::{Theme, ThemeColor}` are allowed there.
- Core does not change. `core/src/note/blocks.rs` and `core/src/note/content_extractor.rs` stay as they are.
- The note text never changes. Every pad cell exists only on screen.
- Terminal glyphs, exact: `│` for a pipe and `─` for the delimiter rule. `┼` where an inner pipe meets the rule. `├` and `┤` for outer pipes on the delimiter row. `‹` and `›` for the cut edges.
- Ask answers keep their raw pipes. The Ask parser keeps `Options::ENABLE_STRIKETHROUGH` only.
- The terminal app keeps its look, apart from the new table roles. The desktop app keeps its look, apart from the table roles and `PreviewCurrent` (spec rule 26).
- Terminal clickable rules: no underlines, no fancy glyphs. Table lines are not clickable.
- Benches: no editor bench can get more than 5% slower than the baseline saved in Task 1 (ADR 0076).
- User-facing text follows the simple-english style: short sentences, no contractions, no em-dashes.

## Review Focus

- The user types a table line by line. A pipe line alone is a paragraph. When the user types the delimiter row, the table appears with the cursor on it. So the table shows raw, and nothing jumps. The incremental parse must equal a full parse at every step. Test in Task 2 and Task 7.
- A table followed by a text line with no blank line between. GFM makes that line a body row, and a heading line ends the table. The grid must follow the parse. Test in Task 2.
- Wide characters, an emoji and a tab inside a cell. Column widths use the drawn cell widths. A tab inside a grid cell draws as one space, so its width does not depend on the padding before it. A wide character cut at a pane edge draws as spaces. Tests in Task 4 and Task 5.
- A pane narrower than one column, down to 2 cells wide. Nothing panics, and both edge marks can show at once. Test in Task 5.
- The find bar lands on a match inside a grid (rule 13). The cursor lands in the table, so the table reveals and the match is on screen. Test in Task 7.

---

## File Structure

- `tui/src/logic/editor/markdown/style.rs` (create): the shared style table. Theme slots, `MarkStyle`, `role_style`, `overlay_style`.
- `tui/src/logic/editor/markdown/table.rs` (create): table row facts from the parse, the cell scanner, the grid stamp type.
- `tui/src/logic/editor/markdown/mod.rs`, `parsed_buffer.rs` (modify): parser options, table rows on `ParsedLine`, the `Table` construct kind.
- `tui/src/logic/editor/parse_incremental.rs` (modify): `LineConstructKind::Table`, `table_ranges_from_kinds`.
- `tui/src/logic/editor/markdown/cell_plan.rs`, `runs.rs` (modify): raw table look, the grid, fills, offset and cut marks, table roles.
- `tui/src/ropetext/layout.rs` (modify): the `no_wrap` row hint.
- `tui/src/logic/editor/display.rs` (modify): table spans, widths, reveal, hold, stamps, no-wrap hints, table scroll.
- `tui/src/logic/input.rs`, `tui/src/keys/crossterm_input.rs`, `tui/src/logic/editor/editor.rs`, `tui/src/logic/editor/claim.rs`, `tui/src/components/text_editor/mod.rs`, `tui/src/app_screen/editor_input.rs` (modify): sideways wheel and the drag hold.
- `tui/src/components/text_editor/markdown_style.rs`, `view.rs` (modify): terminal adapter.
- `tui/src/ask/markdown.rs` (modify): Ask parse without tables.
- `gui/src/theme.rs` (modify): desktop adapter.
- `gui/src/input.rs`, `gui/src/editor_element.rs`, `gui/src/editor_view/pointer.rs`, `gui/src/row_paint.rs` (modify): sideways wheel and grid strokes.
- `tui/benches/editor_parse.rs` (modify): the table bench.
- `docs/content/using-kimun/tui.md`, `docs/content/using-kimun/desktop-app.md` (modify): user docs.

## Task 1: Shared style table and the bench baseline

**Files:**
- Create: `tui/src/logic/editor/markdown/style.rs` (tests in its own `#[cfg(test)] mod tests`)
- Modify: `tui/src/logic/editor/markdown/mod.rs` (`pub mod style;`), `tui/src/logic/editor/markdown/runs.rs` (three new `Role` variants), `tui/src/components/text_editor/markdown_style.rs`, `tui/src/components/text_editor/view.rs`, `gui/src/theme.rs`

**Interfaces:**
- Consumes: `Role` (`runs.rs`), `OverlayKind` and `OverlayKind::ALL` (`overlay.rs`), `Theme` and `ThemeColor` (`tui/src/settings/themes/mod.rs`).
- Produces:
  - New `Role` variants: `TableLine` (a grid line glyph), `TableHeader` (header cell text with no element), `TableEdge` (a cut-edge mark). No code emits them before Task 3.
  - `pub enum ThemeSlot { Fg, FgSecondary, Gray, Accent, Code, BgSoft, Link, Heading, Yellow, Blue, Tag, BlockquoteBar, Red, SelectionBg, SearchMatch, ReplacePreview, CursorFg, CodeBg }` with `pub fn color(self, theme: &Theme) -> &ThemeColor`. `Link`, `Heading` and `Code` go through `theme.link_color()`, `heading_color()` and `code_color()`. `CursorFg` is `theme.cursor`. If the cursor color is `Reset`, it is `theme.fg_bright`, as `cursor_fg` in `view.rs` does today.
  - `pub enum App { Terminal, Desktop }`
  - `#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)] pub struct MarkStyle { pub fg: Option<ThemeSlot>, pub bg: Option<ThemeSlot>, pub bold: bool, pub italic: bool, pub underline: bool, pub strike: bool, pub dim: bool }` with `pub fn over(self, top: MarkStyle) -> MarkStyle`: a `Some` color of `top` replaces, a `true` flag of `top` adds.
  - `pub fn role_style(role: Role, app: App) -> MarkStyle`
  - `pub fn overlay_style(kind: OverlayKind) -> MarkStyle`

- [ ] **Step 1: Save the bench baseline**

Before any code changes, on the new branch, run:

```bash
cargo bench -p kimun-notes --bench editor_parse -- --save-baseline tables-main
cargo bench -p kimun-notes --bench rope_layout -- --save-baseline tables-main
```

Expected: both finish. Write the median of each bench into `.superpowers/tables-bench-baseline.md` (the ignored scratch folder).

- [ ] **Step 2: Write the failing tests of the shared table**

In `style.rs` tests, write one assert per row of today's tables. Copy the values from `role_style` in `markdown_style.rs` and `overlay_style` in `view.rs`. Copy the desktop values from `role_style` and `run_style` in `gui/src/theme.rs`:

```rust
#[test]
fn every_role_has_its_style() {
    use ElementKind::*;
    let t = App::Terminal;
    assert_eq!(role_style(Role::Plain, t), MarkStyle { fg: Some(ThemeSlot::Fg), ..Default::default() });
    assert_eq!(role_style(Role::Sigil, t).fg, Some(ThemeSlot::Gray));
    assert_eq!(role_style(Role::CodeBoxPad, t), MarkStyle::default());
    assert_eq!(role_style(Role::Element(Bold), t), MarkStyle { fg: Some(ThemeSlot::Accent), bold: true, ..Default::default() });
    assert_eq!(role_style(Role::Element(Bold), App::Desktop), MarkStyle { fg: Some(ThemeSlot::Fg), bold: true, ..Default::default() });
    assert_eq!(role_style(Role::Element(InlineCode), t), MarkStyle { fg: Some(ThemeSlot::Code), bg: Some(ThemeSlot::BgSoft), ..Default::default() });
    assert_eq!(role_style(Role::TableLine, t).fg, Some(ThemeSlot::Gray));
    assert_eq!(role_style(Role::TableEdge, t).fg, Some(ThemeSlot::Gray));
    assert_eq!(role_style(Role::TableHeader, t), role_style(Role::Element(Bold), t));
    assert_eq!(role_style(Role::TableHeader, App::Desktop), role_style(Role::Element(Bold), App::Desktop));
    // ...one line for every other Role variant and every ElementKind,
    // in both apps, as today's tables give them.
}

#[test]
fn every_overlay_kind_has_its_style() {
    assert_eq!(overlay_style(OverlayKind::TaskDone), MarkStyle { dim: true, strike: true, ..Default::default() });
    assert_eq!(overlay_style(OverlayKind::PreviewCurrent), MarkStyle { fg: Some(ThemeSlot::CursorFg), bg: Some(ThemeSlot::ReplacePreview), bold: true, ..Default::default() });
    assert_eq!(overlay_style(OverlayKind::FollowTarget), MarkStyle::default());
    // ...one line for each of the 10 kinds in OverlayKind::ALL.
}
```

`TaskDone` keeps no fg of its own: today the terminal app adds the dim and strike modifiers, and the desktop app mixes the fg toward the page.

- [ ] **Step 3: Run them to make sure they fail**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown::style`
Expected: FAIL to compile, `role_style` not found.

- [ ] **Step 4: Implement `style.rs` and the three `Role` variants**

Each `match` is exhaustive with no wildcard arm, so a new role or overlay kind fails to compile until it has a style.

- [ ] **Step 5: Replace the four app functions with adapters**

- Terminal: `role_style` in `markdown_style.rs` becomes `to_style(style::role_style(role, App::Terminal), theme) -> ratatui::style::Style`. `overlay_style` in `view.rs` layers `to_style(style::overlay_style(kind), ..)` over the style so far. `dim` maps to `Modifier::DIM`.
- Desktop: `role_style` and the overlay block in `run_style` in `gui/src/theme.rs` read the shared table. `None` fg means `foreground(theme)`. `ThemeSlot::Fg` resolves through `foreground(theme)` and `ThemeSlot::Red` through `error(theme)`, so the desktop colors stay as they are. `dim` keeps today's `mix_rgba(fg, bg, DIM_MIX)`.
- Delete `roles_mirror_the_tui_table` (`gui/src/theme.rs:1385`).

- [ ] **Step 6: Write one adapter test in each app**

- Terminal, in `markdown_style.rs` tests: `the_adapter_keeps_the_terminal_look`. Assert that `Element(Bold)` gives the accent fg plus BOLD. Assert that `Element(Link)` gives `link_color()` plus UNDERLINED. Assert that `PreviewCurrent` gives the replace preview bg, the cursor fg and BOLD.
- Desktop, in `gui/src/theme.rs` tests: `the_adapter_keeps_the_desktop_look`. Assert that `Element(Bold)` is bold with `foreground(theme)` and that `BrokenFootnote` is `error(theme)`. Assert that `TaskDone` is a mixed fg with strike. Assert that `PreviewCurrent` is now bg `color_replace_preview`, fg cursor color, bold.

- [ ] **Step 7: Run the tests of both crates**

Run: `rtk proxy cargo test -p kimun-notes --lib` and `rtk proxy cargo test -p kimun-gui --bin kimun-gui`
Expected: PASS. Every existing styling test passes unchanged, except a desktop test that pins the old `PreviewCurrent` inverse look: update it to the new look and say so in the task report.

## Task 2: The parser records tables

**Files:**
- Create: `tui/src/logic/editor/markdown/table.rs` (tests at its end)
- Modify: `tui/src/logic/editor/markdown/mod.rs`, `parsed_buffer.rs`, `tui/src/logic/editor/parse_incremental.rs`, `tui/src/ask/markdown.rs`

**Interfaces:**
- Consumes: pulldown-cmark `Tag::Table(Vec<Alignment>)`, `Tag::TableHead`, `Tag::TableRow`, `Tag::TableCell`. The WikiLink elements that `detect_wikilinks` adds to each row.
- Produces:
  - `pub(crate) const PARSER_OPTIONS: Options = Options::ENABLE_STRIKETHROUGH.union(Options::ENABLE_TABLES);` for the editor and the spanner. `pub(crate) const ASK_PARSER_OPTIONS: Options = Options::ENABLE_STRIKETHROUGH;`
  - `ParsedBuffer::parse_lines_with(lines: &[String], options: Options) -> ParsedBuffer`. `parse_lines` calls it with `PARSER_OPTIONS`. `parse_answer` in `tui/src/ask/markdown.rs` calls it with `ASK_PARSER_OPTIONS`.
  - In `table.rs`: `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub(crate) enum Align { Left, Center, Right }`, `pub(crate) enum TableRowRole { Header, Delimiter, Body }`, and

    ```rust
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct TableRow {
        pub(crate) role: TableRowRole,
        /// Char position of every pipe that splits cells, outer pipes included, in order.
        pub(crate) pipes: Vec<usize>,
        /// Per cell, the char range of its text with the spaces around it trimmed.
        /// An empty cell has an empty range just after its left pipe.
        pub(crate) cells: Vec<std::ops::Range<usize>>,
        pub(crate) leading_pipe: bool,
        pub(crate) trailing_pipe: bool,
        /// Inside a list item or a blockquote: never a grid (rule 3).
        pub(crate) nested: bool,
        /// The table's alignments, one per header column. Shared by every row.
        pub(crate) align: std::sync::Arc<[Align]>,
    }
    ```
  - `pub(crate) fn scan_row(line: &str, start: usize, wikilinks: &[std::ops::Range<usize>], role: TableRowRole, nested: bool, align: Arc<[Align]>) -> TableRow`. `start` is the char column where pulldown starts the row (after an indent or a `> ` prefix). A pipe is a `|` at or after `start` that no backslash escapes and that no WikiLink range covers. GFM splits at a pipe inside a code span, and so does the scanner (rule 1). If the text before the first pipe is not blank, it is a cell. The same rule holds for the text after the last pipe.
  - `ParsedLine::table_row(&self) -> Option<&TableRow>`. `debug_assert_eq_to` compares it.
  - `LineConstructKind::Table`, for every row of a top-level table. A nested table row keeps the kind it has today. `is_safe_boundary(Table)` is false.
  - `pub fn table_ranges_from_kinds(kinds: &[LineConstructKind], lines: &[ParsedLine]) -> Vec<Range<usize>>` in `parse_incremental.rs`: each run of `Table` rows, split before every `Header` row.

Pulldown facts that the parse must handle (checked against 0.13.6): a `TableRow` emits at most as many cells as the header. Extra cells emit no events, so they stay raw text (spec amendment). A missing cell emits an empty cell at the row end. A wikilink pipe splits a cell, so `scan_row` joins it. The delimiter row emits no event. It is always the row right after the header row, and it takes the header's `start`.

- [ ] **Step 1: Write the failing tests**

In `table.rs` tests, parse with `ParsedBuffer::parse_lines` and read `lines[i].table_row()` and `kinds`:

- `a_table_records_rows_cells_and_alignments`: `["| Name | Role |", "|---|:-:|", "| Ana | ed |"]`. Roles Header, Delimiter, Body. Row 0 pipes `[0, 7, 14]`, cells `[2..6, 9..13]`. `align == [Left, Center]`. Kinds all `Table`.
- `a_header_and_delimiter_alone_is_a_table` (rule 2).
- `a_wikilink_stays_in_one_cell` (rule 1a): `"| [[a|b]] | x |"` has 2 cells, and the first covers `[[a|b]]`.
- `an_escaped_pipe_does_not_split` and `a_pipe_in_a_code_span_splits` (rule 1).
- `a_ragged_row_keeps_every_cell` (rule 8): body `"| a | b | c |"` under a 2-column header has 3 cells. Body `"| a |"` has 1.
- `rows_without_outer_pipes`: `["a | b", "--|--:", "c | d"]`, `leading_pipe == false`, `align == [Left, Right]`.
- `a_table_in_a_list_or_quote_is_nested` (rule 3): `["- x", "", "  | a | b |", "  |---|---|", "  | 1 | 2 |"]` and the same under `> `. `nested == true`, kinds not `Table`.
- `pipes_in_code_fences_html_and_frontmatter_are_not_a_table` (rule 4).
- `a_text_line_after_a_table_is_a_body_row` and `a_heading_ends_a_table` (Review Focus).
- `ask_answers_keep_raw_pipes`: `parse_answer` on a table gives no `table_row` on any line and the same spans as on `main`.
- In `parse_incremental.rs` tests: `table_ranges_split_at_each_header`.
- In `display.rs` tests, with `full_rebuild_equals_view_state`: `incremental_edit_inside_a_table`, `incremental_edit_that_adds_a_table` (type the delimiter row under a pipe line, one key at a time), `incremental_edit_that_removes_a_table` (delete the delimiter row).

- [ ] **Step 2: Run them to make sure they fail**

Run: `rtk proxy cargo test -p kimun-notes --lib table`
Expected: FAIL to compile, `table_row` not found.

- [ ] **Step 3: Implement the parse**

In the event walk, track a table stack entry with its alignments and whether an `Item` or `BlockQuote` is open around it. On `Start(TableHead)` and `Start(TableRow)`, note the row and the start column. Pulldown does not emit Text events past the header count, so do not mark `content_vis` there. After the per-line post-processing has the WikiLink elements, call `scan_row` for each noted row and for each delimiter row.

- [ ] **Step 4: Run the tests and the whole terminal suite**

Run: `rtk proxy cargo test -p kimun-notes --lib`
Expected: PASS. No existing styling test changes, because a table row draws as it does today until Task 3.

## Task 3: Raw table look in the cell plan

**Files:**
- Modify: `tui/src/logic/editor/markdown/cell_plan.rs`, `runs.rs` (tests in both)

**Interfaces:**
- Consumes: `ParsedLine::table_row` (Task 2), `Role::TableHeader` (Task 1).
- Produces: `Look` gets `pub(crate) header: bool`. A table row with no grid stamp draws every char as today, but:
  - Each pipe in `pipes`, and every char of a `Delimiter` row, has `look.sigil = true`, so it draws as `Role::Sigil` (rule 11, rule 14).
  - Each char inside a `Header` row's cell range has `look.header = true`. `render_runs` gives a header run with no element `Role::TableHeader`, and a header run inside an element its element role with `MOD_BOLD` added.
  - The table row check comes before the rule row check in `RowPlan::new`, so a delimiter row never draws as a horizontal rule.

- [ ] **Step 1: Write the failing tests**

In `runs.rs` tests:

- `a_raw_table_mutes_its_pipes_and_bolds_its_header`: render each row of `["| Name | **Role** |", "|---|---|", "| a | b |"]` with the caret off the table and no stamp. Row 0 runs: `"|"` Sigil, `" "` Plain, `"Name"` TableHeader, `" "` Plain, `"|"` Sigil, `" "` Plain, `"Role"` `Element(Bold)` with `MOD_BOLD`, and so on. Row 1 is one Sigil run `"|---|---|"`.
- `a_raw_table_follows_reveal_inside_cells`: the caret inside `**Role**` reveals its stars. Rule 11.
- In `cell_plan.rs` tests: `a_delimiter_row_is_never_a_rule` for `"---|---"` under a header.

- [ ] **Step 2: Run them to make sure they fail**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown::runs`
Expected: FAIL, the pipes draw as Plain.

- [ ] **Step 3: Implement the look**

`RowPlan::new` reads `parsed.table_row()` once and keeps the pipe positions and the header flag. `place` sets the two looks.

- [ ] **Step 4: Run the tests**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown`
Expected: PASS.

## Task 4: The grid in the cell plan

**Files:**
- Modify: `tui/src/logic/editor/markdown/table.rs`, `mod.rs`, `cell_plan.rs`, `runs.rs` (tests in `cell_plan.rs` and `runs.rs`)

**Interfaces:**
- Consumes: `TableRow` (Task 2), `Look::header` (Task 3).
- Produces:
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub(crate) struct TableGrid { pub(crate) widths: Arc<[usize]>, pub(crate) offset: usize }` in `table.rs`. `widths` has one entry per column of the whole table, extra columns included.
  - `ParsedLine::set_table_grid(&mut self, grid: Option<TableGrid>) -> bool`. It returns whether the stamp changed. Also `ParsedLine::table_grid(&self) -> Option<&TableGrid>`. A fresh parse has none, and `debug_assert_eq_to` does not compare it, as for the footnote numbers.
  - `RowKind::Grid`: the row has a `table_row` that is not nested and a `table_grid`. In a grid row the caret reveals nothing. A table draws as a grid only while the cursor is outside it or a drag holds it (Task 7).
  - `Draw::Fill { glyph: char }`: a fill item that is not a char of the note. `Placed::width` is its cell count, `text` is empty, `snap` is the column a click lands on. The `Steps` walk emits fills as it emits the image placeholder today.
  - `Look::line: bool`. `render_runs` gives a run with `line` set `Role::TableLine`.
  - `RowPlan::cell_text_width(&self, range: Range<usize>) -> usize`: the drawn width of `range` with the caret off the row and no grid. It counts what `render_runs` draws, with a tab as one cell. Task 7 measures the columns with it.

What a grid row draws, in order. `w` is the column width.

| Part | Header and body rows | Delimiter row |
|---|---|---|
| No leading pipe | fill `' '` × 1 at pos 0, snap 0 | fill `'─'` × 1 |
| Leading pipe | glyph `│` | glyph `├` |
| Inner pipe | glyph `│` | glyph `┼` |
| Trailing pipe | glyph `│` | glyph `┤` |
| Cell with text | fill `' '` × (1 + left pad) before the first text char, snap at the text start. Then the text. Then fill `' '` × (right pad + 1), snap at the text end | fill `'─'` × (w + 2) at the cell start, every char of the cell hidden |
| Empty cell | fill `' '` × (w + 2), snap just after its left pipe | as with text |
| Missing cell | at the row end, snap at the row end: glyph fill `│` (delimiter `┼`), then fill `' '` × (w + 2) (delimiter `'─'`) | |
| Spaces outside the trimmed text | hidden | hidden |

If the row has no trailing pipe, the missing-cell separator comes before the fill. If the row has a trailing pipe, the separator comes after the fill. So the outer line stays at the right end. Left and right pad follow the column alignment: left puts all pad on the right, right puts it on the left, center puts the odd cell on the right. A tab inside a cell draws as one space.

- [ ] **Step 1: Write the failing tests**

A helper in `runs.rs` tests stamps a grid on every row and joins the text of each row's runs. Use the exact strings:

```rust
#[test]
fn a_grid_pads_cells_and_draws_lines() {
    let rows = grid(&["| Name | Role |", "|------|:----:|", "| Ana | ed |", "| Bo |"], &[4, 4]);
    assert_eq!(rows, ["│ Name │ Role │", "├──────┼──────┤", "│ Ana  │  ed  │", "│ Bo   │      │"]);
}

#[test]
fn a_grid_without_outer_pipes_gets_a_blank_cell_and_extra_columns() {
    let rows = grid(&["a | bb", "--|--:", "cc | d | e"], &[2, 2, 1]);
    assert_eq!(rows, ["  a  │ bb │   ", "─────┼────┼───", "  cc │  d │ e "]);
}
```

Also:

- `grid_lines_are_table_line_runs_and_the_header_is_bold`: the `│` runs are `Role::TableLine`, `Name` is `Role::TableHeader`.
- `cell_widths_are_drawn_widths` (rule 6): `cell_text_width` is 4 for `[docs](https://example.com)`, 1 for `[[a|b]]`, 3 for `` `abc` ``, and 1 for a footnote marker numbered 1.
- `a_tab_in_a_cell_is_one_space` and `wide_chars_pad_by_width`: a cell `日本` has width 4.
- In `cell_plan.rs`: `the_four_walks_agree_on_a_grid_row`. For each row above, the cells of `placed` add up to the width of the drawn string. `visible()` hides only the trimmed spaces and the delimiter chars. `cell_of(0, col)` equals the cell of the placed item at `col`. `col_at(0, cell)` lands on the item's `snap`. A click on a pad cell before `Ana` lands on `A`. A click on a pad cell after it lands on the column after `a`.
- `a_grid_row_ignores_the_caret`: the plan with a caret inside `Ana` draws the same as without one.
- If the existing proptest round trip in `cell_plan.rs` takes row strings, add generated grid rows to it. The round trip of `cell_of` and `col_at` holds on them.

- [ ] **Step 2: Run them to make sure they fail**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown`
Expected: FAIL to compile, `TableGrid` not found.

- [ ] **Step 3: Implement the grid**

Keep the off-table path free of new work: a row with no `table_row` must take no extra branch per char beyond one check in `RowPlan::new`.

- [ ] **Step 4: Run the tests**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown`
Expected: PASS.

## Amendment, 2026-12-08: the per-char table check

This amendment changes Task 4 Step 3. The leader decided it during the build.

Since Task 3, `RowPlan::place` checks once per char whether the row has table facts (`if let Some(table) = self.table`). The check stays. The field is fixed for the whole row, so the branch costs almost nothing. The branch count is not the gate. The 5% bench limit of ADR 0076 is the gate: the Task 11 bench run compares every editor bench with the `tables-main` baseline that Task 1 saved.

## Amendment, 2026-12-08: corrections from the Task 4 review

This amendment changes Task 4. The leader accepted these corrections after the Task 4 review.

1. Test `cell_widths_are_drawn_widths`: the width of `[[a|b]]` is 3, not 1. The editor draws a wikilink as its whole text, `a|b`. The test puts the cell in a body row, because a header cell with an alias pipe makes no table.
2. Spec rule 7a: a row without an outer pipe gets a blank cell on each side that has no pipe, the right side included. So every row of a grid has the same width. The expected strings of `a_grid_without_outer_pipes_gets_a_blank_cell_and_extra_columns` change to `["  a  │ bb │    ", "─────┼────┼────", "  cc │  d │ e  "]`. A second case mixes the forms: `["| a | b", "|---|---|", "a | b |"]` draws `["│ a │ b  ", "├───┼───┤", "  a │ b │"]`.
3. The amendment about the per-char table check now covers all the grid checks per char. Rows that are not tables pay three checks: one in `step`, one in `place` and one in the fill walk of `Steps`. The Task 11 bench run against the `tables-main` baseline still decides. If a bench is more than 5% slower, fold the three checks into one.

## Task 5: Offset and cut-edge marks

**Files:**
- Modify: `tui/src/logic/editor/markdown/cell_plan.rs`, `runs.rs` (tests in both)

**Interfaces:**
- Consumes: `TableGrid::offset`, `RowKind::Grid` (Task 4).
- Produces:
  - `RowPlan::grid_width(&self) -> Option<usize>`: the total cells of a grid row, `None` for any other row.
  - `RowPlan::cell_of` returns the cell minus `offset`, saturating at 0. `RowPlan::col_at` adds `offset` to the cell before it walks. So the caret, the overlays and the clicks follow the scroll with no change in their callers.
  - `render_runs` on a grid row draws only cells `offset .. offset + available_width`. A cluster cut by either edge draws as spaces for its cells inside the window. If `offset > 0`, the first window cell draws `‹`. If `grid_width > offset + available_width`, the last window cell draws `›`. Both marks are `Role::TableEdge` runs of one cell.

- [ ] **Step 1: Write the failing tests**

In `runs.rs` tests, with the first grid of Task 4 (15 cells wide):

- `a_wide_grid_is_cut_with_a_right_mark`: width 10, offset 0, header row `"│ Name │ ›"`.
- `a_scrolled_grid_shows_both_marks`: width 8, offset 4, header row `"‹e │ Ro›"`.
- `a_wide_char_cut_at_an_edge_draws_spaces`: a cell `日本`, offset that cuts `日` in half, gives a space in that cell.
- `a_two_cell_pane_shows_both_marks`: width 2, offset 1, the row is `"‹›"` and nothing panics. Widths 1 and 0 do not panic either.
- In `cell_plan.rs`: `clicks_follow_the_offset`. With offset 4, `col_at(0, 1)` is the column of the char drawn at grid cell 5. `cell_of(0, col)` of a column left of the window is 0.

- [ ] **Step 2: Run them to make sure they fail**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown`
Expected: FAIL, the row is not cut.

- [ ] **Step 3: Implement the cut**

- [ ] **Step 4: Run the tests**

Run: `rtk proxy cargo test -p kimun-notes --lib markdown`
Expected: PASS.

## Amendment, 2026-12-08: a pane one cell wide

This amendment changes Task 5. The leader accepted it after the Task 5 review.

In a pane one cell wide, a grid with cuts on both sides draws `›` in that cell. The spec does not decide this case, and the build chose the right mark.

## Task 6: The no-wrap row hint

**Files:**
- Modify: `tui/src/ropetext/layout.rs` (tests there), every `RowHints { .. }` literal

**Interfaces:**
- Produces: `RowHints::no_wrap: bool`. A row with `no_wrap` lays out as one visual line that covers the whole row, whatever its width. Its reserve pads still follow it. `hidden` wins over `no_wrap`.

- [ ] **Step 1: Write the failing tests**

- `a_no_wrap_row_is_one_visual_line`: a 30-char row, width 10, `no_wrap: true`, gives one visual line with `chars == 0..30`. The next row still wraps.
- `relayout_keeps_a_no_wrap_row_whole`: `relayout_rows` over that row gives the same lines as `compute`.

- [ ] **Step 2: Run them to make sure they fail**

Run: `rtk proxy cargo test -p kimun-notes --lib ropetext::layout`
Expected: FAIL to compile, no field `no_wrap`.

- [ ] **Step 3: Implement `no_wrap` in `wrap_text`, and add `no_wrap: false` to every existing literal**

- [ ] **Step 4: Run the tests**

Run: `rtk proxy cargo test -p kimun-notes --lib ropetext`
Expected: PASS.

## Task 7: The display draws grids and reveals tables

**Files:**
- Modify: `tui/src/logic/editor/display.rs` (tests there), the `PendingLayoutJob` path in `tui/src/components/text_editor/mod.rs` and in the desktop app where it rebuilds `row_hints`

**Interfaces:**
- Consumes: `table_ranges_from_kinds` (Task 2), `TableGrid`, `set_table_grid`, `RowPlan::cell_text_width` (Task 4), `RowHints::no_wrap` (Task 6).
- Produces:
  - `struct TableSpan { rows: Range<usize>, widths: Arc<[usize]>, offset: usize }` and the field `tables: Vec<TableSpan>`, top-level tables only, sorted by row.
  - `fn rebuild_tables(&mut self, text: &Text)` and `fn patch_tables(&mut self, text: &Text, damaged: Range<usize>)`, as `rebuild_code_box_width` and `patch_code_box_width` are. A column's width is the largest `cell_text_width` of that column over the table's header and body rows. The delimiter row does not count. Widths do not depend on the pane width.
  - Field `revealed_table: Option<usize>`: the index in `tables` of the table that holds the cursor row. A display with `reveal_caret_row == false` never reveals one.
  - `pub fn hold_table_reveal(&mut self, hold: bool)`: while held, `revealed_table` keeps its value and no grid changes its look. Releasing it makes the next update decide again.
  - `fn stamp_tables(&mut self, rows: Range<usize>)`: each row of a table in `rows` gets `Some(TableGrid { widths, offset })`. A row of the revealed table gets `None`.
  - Field `no_wrap: Vec<bool>`: true on every row of a stamped grid. `row_hints` gets a `no_wrap: &[bool]` parameter, and `PendingLayoutJob` carries an owned copy.
  - `pub(crate) fn table_rows_for_testing(&self) -> Vec<Range<usize>>` and `pub(crate) fn revealed_table_for_testing(&self) -> Option<Range<usize>>`.

Where it runs in `update_sized`:

- Gate 1, after `rebuild_footnotes`: `rebuild_tables` on a full change, `patch_tables` on an incremental one. A text change sets every offset to 0 (rule 18).
- Before Gate 2: decide `revealed_table` from the cursor row, unless held. If it changed, stamp the old and the new table, set `need_layout`, and add every row of both tables to `cursor_affected_rows`. Their masks, insets and layout rows then rebuild through the existing paths.

- [ ] **Step 1: Write the failing tests**

With `make_view_for_lines` and `update_view`, and `frame_row_text` for the drawn text:

- `a_table_off_the_cursor_draws_as_a_grid`: the Task 4 table with the cursor on a paragraph above. The rows draw as in Task 4.
- `the_cursor_in_any_row_reveals_the_whole_table` (rule 11): cursor on the last body row. Every table row draws its raw text.
- `leaving_the_table_brings_the_grid_back` (rule 12).
- `a_jump_into_a_table_reveals_it` (rule 13, Review Focus): set the cursor straight onto a cell of row 2, as the find bar does. The table reveals, and the cursor's visual row is on screen.
- `a_held_reveal_does_not_change_during_a_drag` (rule 13a): hold, move the cursor into the grid, update. The grid stays. Release and update: the table reveals.
- `grid_rows_do_not_wrap_but_revealed_rows_do` (rule 15): width 10. A grid row is one visual line. With the cursor in the table, the same row wraps.
- `column_widths_follow_an_edit`: type a longer word into a cell with the cursor in the table, then leave. The grid uses the new width. Do it on the incremental path and check `last_parse_was_incremental`.
- `a_nested_table_never_gets_a_grid` (rule 14).
- `a_read_only_display_never_reveals` (rule 21): `set_reveal_caret_row(false)`. Every table draws as a grid.
- `typing_a_table_line_by_line` (Review Focus): type a header line, then the delimiter row, one key at a time, with `full_rebuild_equals_view_state` after each key. The table shows raw while the cursor is on it.

- [ ] **Step 2: Run them to make sure they fail**

Run: `rtk proxy cargo test -p kimun-notes --lib logic::editor::display`
Expected: FAIL, the table draws raw.

- [ ] **Step 3: Implement the spans, the reveal, the hold, the stamps and the no-wrap hints**

- [ ] **Step 4: Run the whole terminal suite**

Run: `rtk proxy cargo test -p kimun-notes --lib`
Expected: PASS.

## Amendment, 2026-12-08: two Task 7 interfaces

This amendment changes Task 7. The leader accepted it after the Task 7 review.

- `stamp_tables` takes `(cursor, text_changed)`, not `rows: Range<usize>`. It stamps every table and picks the revealed table. It returns the rows whose stamp or no-wrap hint changed.
- The background layout job rebuilds its hints in `tui/src/logic/editor/jobs.rs`, not in `tui/src/components/text_editor/mod.rs`. The desktop app builds no hints of its own.

## Amendment, 2026-12-08: a table state module before Task 8

This amendment adds a step between Task 7 and Task 8. The user chose it after the Task 7 review.

The display keeps its table state in one `TableState` type, in the submodule `tui/src/logic/editor/display/tables.rs`. It owns the spans, the revealed table, the hold and the no-wrap hints, and their rules: rebuild, patch, stamp and hold. The step moves code only, and the behavior stays the same. The reviewer reviews it by itself. Task 8 then puts the scroll and the clamp in `TableState`.

## Task 8: Table scroll in the display

**Files:**
- Modify: `tui/src/logic/editor/display.rs` (tests there), `tui/src/logic/editor/claim.rs`

**Interfaces:**
- Consumes: `tables`, `stamp_tables` (Task 7), `RowPlan::grid_width` (Task 5).
- Produces:
  - `pub const TABLE_SCROLL_CELLS: isize = 4;` in `claim.rs`, next to `WHEEL_SCROLL_ROWS`: the cells one sideways wheel step moves.
  - `pub fn scroll_table_at(&mut self, screen_row: usize, screen_col: usize, delta_cells: isize) -> Option<bool>`. If the pointer is not over a grid row wider than the last layout width, it returns `None`. Otherwise it returns `Some(moved)`. The offset is clamped to `0 ..= grid_width - width`. A move restamps the table's rows. It needs no relayout, because the rows do not wrap.
  - `pub fn table_scrollable_at(&self, screen_row: usize, screen_col: usize) -> bool`: the same test without a move.

- [ ] **Step 1: Write the failing tests**

- `a_wide_grid_scrolls_and_clamps` (rule 16, 17): a 15-cell grid in a 10-wide pane. `scroll_table_at` on a grid row with +4 gives `Some(true)` and the header draws `"‹e │ Role›"`. A second +4 clamps at offset 5, and the header draws `"‹ │ Role │"`. A -20 clamps at 0.
- `a_grid_that_fits_does_not_scroll` (rule 17): `None`.
- `a_paragraph_row_does_not_scroll`: `None`.
- `each_table_keeps_its_own_offset` (rule 18): two wide tables. Scrolling one leaves the other at 0.
- `an_edit_resets_every_offset` (rule 18).
- `a_click_in_a_scrolled_grid_lands_on_the_drawn_char` (rule 19): offset 4, `click_at_screen` on the cell that draws `R` of `Role` gives that column, and `text_at_screen` agrees.

- [ ] **Step 2: Run them to make sure they fail**

Run: `rtk proxy cargo test -p kimun-notes --lib logic::editor::display`
Expected: FAIL to compile, `scroll_table_at` not found.

- [ ] **Step 3: Implement the scroll**

- [ ] **Step 4: Run the tests**

Run: `rtk proxy cargo test -p kimun-notes --lib logic::editor`
Expected: PASS.

## Amendment, 2026-12-09: the scroll range

This amendment changes Task 8. The leader accepted it after the Task 8 review.

The scroll range comes from `grid_width(widths)` in `tui/src/logic/editor/markdown/table.rs`, not from `RowPlan::grid_width`. A cell plan test makes sure that both agree on every row without an alias.

## Amendment, 2026-12-08: clamp the offset on every layout

This amendment changes Task 8. The leader accepted it after the Task 5 review.

The display clamps each grid offset on every layout, not only on a scroll. Without the clamp, a scrolled grid in a pane that grows until the grid fits stays scrolled. Rule 17 blocks a scroll on a grid that fits, so the first columns stay hidden until the next edit.

Add one test: scroll a grid, grow the pane until the grid fits, and assert that the first columns show again.

## Task 9: Terminal input and render

**Files:**
- Modify: `tui/src/logic/input.rs`, `tui/src/keys/crossterm_input.rs`, `tui/src/logic/editor/editor.rs`, `tui/src/components/text_editor/mod.rs` (`handle_nvim_pointer`, `footnote_peek_mouse`), `tui/src/app_screen/editor_input.rs` (`claimed_mouse`), `tui/src/components/text_editor/view.rs` (render test)

**Interfaces:**
- Consumes: `scroll_table_at`, `TABLE_SCROLL_CELLS` (Task 8), `hold_table_reveal` (Task 7).
- Produces:
  - `PointerKind::ScrollLeft` and `PointerKind::ScrollRight`. `pointer_input` maps crossterm's `ScrollLeft` and `ScrollRight` to them instead of `None`.
  - In `Editor::handle_pointer`: `ScrollLeft` calls `scroll_table_at(row, col, -TABLE_SCROLL_CELLS)` and `ScrollRight` with `+TABLE_SCROLL_CELLS`, and nothing else. `ScrollUp` and `ScrollDown` with `mods.shift` first try `scroll_table_at` (Up is left). If it returns `None`, they scroll the note as today. A plain wheel always scrolls the note (rule 17).
  - A left `Down` calls `hold_table_reveal(true)`. Every `Up` calls `hold_table_reveal(false)`.
  - `handle_nvim_pointer` handles the same sideways cases and the same hold, so the nvim backend scrolls a grid. The other pointer events stay as they are.
  - `claimed_mouse` lets the two new kinds through while the find bar is open, as it does the vertical ones. `footnote_peek_mouse` treats them as before.

- [ ] **Step 1: Write the failing tests**

- In `crossterm_input.rs` tests: `sideways_wheel_events_become_pointer_kinds`.
- In `editor.rs` tests: `a_sideways_wheel_over_a_wide_grid_scrolls_it`, `shift_wheel_over_a_wide_grid_scrolls_it_sideways`, `shift_wheel_off_a_grid_scrolls_the_note`, `a_plain_wheel_over_a_grid_scrolls_the_note`, and `a_click_in_a_grid_reveals_the_table_on_release` (rule 13a): after `Down` the table is still a grid, after `Up` it is revealed.
- In `view.rs` tests: `a_small_grid_renders`. Render the Task 4 table into a ratatui `Buffer` with the cursor above it, as the other render tests there do. Assert the four row strings, and that the `│` cells have the gray fg and `Name` has the accent fg and BOLD.

- [ ] **Step 2: Run them to make sure they fail**

Run: `rtk proxy cargo test -p kimun-notes --lib wheel` and `rtk proxy cargo test -p kimun-notes --lib grid`
Expected: FAIL to compile, no `PointerKind::ScrollLeft`.

- [ ] **Step 3: Implement the input**

- [ ] **Step 4: Run the whole terminal suite**

Run: `rtk proxy cargo test -p kimun-notes --lib`
Expected: PASS.

## Task 10: Desktop input, strokes and the facet view

**Files:**
- Modify: `gui/src/input.rs`, `gui/src/editor_element.rs`, `gui/src/editor_view/pointer.rs`, `gui/src/row_paint.rs` (tests in `input.rs`, `row_paint.rs`, `gui/src/workspace/facet_tests.rs`)

**Interfaces:**
- Consumes: `PointerKind::ScrollLeft`/`ScrollRight` (Task 9), `table_scrollable_at` (Task 8), `Role::TableLine` and `Role::TableEdge`.
- Produces:
  - `pub fn wheel_cols(e: &ScrollEvent, step_width: Pixels, acc: &mut ScrollAccumulator) -> i32` in `input.rs`, from `e.delta.pixel_delta(..).x`, with its own accumulator field next to the vertical one. One step is `TABLE_SCROLL_CELLS` × `cells.width()` pixels, so a trackpad swipe moves the grid as far as the finger moves. A positive x gives `ScrollLeft`, as a positive y gives `ScrollUp` today.
  - `pointer_scroll` returns the vertical steps and then the sideways steps of one event.
  - In `editor_element.rs`, a read-only view checks a `ScrollEvent`. If the x delta is not zero and `table_scrollable_at` is true under the pointer, the view takes the event and feeds only the sideways steps. A read-only view still lets a vertical scroll pass to the facet column.
  - `RowPaint::table_lines: Vec<TableJoint>`, with `pub struct TableJoint { pub col: u16, pub vertical: bool, pub left: bool, pub right: bool, pub color: Rgba }`. From each `Role::TableLine` cluster: `│` is vertical, `─` is left and right, `┼` is all three, `├` is vertical and right, `┤` is vertical and left. Glyphs of `TableLine` runs are not painted. `TableEdge` runs paint as text.
  - In `editor_element.rs` prepaint: a vertical stroke `TABLE_LINE_WIDTH: f32 = 1.0` wide, centered in its cell, over the full line height. A horizontal stroke `RULE_THICKNESS` thick at mid row, over the left half, the right half or both. Both snap to device pixels as the rules do. A 1-pixel line keeps the grid lighter than the 2-pixel quote bar, within the gpui-kit design guides.

- [ ] **Step 1: Write the failing tests**

- In `input.rs` tests: `a_sideways_swipe_gives_sideways_steps` (a delta of 2.5 steps gives 2, and the remainder carries into the next event) and `a_vertical_scroll_gives_no_sideways_steps`.
- In `row_paint.rs` tests: `grid_lines_are_strokes_not_glyphs`. Runs for `"├──┼──┤"` give 7 joints with the flags above, and no glyph for them. `an_edge_mark_paints_as_text`.
- In `facet_tests.rs`: `a_table_chunk_draws_a_grid_and_never_reveals` (rule 21). A chunk of header, delimiter and one body row has `TableLine` runs, and stays a grid after a click in it.

- [ ] **Step 2: Run them to make sure they fail**

Run: `rtk proxy cargo test -p kimun-gui --bin kimun-gui table` and `rtk proxy cargo test -p kimun-gui --bin kimun-gui sideways`
Expected: FAIL to compile.

- [ ] **Step 3: Implement the input, the joints and the strokes**

- [ ] **Step 4: Run the whole desktop suite**

Run: `rtk proxy cargo test -p kimun-gui --bin kimun-gui`
Expected: PASS. If one random test fails under load, run the suite again before you debug it.

## Amendment, 2026-12-09: the main axis of a scroll

This amendment changes Task 10, after the Task 10 review.

A trackpad swipe down drifts a little sideways. Each scroll event therefore counts only along its main axis. `sideways_dominant(e, cells)` in `gui/src/input.rs` is true when the x delta is larger than the y delta. `pointer_scroll` then gives only sideways steps, and in all other cases only vertical steps. So drift never adds up to a sideways step.

A read-only view takes a scroll over a wide grid when the scroll is mostly sideways, or when Shift is held (rule 17). This replaces "If the x delta is not zero". A vertical swipe with drift scrolls the facet column.

## Amendment, 2026-12-09: the facet chunk of the first body row

This amendment changes the Global Constraint "Core does not change". The user decided it after the Task 10 review. It goes in its own commit.

Spec rule 21 says that a facet chunk holds the header and one body row. `plan_chunks` in `core/src/note/facet_view.rs` put the header lines in front only when the block before the row was a row of the same table. So the chunk of the first body row had no header. Now the header lines go in front whenever the first block of the chunk has them. The test `a_table_row_chunk_carries_the_header` expects the header for the first body row too.

The desktop reads `lead_lines` only to map a task click to its source line, and `first_line` counts from the block start. So both stay correct.

## Task 11: Bench, docs and hand checks

**Files:**
- Modify: `tui/benches/editor_parse.rs`, `docs/content/using-kimun/tui.md`, `docs/content/using-kimun/desktop-app.md`

- [ ] **Step 1: Add the table bench**

Add `frame_table_80x40`. The note has 40 rows and holds one table of 3 columns and 30 body rows. One column is wide, so the grid scrolls. The cursor is above the table. The bench times `view.frame(80, true)`. Add `keystroke_in_table_300_rows`: type one char in a cell of a 300-row table, `update_sized` per key. Register both in the `benches` group.

- [ ] **Step 2: Compare against the baseline**

Run:

```bash
cargo bench -p kimun-notes --bench editor_parse -- --baseline tables-main
cargo bench -p kimun-notes --bench rope_layout -- --baseline tables-main
```

Expected: no existing bench is more than 5% slower. Write the before and after medians, and the two new benches, into `.superpowers/tables-bench-baseline.md`. If a bench is more than 5% slower, stop and report it with the numbers. Do not tune around the limit without the user.

- [ ] **Step 3: Write the docs**

In `tui.md` and `desktop-app.md`, add a "Tables" section. It says these facts:

- If the cursor is outside a table, the table draws as a grid.
- If the cursor is in any row, the table shows its raw text for editing.
- A wide table scrolls sideways. In the terminal app, use the sideways wheel or Shift with the wheel. In the desktop app, use a sideways swipe or Shift with the wheel.
- Some terminals send no sideways wheel events. There, move the cursor into the table to read all of its text.

Follow the simple-english style.

- [ ] **Step 4: Run every gate in Global Constraints**

Expected: all green. Also run the docs build that `check.yml` runs (zola).

- [ ] **Step 5: List the hand checks for the user**

Write them into the task report. The user runs them, not the developer:
- Terminal app and desktop app, on a real note with tables. Check a narrow table and a wide table with sideways scroll. Move the cursor in and out. Let the find bar land in a table. Click in a grid, and drag across a grid.
- Desktop facet view with a table chunk.
- The nvim backend: a table off the cursor, the cursor entering and leaving, a sideways scroll of a wide table.

## Amendment, 2026-12-09: the bench gate result

This amendment changes Task 11 Step 2. The user decided it after the first bench run.

The first run against `tables-main` found `frame_mixed_markdown_80x40` about 12% slower and `clicks_mixed_markdown_80x40` about 10% slower. As the Task 4 amendment says, the per-char grid checks now sit behind one walk mode per walk: plain, table or grid. A plain row then reads no grid or table fact per char. After the fold, the frame is about 7% slower and the clicks about 7% to 10% slower. With the checks removed outright, the frame stays about 5% slower, so the rest comes from other changes of the branch. The user accepts small leftovers without more tuning.

A key in a table row reparses the whole table, and a table of more than 256 rows makes it reparse the whole note. A fix needs a new splice path in the incremental parser. The numbers are in `.superpowers/tables-bench-baseline.md`.

## Amendment, 2026-12-09: the per-key cost and the bench helper

This amendment changes Task 11. The user decided it after the bench gate result.

The per-key cost in a large table stays as it is. In a table of more than 256 rows, each key reparses the whole note. In a note of 1000 rows or more, such a key can draw one frame without Markdown styling. The docs of both apps say so, and no parser code changes.

The gate numbers of the four 5000-row benches have a known limit: `full_view_update_5000_lines_incremental`, `full_view_update_5000_lines_backspace`, `footnote_insert_5000_lines` and `keystroke_5000_rows`. The bench helper `warmed_view` leaves a pending layout on a note of 1000 rows or more, so these benches measure the wrong path. The limit is older than this branch. The fix goes on its own branch from `main` after the tables work, with a new baseline.

