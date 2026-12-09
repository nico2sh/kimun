//! Markdown tables in the editor: the facts the parse records for each table
//! row, and the scanner that finds a row's pipes and cells.
//!
//! The parse turns on GFM tables. pulldown-cmark tells which rows form a
//! table, the role of each row and the column alignments. It does not tell
//! where each pipe is, and it splits a cell at the pipe of a wikilink alias,
//! so [`scan_row`] reads the row text itself (spec rules 1 and 1a).

use std::ops::Range;
use std::sync::Arc;

/// The alignment of one column, from its delimiter cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    /// `---` or `:---`.
    Left,
    /// `:---:`.
    Center,
    /// `---:`.
    Right,
}

impl Align {
    pub(crate) fn from_pulldown(align: pulldown_cmark::Alignment) -> Align {
        match align {
            pulldown_cmark::Alignment::None | pulldown_cmark::Alignment::Left => Align::Left,
            pulldown_cmark::Alignment::Center => Align::Center,
            pulldown_cmark::Alignment::Right => Align::Right,
        }
    }
}

/// The part a row plays in its table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TableRowRole {
    Header,
    /// The row such as `|---|:---:|` under the header.
    Delimiter,
    Body,
}

/// What the parse knows about one row of a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TableRow {
    pub(crate) role: TableRowRole,
    /// Char position of every pipe that splits cells, outer pipes included, in order.
    pub(crate) pipes: Vec<usize>,
    /// Per cell, the char range of its text with the spaces around it trimmed.
    /// An empty cell has an empty range just after its left pipe.
    pub(crate) cells: Vec<Range<usize>>,
    pub(crate) leading_pipe: bool,
    pub(crate) trailing_pipe: bool,
    /// Inside a list item or a blockquote: never a grid (rule 3).
    pub(crate) nested: bool,
    /// The table's alignments, one per header column. Shared by every row.
    pub(crate) align: Arc<[Align]>,
}

/// The grid stamp of one row of a top-level table: the display measures
/// it for the whole table and stamps it on every row, as it stamps footnote
/// numbers. A row with a stamp draws as a grid (ADR 0077).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TableGrid {
    /// The drawn width of each column of the whole table, extra columns
    /// included.
    pub(crate) widths: Arc<[usize]>,
    /// The cells the grid is scrolled to the left.
    pub(crate) offset: usize,
}

/// The drawn width of a grid row whose columns are `widths` wide: each
/// column with one blank cell on each side, and one line before, between
/// and after the columns. A delimiter row with more cells than the header,
/// as in the alias case, draws wider.
pub(crate) fn grid_width(widths: &[usize]) -> usize {
    if widths.is_empty() {
        return 0;
    }
    widths.iter().map(|w| w + 3).sum::<usize>() + 1
}

/// A space or a tab: what GFM trims around a cell's text.
pub(crate) fn is_space(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// `range` of `chars` without the spaces and tabs at either end, or `None`
/// when it holds nothing else.
pub(crate) fn trim(chars: &[char], range: Range<usize>) -> Option<Range<usize>> {
    let end = range.end.min(chars.len());
    let lo = (range.start..end).find(|&p| !is_space(chars[p]))?;
    let hi = (lo..end).rev().find(|&p| !is_space(chars[p]))? + 1;
    Some(lo..hi)
}

/// The pipes and cells of `line` from char column `start`, where pulldown
/// starts the row (after an indent or a `> ` prefix).
///
/// A pipe splits cells unless a backslash comes right before it, as in
/// pulldown-cmark, or a range of `wikilinks` covers it. A pipe inside a code
/// span splits, as GFM says. If the text before the first pipe is not
/// blank, it is a cell. The same holds for the text after the last pipe.
pub(crate) fn scan_row(
    line: &str,
    start: usize,
    wikilinks: &[Range<usize>],
    role: TableRowRole,
    nested: bool,
    align: Arc<[Align]>,
) -> TableRow {
    let chars: Vec<char> = line.chars().collect();
    let start = start.min(chars.len());
    let mut pipes = Vec::new();
    for pos in start..chars.len() {
        if chars[pos] == '|'
            && (pos == 0 || chars[pos - 1] != '\\')
            && !wikilinks.iter().any(|w| w.start < pos && pos < w.end)
        {
            pipes.push(pos);
        }
    }
    let first = (start..chars.len()).find(|&p| !is_space(chars[p]));
    let last = (start..chars.len()).rev().find(|&p| !is_space(chars[p]));
    let leading_pipe = first.is_some_and(|p| pipes.first() == Some(&p));
    // One lone pipe is the leading pipe, not also the trailing one.
    let trailing_pipe =
        last.is_some_and(|p| pipes.last() == Some(&p)) && (pipes.len() > 1 || !leading_pipe);

    // The stretches between the pipes, with the row start and end as bounds.
    let mut bounds: Vec<Range<usize>> = Vec::with_capacity(pipes.len() + 1);
    let mut from = start;
    for &pipe in &pipes {
        bounds.push(from..pipe);
        from = pipe + 1;
    }
    bounds.push(from..chars.len());
    if leading_pipe {
        bounds.remove(0);
    }
    if trailing_pipe {
        bounds.pop();
    }
    let cells = bounds
        .into_iter()
        .filter(|b| !(first.is_none() && b.start == start))
        .map(|b| trim(&chars, b.clone()).unwrap_or(b.start..b.start))
        .collect();
    TableRow {
        role,
        pipes,
        cells,
        leading_pipe,
        trailing_pipe,
        nested,
        align,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::editor::markdown::ParsedBuffer;
    use crate::logic::editor::parse_incremental::LineConstructKind;

    fn parse(lines: &[&str]) -> ParsedBuffer {
        let owned: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
        ParsedBuffer::parse_lines(&owned)
    }

    fn row(buf: &ParsedBuffer, i: usize) -> &TableRow {
        buf.lines[i]
            .table_row()
            .unwrap_or_else(|| panic!("row {i} is a table row"))
    }

    #[test]
    fn a_table_records_rows_cells_and_alignments() {
        let buf = parse(&["| Name | Role |", "|---|:-:|", "| Ana | ed |"]);
        assert_eq!(row(&buf, 0).role, TableRowRole::Header);
        assert_eq!(row(&buf, 1).role, TableRowRole::Delimiter);
        assert_eq!(row(&buf, 2).role, TableRowRole::Body);
        assert_eq!(row(&buf, 0).pipes, vec![0, 7, 14]);
        assert_eq!(row(&buf, 0).cells, vec![2..6, 9..13]);
        assert!(row(&buf, 0).leading_pipe && row(&buf, 0).trailing_pipe);
        assert_eq!(row(&buf, 1).cells, vec![1..4, 5..8]);
        assert_eq!(row(&buf, 2).cells, vec![2..5, 8..10]);
        for i in 0..3 {
            assert_eq!(&*row(&buf, i).align, &[Align::Left, Align::Center]);
            assert!(!row(&buf, i).nested);
        }
        assert_eq!(buf.kinds, vec![LineConstructKind::Table; 3]);
    }

    #[test]
    fn a_table_row_shows_its_text_outside_cell_markup() {
        // Every char from the row start draws, as in a paragraph, except
        // the markup inside a cell.
        let lines = ["| Name | **Role** |", "|---|---|", "| a |  |"];
        let buf = parse(&lines);
        assert_eq!(shown(&buf, &lines, 0), "| Name | Role |");
        assert_eq!(shown(&buf, &lines, 1), "|---|---|");
        assert_eq!(shown(&buf, &lines, 2), "| a |  |");
    }

    #[test]
    fn a_header_and_delimiter_alone_is_a_table() {
        let buf = parse(&["| a | b |", "|---|---|"]);
        assert_eq!(row(&buf, 0).role, TableRowRole::Header);
        assert_eq!(row(&buf, 1).role, TableRowRole::Delimiter);
        assert_eq!(buf.kinds, vec![LineConstructKind::Table; 2]);
    }

    #[test]
    fn a_wikilink_stays_in_one_cell() {
        // GFM splits at the alias pipe and drops the cell past the header
        // count. The scan joins the link, so the row keeps both cells.
        let buf = parse(&["| a | b |", "|---|---|", "| [[a|b]] | x |"]);
        let body = row(&buf, 2);
        assert_eq!(body.cells, vec![2..9, 12..13]);
        assert_eq!(body.pipes, vec![0, 10, 14]);
        // The dropped cell still draws.
        assert!(buf.lines[2].content_vis[12]);
    }

    #[test]
    fn an_escaped_pipe_does_not_split() {
        let buf = parse(&["| a | b |", "|---|---|", r"| x \| y | z |"]);
        assert_eq!(row(&buf, 2).cells, vec![2..8, 11..12]);
    }

    #[test]
    fn a_pipe_in_a_code_span_splits() {
        let buf = parse(&["| a | b | c |", "|---|---|---|", "| `x|y` | z |"]);
        assert_eq!(row(&buf, 2).cells, vec![2..4, 5..7, 10..11]);
    }

    /// The chars of row `i` that draw as text off the caret.
    fn shown(buf: &ParsedBuffer, lines: &[&str], i: usize) -> String {
        lines[i]
            .chars()
            .enumerate()
            .filter(|(p, _)| buf.lines[i].content_vis[*p])
            .map(|(_, c)| c)
            .collect()
    }

    #[test]
    fn a_code_span_with_an_escaped_pipe_shows_its_text() {
        // Inside a table, pulldown drops the backslash from the code text,
        // so the code is shorter than its source.
        let lines = [
            "| a | b | c |",
            "|---|---|---|",
            r"| `a\|b` | **b** | `` c `` |",
        ];
        let buf = parse(&lines);
        assert_eq!(shown(&buf, &lines, 2), r"| a\|b | b | c |");
        // Outside a table, a code span hides its backticks and the one space
        // on each side, as before.
        let lines = ["x `` c `` y"];
        assert_eq!(shown(&parse(&lines), &lines, 0), "x c y");
    }

    #[test]
    fn a_ragged_row_keeps_every_cell() {
        let buf = parse(&["| a | b |", "|---|---|", "| a | b | c |", "| a |"]);
        assert_eq!(row(&buf, 2).cells, vec![2..3, 6..7, 10..11]);
        assert_eq!(row(&buf, 3).cells, vec![2..3]);
        // The extra cell draws as raw text.
        assert!(buf.lines[2].content_vis[10]);
    }

    #[test]
    fn rows_without_outer_pipes() {
        let buf = parse(&["a | b", "--|--:", "c | d"]);
        for i in 0..3 {
            assert!(!row(&buf, i).leading_pipe && !row(&buf, i).trailing_pipe);
            assert_eq!(&*row(&buf, i).align, &[Align::Left, Align::Right]);
        }
        assert_eq!(row(&buf, 0).pipes, vec![2]);
        assert_eq!(row(&buf, 0).cells, vec![0..1, 4..5]);
        assert_eq!(row(&buf, 1).cells, vec![0..2, 3..6]);
    }

    #[test]
    fn a_table_in_a_list_or_quote_is_nested() {
        let list = parse(&["- x", "", "  | a | b |", "  |---|---|", "  | 1 | 2 |"]);
        let quote = parse(&["> | a | b |", "> |---|---|", "> | 1 | 2 |"]);
        for (buf, rows) in [(&list, 2..5), (&quote, 0..3)] {
            for i in rows {
                assert!(row(buf, i).nested, "row {i}");
                assert_ne!(buf.kinds[i], LineConstructKind::Table, "row {i}");
            }
        }
        assert_eq!(row(&list, 2).pipes, vec![2, 6, 10]);
        assert_eq!(row(&list, 3).pipes, vec![2, 6, 10]);
        assert_eq!(row(&quote, 1).cells, vec![3..6, 7..10]);
        // The `> ` prefix stays a quote sigil, as in a paragraph.
        assert!(!quote.lines[1].content_vis[0]);
    }

    #[test]
    fn pipes_in_code_fences_html_and_frontmatter_are_not_a_table() {
        let fence = parse(&["```", "| a | b |", "|---|---|", "```"]);
        let html = parse(&["<div>", "| a | b |", "|---|---|", "</div>"]);
        let front = parse(&["---", "a: | b |", "---"]);
        for buf in [&fence, &html, &front] {
            assert!(buf.lines.iter().all(|l| l.table_row().is_none()));
            assert!(!buf.kinds.contains(&LineConstructKind::Table));
        }
    }

    #[test]
    fn a_text_line_after_a_table_is_a_body_row() {
        let buf = parse(&["| a | b |", "|---|---|", "text line"]);
        let body = row(&buf, 2);
        assert_eq!(body.role, TableRowRole::Body);
        assert_eq!(body.cells, vec![0..9]);
        assert!(body.pipes.is_empty());
    }

    #[test]
    fn a_heading_ends_a_table() {
        let buf = parse(&["| a | b |", "|---|---|", "# head"]);
        assert!(buf.lines[2].table_row().is_none());
        assert_eq!(buf.kinds[2], LineConstructKind::Heading);
    }

    #[test]
    fn a_pipe_line_alone_is_a_paragraph() {
        let buf = parse(&["| a | b |", "|"]);
        assert!(buf.lines.iter().all(|l| l.table_row().is_none()));
    }

    #[test]
    fn scan_row_survives_odd_rows() {
        let al: Arc<[Align]> = Arc::from(vec![Align::Left]);
        let scan = |s: &str| scan_row(s, 0, &[], TableRowRole::Body, false, al.clone());
        assert_eq!(scan("|").cells, vec![1..1]);
        assert!(scan("|").leading_pipe && !scan("|").trailing_pipe);
        assert_eq!(scan("||").cells, vec![1..1]);
        assert!(scan("").cells.is_empty());
        assert!(scan("   ").cells.is_empty());
        assert_eq!(scan("a").cells, vec![0..1]);
        assert_eq!(scan("| a").cells, vec![2..3]);
        assert_eq!(scan(r"\|").pipes, Vec::<usize>::new());
        assert_eq!(
            scan_row("x", 5, &[], TableRowRole::Body, false, al.clone()).cells,
            Vec::<Range<usize>>::new()
        );
    }
}
