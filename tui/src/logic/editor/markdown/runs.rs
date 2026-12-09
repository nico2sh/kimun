//! Terminal-free semantic rendering of one visual line.
//!
//! [`render_runs`] reads the row's cell plan (`cell_plan`) and returns
//! [`Run`]s: owned text tagged with a semantic [`Role`] and the emphasis
//! mask. The plan decides what each char draws as, so the runs, the wrap
//! mask and the column mappings agree (ADR 0076). Mapping a role to colours
//! is the painter's job (the shared table in `style`), so this module knows
//! nothing about any theme or toolkit.

use super::cell_plan::{Draw, Look, Placed, RowKind, RowPlan};
use super::{
    ElementKind, MOD_BOLD, ParsedLine, VisualSlice, blockquote_gutter, cluster_display_width,
    cluster_width_at, string_display_width,
};
use crate::logic::editor::overlay::{OverlayKind, OverlaySet};
use unicode_segmentation::UnicodeSegmentation;

/// Glyph drawn in place of an unordered list marker (`-`, `*`, `+`).
pub(crate) const LIST_BULLET: char = '•';

/// What a run of text *is*, as far as styling goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// No element, not a sigil region.
    Plain,
    /// Markers / hidden-syntax region.
    Sigil,
    /// An expanded element or a whole revealed row: raw source, no modifiers.
    Revealed,
    /// Horizontal rule drawn as `─` x width.
    Rule,
    /// Text inside a fenced block.
    CodeText,
    /// Trailing pad of a code box.
    CodeBoxPad,
    /// The `properties` label in the top rule of a frontmatter box.
    FrontmatterTitle,
    /// A property row inside a frontmatter box: raw text, no markdown.
    FrontmatterText,
    /// The `│` blockquote gutter.
    BlockquoteBar,
    /// Bold, Italic, Strikethrough, InlineCode, Link, Image, Blockquote,
    /// WikiLink, Label, and non-sigil headings.
    Element(ElementKind),
    /// The marker region of a heading (H1, H2 or H3).
    ElementSigil(ElementKind),
    /// A line glyph of a table grid: a pipe or the delimiter rule.
    TableLine,
    /// Header cell text of a table with no element of its own.
    TableHeader,
    /// The mark at a cut edge of a table grid that scrolls sideways.
    TableEdge,
}

impl Role {
    /// The role for the spanner's `(kind, is_sigil_region)` key: the sigil
    /// flag matters only for no element and the three heading kinds.
    pub fn for_style(kind: Option<ElementKind>, sigil_region: bool) -> Role {
        match (kind, sigil_region) {
            (None, true) => Role::Sigil,
            (None, false) => Role::Plain,
            (
                Some(
                    k @ (ElementKind::HeadingH1 | ElementKind::HeadingH2 | ElementKind::HeadingH3),
                ),
                true,
            ) => Role::ElementSigil(k),
            (Some(k), _) => Role::Element(k),
        }
    }
}

/// A piece of text with one role and one emphasis mask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub role: Role,
    /// `MOD_BOLD | MOD_ITALIC | MOD_STRIKE`.
    pub mods: u8,
    /// Painted over the code-box background (see [`box_runs`]).
    pub code_box: bool,
    /// Overlay kinds covering this run (see [`mark_overlay`]).
    pub overlays: OverlaySet,
}

impl Run {
    pub fn new(text: impl Into<String>, role: Role, mods: u8) -> Run {
        Run {
            text: text.into(),
            role,
            mods,
            code_box: false,
            overlays: OverlaySet::default(),
        }
    }
}

/// Semantic runs for one visual line. See the module docs.
pub fn render_runs(
    content: &str,
    logical_line: &str,
    parsed: &ParsedLine,
    slice: VisualSlice,
    cursor_col: Option<usize>,
    available_width: u16,
) -> Vec<Run> {
    let plan = RowPlan::new(logical_line, parsed, cursor_col, slice.force_raw);
    // HR
    if slice.is_first && plan.kind() == RowKind::Rule {
        if cursor_col.is_some() {
            return vec![Run::new(content, Role::Sigil, 0)];
        }
        return vec![Run::new(
            "─".repeat(available_width as usize),
            Role::Rule,
            0,
        )];
    }
    let end = slice.start_col + content.chars().count();
    // Force-raw (inside fenced code block). Tabs expand to spaces (at the
    // editor's TAB_STOP) so the rendered width is deterministic — matching
    // `raw_display_width` (used to size the code box) — instead of a
    // literal tab whose width the terminal decides. `CodeText` paints like
    // plain text, so fenced code matches indented code.
    if plan.kind() == RowKind::Raw {
        if !content.contains('\t') {
            return vec![Run::new(content, Role::CodeText, 0)];
        }
        let mut expanded = String::with_capacity(content.len());
        plan.for_each_placed(slice.start_col, end, |p| push_source(&mut expanded, p));
        return vec![Run::new(expanded, Role::CodeText, 0)];
    }

    let elements = &parsed.elements;
    let mut runs: Vec<Run> = Vec::new();
    // Blockquote gutter: with the caret off the row, a `│` bar per nesting
    // depth (in `blockquote_bar`) stands in for the hidden `>` markers, on
    // every visual row. With the caret on the row the markers draw raw.
    if let Some(depth) = plan.gutter_depth() {
        runs.push(Run::new(blockquote_gutter(depth), Role::BlockquoteBar, 0));
    }
    let mut seg = String::new();
    let mut seg_look = Look::default();
    let flush = |seg: &mut String, look: Look, runs: &mut Vec<Run>| {
        if seg.is_empty() {
            return;
        }
        let text = std::mem::take(seg);
        if look.revealed {
            // A revealed element, or a row revealing in full, reads as raw
            // source under the caret rather than as a live link.
            runs.push(Run::new(text, Role::Revealed, 0));
        } else {
            let (role, mods) = drawn_role(look, elements);
            runs.push(Run::new(text, role, mods));
        }
    };
    plan.for_each_placed(slice.start_col, end, |p| match p.draw {
        Draw::Hidden => {
            flush(&mut seg, seg_look, &mut runs);
            seg_look = Look::default();
        }
        Draw::Placeholder(placeholder) => {
            flush(&mut seg, seg_look, &mut runs);
            runs.push(Run::new(placeholder, Role::Element(ElementKind::Image), 0));
            seg_look = Look::default();
        }
        Draw::Source | Draw::Glyph(_) | Draw::Fill { .. } => {
            if p.look != seg_look {
                flush(&mut seg, seg_look, &mut runs);
                seg_look = p.look;
            }
            push_source(&mut seg, p);
        }
    });
    flush(&mut seg, seg_look, &mut runs);
    match plan.grid_width() {
        Some(total) => cut_grid(runs, plan.grid_offset(), total, available_width.into()),
        None => runs,
    }
}

/// The window of a grid row that fits the pane (rule 16). `runs` draw the
/// whole row, `total` cells wide. `hidden` is how many cells of the row lie
/// left of the pane edge. A muted `‹` marks a cut on the left and a muted
/// `›` marks a cut on the right.
fn cut_grid(runs: Vec<Run>, hidden: usize, total: usize, width: usize) -> Vec<Run> {
    // Each mark takes one cell of the window. In a pane one cell wide with
    // cuts on both sides, `›` wins.
    let right = width > 0 && total > hidden + width;
    let left = hidden > 0 && width > usize::from(right);
    let (left, right) = (usize::from(left), usize::from(right));
    let mut out = Vec::new();
    if left == 1 {
        out.push(Run::new("‹", Role::TableEdge, 0));
    }
    out.extend(cut_cells(runs, hidden + left..hidden + width - right));
    if right == 1 {
        out.push(Run::new("›", Role::TableEdge, 0));
    }
    out
}

/// The part of `runs` in the cells of `window`. A cluster that an edge of
/// the window cuts draws as one space for each of its cells inside it.
fn cut_cells(runs: Vec<Run>, window: std::ops::Range<usize>) -> Vec<Run> {
    let mut out = Vec::new();
    let mut cell = 0;
    for run in runs {
        let mut text = String::new();
        for cluster in run.text.graphemes(true) {
            let width = cluster_display_width(cluster);
            let (start, end) = (cell, cell + width);
            cell = end;
            if start >= window.start && end <= window.end {
                text.push_str(cluster);
            } else {
                let inside = end.min(window.end).saturating_sub(start.max(window.start));
                text.extend(std::iter::repeat_n(' ', inside));
            }
        }
        if !text.is_empty() {
            out.push(Run { text, ..run });
        }
    }
    out
}

/// The role and the emphasis mask of a drawn, unrevealed run with `look`.
///
/// The emphasis mask of outer elements rides along, so a Link or WikiLink
/// nested in `**…**` or `*…*` keeps the bold or italic that the role of the
/// innermost element alone drops. A table header cell is bold: its own role
/// with no element, else the element's role with bold added.
fn drawn_role(look: Look, elements: &[super::Element]) -> (Role, u8) {
    if look.line {
        return (Role::TableLine, 0);
    }
    let role = Role::for_style(look.elem.map(|i| elements[i].kind), look.sigil);
    match role {
        _ if !look.header || look.sigil => (role, look.mods),
        Role::Plain => (Role::TableHeader, look.mods),
        _ => (role, look.mods | MOD_BOLD),
    }
}

/// Append what a drawn item shows: its glyph, its spaces for a tab, or its
/// source text.
fn push_source(out: &mut String, p: &Placed) {
    match p.draw {
        Draw::Glyph(glyph) => out.push(glyph),
        Draw::Fill { glyph } => out.extend(std::iter::repeat_n(glyph, p.width)),
        _ if p.text == "\t" => out.extend(std::iter::repeat_n(' ', p.width)),
        _ => out.push_str(p.text),
    }
}

/// Which fence of a frontmatter block a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontmatterFence {
    /// The first line of the block: drawn as a titled rule.
    Opening,
    /// The last line of the block: drawn as a plain rule.
    Closing,
}

/// The title in the opening rule of a frontmatter box.
pub const FRONTMATTER_TITLE: &str = "properties";

/// Semantic runs for the first visual line of a frontmatter fence row.
///
/// With the cursor off the row, the fence draws as a rule `width` columns
/// wide: the opening fence carries the title (`─ properties ───`), the
/// closing one is bare. A rule too narrow for the title is bare as well. With
/// the cursor on the row it shows the raw fence, so the reader can edit it.
pub fn frontmatter_fence_runs(
    fence: FrontmatterFence,
    content: &str,
    cursor_on_row: bool,
    width: u16,
) -> Vec<Run> {
    if cursor_on_row {
        return vec![Run::new(content, Role::Sigil, 0)];
    }
    let width = width as usize;
    let title_width = FRONTMATTER_TITLE.chars().count();
    // `─ ` before the title, one space and at least one `─` after it.
    let titled_min = 2 + title_width + 2;
    if fence == FrontmatterFence::Opening && width >= titled_min {
        return vec![
            Run::new("─ ", Role::Rule, 0),
            Run::new(FRONTMATTER_TITLE, Role::FrontmatterTitle, 0),
            Run::new(
                format!(" {}", "─".repeat(width - 2 - title_width - 1)),
                Role::Rule,
                0,
            ),
        ];
    }
    vec![Run::new("─".repeat(width), Role::Rule, 0)]
}

/// Semantic runs for the one row a folded frontmatter block draws: a rule
/// that carries the title and the property keys, `─ properties · tags, due ───`.
///
/// The keys are cut with `…` when the row is too narrow for them. A row too
/// narrow for the title is a bare rule. `width` is the pane width in columns.
pub fn frontmatter_summary_runs(keys: &[String], width: u16) -> Vec<Run> {
    use crate::logic::editor::markdown::string_display_width;
    let width = width as usize;
    let title_width = FRONTMATTER_TITLE.chars().count();
    // `─ ` + title, then at least ` ─` after it.
    let fixed = 2 + title_width;
    if width < fixed + 2 {
        return vec![Run::new("─".repeat(width), Role::Rule, 0)];
    }
    let mut runs = vec![
        Run::new("─ ", Role::Rule, 0),
        Run::new(FRONTMATTER_TITLE, Role::FrontmatterTitle, 0),
    ];
    let mut used = fixed;
    let joined = keys.join(", ");
    // ` · ` before the keys, one space and one `─` after them.
    let budget = (width - used).saturating_sub(3 + 2);
    if !joined.is_empty() && budget >= 1 {
        let shown = if string_display_width(&joined) <= budget {
            joined
        } else {
            let mut cut = String::new();
            let mut cut_width = 0;
            for ch in joined.chars() {
                let w = string_display_width(ch.encode_utf8(&mut [0; 4]));
                if cut_width + w + 1 > budget {
                    break;
                }
                cut.push(ch);
                cut_width += w;
            }
            cut.push('…');
            cut
        };
        let text = format!(" · {shown}");
        used += string_display_width(&text);
        runs.push(Run::new(text, Role::FrontmatterText, 0));
    }
    runs.push(Run::new(
        format!(" {}", "─".repeat(width.saturating_sub(used + 1))),
        Role::Rule,
        0,
    ));
    runs
}

/// Paint a property row's runs as frontmatter text. A row of a frontmatter
/// block renders force-raw, so its text arrives as [`Role::CodeText`].
pub fn as_frontmatter_text(runs: Vec<Run>) -> Vec<Run> {
    runs.into_iter()
        .map(|mut run| {
            if run.role == Role::CodeText {
                run.role = Role::FrontmatterText;
            }
            run
        })
        .collect()
}

/// Mark the code-box background on every run of a code-block visual line and
/// pad the line with a [`Role::CodeBoxPad`] run up to `box_width` display
/// columns, producing a solid rectangle hugging the block's widest line.
/// Content already wider than the box (the box was capped at editor width;
/// wider rows wrap) is left as-is.
///
/// Measures with the same cluster + tab-aware model as `raw_display_width`
/// (which sizes `box_width`), so the padding can never disagree with the
/// target on emoji presentation sequences or tabs.
pub fn box_runs(runs: Vec<Run>, box_width: u16) -> Vec<Run> {
    let mut width = 0usize;
    let mut out: Vec<Run> = runs
        .into_iter()
        .map(|mut r| {
            for g in r.text.graphemes(true) {
                width += cluster_width_at(g, width);
            }
            r.code_box = true;
            r
        })
        .collect();
    let target = box_width as usize;
    if width < target {
        let mut pad = Run::new(" ".repeat(target - width), Role::CodeBoxPad, 0);
        pad.code_box = true;
        out.push(pad);
    }
    out
}

/// Byte offset into `s` after consuming exactly `target_width` display
/// columns, or `s.len()` if `target_width` exceeds its width. Walks whole
/// grapheme clusters, measured with [`cluster_display_width`], so the result
/// never lands mid-cluster and agrees with wrap and cursor math.
fn byte_offset_for_display_width(s: &str, target_width: usize) -> usize {
    let mut consumed = 0usize;
    for (byte_pos, g) in s.grapheme_indices(true) {
        if consumed >= target_width {
            return byte_pos;
        }
        consumed += cluster_display_width(g);
    }
    s.len()
}

/// Split `runs` at the boundaries of a rendered-column range and add `kind` to
/// the overlapping portion. The one place column-to-byte accounting for a
/// partial overlay lives. Columns are plain cluster display widths (not
/// tab-stop aware), matching the rendered-column mapping the caller uses.
pub fn mark_overlay(runs: Vec<Run>, cols: std::ops::Range<usize>, kind: OverlayKind) -> Vec<Run> {
    if cols.is_empty() {
        return runs;
    }
    let mut result = Vec::new();
    let mut col = 0usize;

    for run in runs {
        let content: &str = &run.text;
        let run_width = string_display_width(content);
        let run_end = col + run_width;

        let overlap_start = cols.start.max(col);
        let overlap_end = cols.end.min(run_end);

        if overlap_start >= overlap_end {
            result.push(run);
        } else {
            let prefix_width = overlap_start - col;
            let marked_width = overlap_end - overlap_start;

            let prefix_byte = byte_offset_for_display_width(content, prefix_width);
            let marked_end =
                byte_offset_for_display_width(&content[prefix_byte..], marked_width) + prefix_byte;

            let piece = |text: &str| Run {
                text: text.to_string(),
                role: run.role,
                mods: run.mods,
                code_box: run.code_box,
                overlays: run.overlays,
            };
            if prefix_byte > 0 {
                result.push(piece(&content[..prefix_byte]));
            }
            let mut mid = piece(&content[prefix_byte..marked_end]);
            mid.overlays.insert(kind);
            result.push(mid);
            if marked_end < content.len() {
                result.push(piece(&content[marked_end..]));
            }
        }

        col = run_end;
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::editor::markdown::{
        MOD_BOLD, MOD_ITALIC, MOD_STRIKE, TAB_STOP, tab_width_at,
    };
    use crate::logic::editor::overlay::{OverlayKind, OverlaySet};

    fn runs(line: &str, cursor: Option<usize>, force_raw: bool, width: u16) -> Vec<Run> {
        let parsed = ParsedLine::parse(line);
        let slice = VisualSlice {
            force_raw,
            ..VisualSlice::first()
        };
        render_runs(line, line, &parsed, slice, cursor, width)
    }
    fn joined(rs: &[Run]) -> String {
        rs.iter().map(|r| r.text.as_str()).collect()
    }

    /// The runs of each row of a parsed table, with the caret at
    /// `caret` = (row, col) or off every row.
    fn table_runs(lines: &[&str], caret: Option<(usize, usize)>) -> Vec<Vec<Run>> {
        let owned: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
        let buf = crate::logic::editor::markdown::ParsedBuffer::parse_lines(&owned);
        (0..lines.len())
            .map(|i| {
                let cursor = caret.filter(|c| c.0 == i).map(|c| c.1);
                render_runs(
                    lines[i],
                    lines[i],
                    &buf.lines[i],
                    VisualSlice::first(),
                    cursor,
                    80,
                )
            })
            .collect()
    }

    fn roles(rs: &[Run]) -> Vec<(&str, Role, u8)> {
        rs.iter()
            .map(|r| (r.text.as_str(), r.role, r.mods))
            .collect()
    }

    /// The runs of each row of a parsed table with a grid of `widths`
    /// stamped on every row, with the caret off the table.
    fn grid_runs(lines: &[&str], widths: &[usize]) -> Vec<Vec<Run>> {
        scrolled_grid_runs(lines, widths, 0, 80)
    }

    /// [`grid_runs`] with the grid scrolled `offset` cells, in a pane
    /// `width` cells wide.
    fn scrolled_grid_runs(
        lines: &[&str],
        widths: &[usize],
        offset: usize,
        width: u16,
    ) -> Vec<Vec<Run>> {
        use crate::logic::editor::markdown::table::TableGrid;
        let owned: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
        let mut buf = crate::logic::editor::markdown::ParsedBuffer::parse_lines(&owned);
        for line in &mut buf.lines {
            line.set_table_grid(Some(TableGrid {
                widths: widths.into(),
                offset,
            }));
        }
        (0..lines.len())
            .map(|i| {
                render_runs(
                    lines[i],
                    lines[i],
                    &buf.lines[i],
                    VisualSlice::first(),
                    None,
                    width,
                )
            })
            .collect()
    }

    fn grid(lines: &[&str], widths: &[usize]) -> Vec<String> {
        grid_runs(lines, widths)
            .iter()
            .map(|rs| joined(rs))
            .collect()
    }

    fn scrolled(lines: &[&str], widths: &[usize], offset: usize, width: u16) -> Vec<String> {
        scrolled_grid_runs(lines, widths, offset, width)
            .iter()
            .map(|rs| joined(rs))
            .collect()
    }

    const WIDE: [&str; 2] = ["| Name | Role |", "|------|:----:|"];

    #[test]
    fn a_wide_grid_is_cut_with_a_right_mark() {
        let rows = scrolled_grid_runs(&WIDE, &[4, 4], 0, 10);
        assert_eq!(joined(&rows[0]), "│ Name │ ›");
        assert_eq!(joined(&rows[1]), "├──────┼─›");
        let last = rows[0].last().unwrap();
        assert_eq!((last.text.as_str(), last.role), ("›", Role::TableEdge));
    }

    #[test]
    fn a_scrolled_grid_shows_both_marks() {
        let rows = scrolled_grid_runs(&WIDE, &[4, 4], 4, 8);
        assert_eq!(joined(&rows[0]), "‹e │ Ro›");
        let first = &rows[0][0];
        assert_eq!((first.text.as_str(), first.role), ("‹", Role::TableEdge));
        // A grid scrolled to its end has no right mark.
        assert_eq!(scrolled(&WIDE, &[4, 4], 7, 8)[0], "‹ Role │");
    }

    #[test]
    fn a_wide_char_cut_at_an_edge_draws_spaces() {
        // The cut keeps each cell of a cut cluster as a space.
        // `a日本b` draws `a` in cell 0, `日` in 1-2, `本` in 3-4, `b` in 5.
        let cut = |window| joined(&cut_cells(vec![Run::new("a日本b", Role::Plain, 0)], window));
        assert_eq!(cut(2..6), " 本b");
        assert_eq!(cut(2..4), "  ");
        assert_eq!(cut(0..2), "a ");
        // In a row, the edge mark takes the cut half of `日`.
        let lines = ["| 日本 | x |", "|---|---|"];
        // `│ 日本 │ x │`: `日` draws in cells 2-3 and `本` in cells 4-5.
        assert_eq!(scrolled(&lines, &[4, 1], 3, 6)[0], "‹本 │›");
        // A mark on the first half of `日` leaves a space for the second.
        assert_eq!(scrolled(&lines, &[4, 1], 2, 6)[0], "‹ 本 ›");
        for row in scrolled(&lines, &[4, 1], 3, 6) {
            assert_eq!(string_display_width(&row), 6, "{row}");
        }
    }

    #[test]
    fn a_two_cell_pane_shows_both_marks() {
        assert_eq!(scrolled(&WIDE, &[4, 4], 1, 2)[0], "‹›");
        assert_eq!(scrolled(&WIDE, &[4, 4], 1, 1)[0], "›");
        assert_eq!(scrolled(&WIDE, &[4, 4], 0, 1)[0], "›");
        assert_eq!(scrolled(&WIDE, &[4, 4], 1, 0)[0], "");
    }

    #[test]
    fn a_grid_pads_cells_and_draws_lines() {
        let rows = grid(
            &[
                "| Name | Role |",
                "|------|:----:|",
                "| Ana | ed |",
                "| Bo |",
            ],
            &[4, 4],
        );
        assert_eq!(
            rows,
            [
                "│ Name │ Role │",
                "├──────┼──────┤",
                "│ Ana  │  ed  │",
                "│ Bo   │      │"
            ]
        );
    }

    #[test]
    fn a_grid_without_outer_pipes_gets_a_blank_cell_and_extra_columns() {
        // A blank cell stands in for each missing outer pipe (rule 7a), so
        // every row has the same width.
        let rows = grid(&["a | bb", "--|--:", "cc | d | e"], &[2, 2, 1]);
        assert_eq!(
            rows,
            ["  a  │ bb │    ", "─────┼────┼────", "  cc │  d │ e  "]
        );
        let rows = grid(&["| a | b", "|---|---|", "a | b |"], &[1, 1]);
        assert_eq!(rows, ["│ a │ b  ", "├───┼───┤", "  a │ b │"]);
        // The reverse: a trailing pipe over a delimiter row without one.
        let rows = grid(&["x |  |", ":--|:--"], &[1, 0]);
        assert_eq!(rows, ["  x │  │", "────┼───"]);
    }

    #[test]
    fn a_delimiter_with_a_trailing_pipe_keeps_its_outer_line_past_missing_cells() {
        let rows = grid(&["| a |", "|---|", "| b | c |"], &[1, 1]);
        assert_eq!(rows, ["│ a │   │", "├───┼───┤", "│ b │ c │"]);
    }

    #[test]
    fn an_alias_in_the_header_draws_one_more_rule_segment() {
        // A known limit (spec amendment of 2026-12-08): GFM counts the alias
        // pipe, the editor joins the link.
        let rows = grid(&["| [[a|b]] | c |", "|---|---|---|"], &[3, 1]);
        assert_eq!(rows, ["│ a|b │ c │", "├─────┼───┼──┤"]);
    }

    #[test]
    fn grid_lines_are_table_line_runs_and_the_header_is_bold() {
        let rows = grid_runs(&["| Name | Role |", "|------|:----:|"], &[4, 4]);
        assert_eq!(
            roles(&rows[0]),
            vec![
                ("│", Role::TableLine, 0),
                (" ", Role::Plain, 0),
                ("Name", Role::TableHeader, 0),
                (" ", Role::Plain, 0),
                ("│", Role::TableLine, 0),
                (" ", Role::Plain, 0),
                ("Role", Role::TableHeader, 0),
                (" ", Role::Plain, 0),
                ("│", Role::TableLine, 0),
            ]
        );
        assert!(
            rows[1].iter().all(|r| r.role == Role::TableLine),
            "{:?}",
            rows[1]
        );
    }

    #[test]
    fn a_tab_in_a_cell_is_one_space() {
        assert_eq!(grid(&["| a\tb |", "|---|"], &[3]), ["│ a b │", "├─────┤"]);
    }

    #[test]
    fn wide_chars_pad_by_width() {
        let rows = grid(&["| 日本 | x |", "|---|---|", "| a | b |"], &[4, 1]);
        assert_eq!(rows, ["│ 日本 │ x │", "├──────┼───┤", "│ a    │ b │"]);
    }

    #[test]
    fn cell_widths_are_drawn_widths() {
        let width = |cell: &str, numbers: &[(usize, usize)]| {
            // A body row: a header cell with an alias pipe makes no table.
            let lines = [
                "| h |".to_string(),
                "|---|".to_string(),
                format!("| {cell} |"),
            ];
            let mut buf = crate::logic::editor::markdown::ParsedBuffer::parse_lines(&lines);
            buf.lines[2].set_footnote_numbers(&lines[2], numbers);
            let range = buf.lines[2].table_row().unwrap().cells[0].clone();
            RowPlan::flat(&lines[2], &buf.lines[2]).cell_text_width(range)
        };
        assert_eq!(width("[docs](https://example.com)", &[]), 4);
        // The editor draws a wikilink as its whole target text.
        assert_eq!(width("[[a|b]]", &[]), 3);
        assert_eq!(width("`abc`", &[]), 3);
        assert_eq!(width("[^n]", &[(2, 1)]), 1);
        assert_eq!(width("a\tb", &[]), 3);
        assert_eq!(width("日本", &[]), 4);
    }

    #[test]
    fn a_raw_table_mutes_its_pipes_and_bolds_its_header() {
        let rows = table_runs(&["| Name | **Role** |", "|---|---|", "| a | b |"], None);
        let bold = Role::Element(ElementKind::Bold);
        assert_eq!(
            roles(&rows[0]),
            vec![
                ("|", Role::Sigil, 0),
                (" ", Role::Plain, 0),
                ("Name", Role::TableHeader, 0),
                (" ", Role::Plain, 0),
                ("|", Role::Sigil, 0),
                (" ", Role::Plain, 0),
                ("Role", bold, MOD_BOLD),
                (" ", Role::Plain, 0),
                ("|", Role::Sigil, 0),
            ]
        );
        assert_eq!(roles(&rows[1]), vec![("|---|---|", Role::Sigil, 0)]);
        assert_eq!(
            roles(&rows[2]),
            vec![
                ("|", Role::Sigil, 0),
                (" a ", Role::Plain, 0),
                ("|", Role::Sigil, 0),
                (" b ", Role::Plain, 0),
                ("|", Role::Sigil, 0),
            ]
        );
    }

    #[test]
    fn a_table_in_a_quote_mutes_its_pipes() {
        // Rule 14: muted pipes and a bold header, in a quote too.
        let rows = table_runs(&["> | a | b |", "> |---|---|"], None);
        let quote = Role::Element(ElementKind::Blockquote);
        assert_eq!(
            roles(&rows[0]),
            vec![
                ("│ ", Role::BlockquoteBar, 0),
                ("|", Role::Sigil, 0),
                (" ", quote, 0),
                ("a", quote, MOD_BOLD),
                (" ", quote, 0),
                ("|", Role::Sigil, 0),
                (" ", quote, 0),
                ("b", quote, MOD_BOLD),
                (" ", quote, 0),
                ("|", Role::Sigil, 0),
            ]
        );
        assert_eq!(
            roles(&rows[1]),
            vec![
                ("│ ", Role::BlockquoteBar, 0),
                ("|---|---|", Role::Sigil, 0)
            ]
        );
    }

    #[test]
    fn a_raw_table_header_inside_an_element_adds_bold() {
        let rows = table_runs(&["| *it* | [l](u) |", "|---|---|"], None);
        let italic = rows[0].iter().find(|r| r.text == "it").unwrap();
        assert_eq!(italic.role, Role::Element(ElementKind::Italic));
        assert_eq!(italic.mods, MOD_ITALIC | MOD_BOLD);
        let link = rows[0].iter().find(|r| r.text == "l").unwrap();
        assert_eq!(
            (link.role, link.mods),
            (Role::Element(ElementKind::Link), MOD_BOLD)
        );
    }

    #[test]
    fn a_raw_table_follows_reveal_inside_cells() {
        // The caret inside `**Role**` reveals its stars (rule 11).
        let rows = table_runs(&["| Name | **Role** |", "|---|---|"], Some((0, 11)));
        assert_eq!(
            roles(&rows[0]),
            vec![
                ("|", Role::Sigil, 0),
                (" ", Role::Plain, 0),
                ("Name", Role::TableHeader, 0),
                (" ", Role::Plain, 0),
                ("|", Role::Sigil, 0),
                (" ", Role::Plain, 0),
                ("**Role**", Role::Revealed, 0),
                (" ", Role::Plain, 0),
                ("|", Role::Sigil, 0),
            ]
        );
    }

    #[test]
    fn an_image_in_a_revealed_heading_draws_its_source_and_no_placeholder() {
        // The caret on the `#` reveals the heading, and so the image source.
        // The placeholder hides while its source draws (ADR 0076).
        let line = "# ![a](u) x";
        let parsed = ParsedLine::parse(line);
        let placeholder = parsed.image_placeholders[0].placeholder.clone();
        let on = render_runs(line, line, &parsed, VisualSlice::first(), Some(0), 80);
        assert_eq!(joined(&on), line);
        let off = render_runs(line, line, &parsed, VisualSlice::first(), None, 80);
        assert_eq!(joined(&off), format!("# {placeholder} x"));
    }

    #[test]
    fn revealed_segments_carry_no_modifiers() {
        let rs = runs("**bold**", Some(3), false, 40);
        assert_eq!(joined(&rs), "**bold**");
        let revealed: Vec<_> = rs.iter().filter(|r| r.role == Role::Revealed).collect();
        assert!(!revealed.is_empty());
        assert!(revealed.iter().all(|r| r.mods == 0), "{rs:?}");
    }

    #[test]
    fn a_rule_line_in_a_code_fence_draws_its_raw_text() {
        // Inside a fence the row is code: `---` is text, not a rule, on
        // every visual line and with the caret on or off the row.
        for line in ["---", "***", "___", "  ---"] {
            let parsed = ParsedLine::parse(line);
            let width = line.chars().count();
            for (start_col, is_first) in [(0, true), (2, false)] {
                let slice = VisualSlice {
                    start_col,
                    is_first,
                    force_raw: true,
                };
                let content: String = line.chars().skip(start_col).take(width).collect();
                for cursor in [None, Some(0)] {
                    let rs = render_runs(&content, line, &parsed, slice, cursor, 12);
                    assert_eq!(
                        rs,
                        vec![Run::new(content.clone(), Role::CodeText, 0)],
                        "{line:?} start {start_col} caret {cursor:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn hr_rule_is_as_wide_as_the_width_given() {
        let rs = runs("---", None, false, 12);
        assert_eq!(rs, vec![Run::new("─".repeat(12), Role::Rule, 0)]);
    }

    #[test]
    fn hr_row_under_the_caret_shows_source() {
        let rs = runs("---", Some(1), false, 12);
        assert_eq!(rs, vec![Run::new("---", Role::Sigil, 0)]);
    }

    #[test]
    fn force_raw_is_code_text_with_tabs_expanded() {
        let rs = runs("\tx", None, true, 40);
        assert_eq!(
            rs,
            vec![Run::new(
                format!("{}x", " ".repeat(TAB_STOP)),
                Role::CodeText,
                0
            )]
        );
        let plain = runs("a b", None, true, 40);
        assert_eq!(plain, vec![Run::new("a b", Role::CodeText, 0)]);
    }

    #[test]
    fn bold_text_is_element_bold_with_bold_mask() {
        let rs = runs("**bold**", None, false, 40);
        assert_eq!(joined(&rs), "bold");
        assert!(
            rs.iter().any(|r| r.role == Role::Element(ElementKind::Bold)
                && r.mods & MOD_BOLD != 0
                && r.text == "bold"),
            "{rs:?}"
        );
    }

    #[test]
    fn strikethrough_text_carries_strike_mask() {
        let rs = runs("~~gone~~", None, false, 40);
        assert_eq!(joined(&rs), "gone");
        assert!(rs.iter().any(|r| r.mods & MOD_STRIKE != 0));
    }

    #[test]
    fn italic_link_keeps_italic_mask_on_link_role() {
        let rs = runs("*[text](http://x)*", None, false, 40);
        assert_eq!(joined(&rs), "text");
        assert!(
            rs.iter().any(|r| r.role == Role::Element(ElementKind::Link)
                && r.mods & MOD_ITALIC != 0
                && r.text.contains("text")),
            "{rs:?}"
        );
    }

    #[test]
    fn unordered_marker_draws_as_bullet_off_the_caret_line() {
        for src in ["- item", "* item", "+ item", "  - item"] {
            let rs = runs(src, None, false, 40);
            let text = joined(&rs);
            assert!(text.contains("• item"), "{src}: {rs:?}");
            assert!(!text.contains(['-', '*', '+']), "{src}: {rs:?}");
        }
    }

    #[test]
    fn task_item_keeps_bullet_before_checkbox() {
        assert_eq!(joined(&runs("- [ ] todo", None, false, 40)), "• [ ] todo");
    }

    #[test]
    fn unordered_marker_stays_raw_on_the_caret_line() {
        let rs = runs("* item", Some(3), false, 40);
        assert_eq!(joined(&rs), "* item");
    }

    #[test]
    fn ordered_marker_and_dashes_in_text_are_untouched() {
        assert_eq!(joined(&runs("1. item", None, false, 40)), "1. item");
        assert_eq!(joined(&runs("- a - b", None, false, 40)), "• a - b");
    }

    #[test]
    fn blockquote_gutter_is_the_bar_role() {
        let rs = runs("> quoted", None, false, 40);
        assert_eq!(
            rs.first(),
            Some(&Run::new(blockquote_gutter(1), Role::BlockquoteBar, 0))
        );
    }

    #[test]
    fn image_placeholder_is_element_image_without_mods() {
        let rs = runs("a ![alt](pic.gif) b", None, false, 40);
        assert!(
            rs.iter()
                .any(|r| r.role == Role::Element(ElementKind::Image) && r.mods == 0),
            "{rs:?}"
        );
    }

    #[test]
    fn a_marker_reveals_raw_under_the_cursor() {
        let revealed = runs("see [^woz] x", Some(6), false, 40);
        assert!(joined(&revealed).contains("[^woz]"), "{revealed:?}");
        let rs = runs("see [^woz] x", None, false, 40);
        assert_eq!(joined(&rs), "see woz x");
        assert!(
            rs.iter()
                .any(|r| r.role == Role::Element(ElementKind::FootnoteMarker) && r.text == "woz"),
            "{rs:?}"
        );
    }

    #[test]
    fn a_definition_label_reveals_raw_under_the_cursor() {
        let revealed = runs("[^woz]: def x", Some(3), false, 40);
        assert!(joined(&revealed).contains("[^woz]:"), "{revealed:?}");
        let rs = runs("[^woz]: def x", None, false, 40);
        assert_eq!(joined(&rs), "woz def x");
        assert!(
            rs.iter().any(
                |r| r.role == Role::Element(ElementKind::FootnoteDefinition) && r.text == "woz"
            ),
            "{rs:?}"
        );
    }

    #[test]
    fn heading_marker_is_a_sigil_role() {
        let rs = runs("# Title", None, false, 40);
        assert!(
            rs.iter()
                .any(|r| r.role == Role::ElementSigil(ElementKind::HeadingH1)),
            "{rs:?}"
        );
        assert!(
            rs.iter()
                .any(|r| r.role == Role::Element(ElementKind::HeadingH1) && r.text == "Title")
        );
    }

    #[test]
    fn for_style_is_injective_on_distinct_styles() {
        use ElementKind::*;
        let all = [
            Bold,
            Italic,
            Strikethrough,
            InlineCode,
            Link,
            Image,
            HeadingH1,
            HeadingH2,
            HeadingH3,
            Blockquote,
            WikiLink,
            Label,
            FootnoteMarker,
            FootnoteDefinition,
        ];
        let mut seen = std::collections::HashSet::new();
        assert!(seen.insert(Role::for_style(None, false)));
        assert!(seen.insert(Role::for_style(None, true)));
        for k in all {
            let plain = Role::for_style(Some(k), false);
            let sig = Role::for_style(Some(k), true);
            assert!(seen.insert(plain), "{k:?}");
            if matches!(k, HeadingH1 | HeadingH2 | HeadingH3) {
                assert_ne!(plain, sig);
                assert!(seen.insert(sig), "{k:?}");
            } else {
                assert_eq!(plain, sig, "{k:?} ignores the sigil flag");
            }
        }
        assert_eq!(seen.len(), 2 + 14 + 3);
    }

    // ---- overlay / code-box passes -------------------------------------

    fn r(text: &str) -> Run {
        Run::new(text, Role::Plain, 0)
    }

    #[test]
    fn mark_overlay_splits_runs_at_the_column_boundaries() {
        let out = mark_overlay(vec![r("hello "), r("world")], 3..8, OverlayKind::Match);
        let texts: Vec<_> = out.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(texts, vec!["hel", "lo ", "wo", "rld"]);
        let marked: Vec<_> = out
            .iter()
            .map(|x| x.overlays.contains(OverlayKind::Match))
            .collect();
        assert_eq!(marked, vec![false, true, true, false]);
    }

    #[test]
    fn mark_overlay_counts_wide_clusters_as_two_cells() {
        let out = mark_overlay(vec![r("a😀b")], 1..3, OverlayKind::Selection);
        let marked: String = out
            .iter()
            .filter(|x| x.overlays.contains(OverlayKind::Selection))
            .map(|x| x.text.as_str())
            .collect();
        assert_eq!(marked, "😀");
        assert_eq!(joined(&out), "a😀b");
    }

    #[test]
    fn mark_overlay_respects_emoji_cluster_width() {
        // "a❤️b": ❤️ (U+2764 + VS16) is 2 columns. Marking 1..3 covers exactly
        // the heart, never splitting the cluster nor bleeding into 'b'.
        let heart = "\u{2764}\u{FE0F}";
        let out = mark_overlay(vec![r(&format!("a{heart}b"))], 1..3, OverlayKind::Selection);
        let marked: String = out
            .iter()
            .filter(|x| x.overlays.contains(OverlayKind::Selection))
            .map(|x| x.text.as_str())
            .collect();
        assert_eq!(marked, heart);
        for x in &out {
            assert!(
                !x.text.contains('\u{2764}') || x.text.contains(heart),
                "cluster split: {:?}",
                x.text
            );
        }
    }

    #[test]
    fn mark_overlay_stacks_kinds_on_one_run() {
        let a = mark_overlay(vec![r("abc")], 0..3, OverlayKind::Selection);
        let b = mark_overlay(a, 0..3, OverlayKind::TaskBox);
        assert_eq!(b.len(), 1);
        assert_eq!(
            b[0].overlays.iter().collect::<Vec<_>>(),
            vec![OverlayKind::TaskBox, OverlayKind::Selection]
        );
    }

    #[test]
    fn mark_overlay_empty_range_is_a_no_op() {
        let runs = vec![r("abc")];
        assert_eq!(mark_overlay(runs.clone(), 2..2, OverlayKind::Match), runs);
    }

    #[test]
    fn box_runs_pads_to_width_with_a_background_only_pad_run() {
        let out = box_runs(vec![r("ab")], 6);
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|x| x.code_box));
        assert_eq!(out[0].text, "ab");
        assert_eq!(out[1].text, "    ");
        assert_eq!(out[1].role, Role::CodeBoxPad);
        assert_eq!(out[1].mods, 0);
        assert_eq!(out[1].overlays, OverlaySet::default());
    }

    #[test]
    fn box_runs_measures_emoji_clusters_at_full_width() {
        // "a❤️" is 3 columns; a box of 3 needs no pad run.
        let content = "a\u{2764}\u{FE0F}";
        assert_eq!(
            crate::logic::editor::markdown::raw_display_width(content),
            3
        );
        let out = box_runs(vec![r(content)], 3);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, content);
        assert!(out[0].code_box);
    }

    #[test]
    fn box_runs_is_tab_stop_aware() {
        // A literal tab at column 1 measures to the next stop, not 1 cell.
        let tab = tab_width_at(1);
        let out = box_runs(vec![r("a\t")], (1 + tab + 2) as u16);
        assert_eq!(out.last().map(|x| x.text.len()), Some(2));
    }

    #[test]
    fn box_runs_leaves_wider_content_unpadded() {
        let out = box_runs(vec![r("abcdef")], 3);
        assert_eq!(out.len(), 1);
        assert!(out[0].code_box);
    }

    // ── footnote numbers (Task 11) ──────────────────────────────────────

    use crate::logic::editor::markdown::StampChange;

    /// `line` parsed and stamped with `numbers` (element start, number).
    fn stamped(line: &str, numbers: &[(usize, usize)]) -> ParsedLine {
        let mut parsed = ParsedLine::parse(line);
        parsed.set_footnote_numbers(line, numbers);
        parsed
    }

    fn stamped_runs(line: &str, numbers: &[(usize, usize)], cursor: Option<usize>) -> Vec<Run> {
        let parsed = stamped(line, numbers);
        render_runs(line, line, &parsed, VisualSlice::first(), cursor, 80)
    }

    #[test]
    fn a_stamped_marker_draws_its_number() {
        let rs = stamped_runs("by hand[^woz].", &[(7, 1)], None);
        assert_eq!(joined(&rs), "by hand¹.");
        assert!(
            rs.iter()
                .any(|r| r.role == Role::Element(ElementKind::FootnoteMarker) && r.text == "¹"),
            "{rs:?}"
        );
    }

    #[test]
    fn a_two_digit_number_takes_two_cells() {
        let line = "by hand[^woz].";
        let rs = stamped_runs(line, &[(7, 12)], None);
        assert_eq!(joined(&rs), "by hand¹².");
        let parsed = stamped(line, &[(7, 12)]);
        let visible = crate::logic::editor::markdown::reveal::visible_positions_with(
            line, &parsed, None, false,
        );
        assert_eq!(visible[7..13].iter().filter(|v| **v).count(), 2);
    }

    #[test]
    fn the_caret_on_a_stamped_marker_shows_the_raw_text() {
        let rs = stamped_runs("by hand[^woz].", &[(7, 1)], Some(9));
        assert_eq!(joined(&rs), "by hand[^woz].");
    }

    #[test]
    fn a_click_after_a_number_lands_on_the_next_character() {
        let line = "by hand[^woz].";
        let parsed = stamped(line, &[(7, 1)]);
        // `by hand¹.`: the `.` is drawn at cell 8.
        let col = crate::logic::editor::markdown::reveal::rendered_col_to_logical_with(
            line,
            &parsed,
            VisualSlice::first(),
            8,
            None,
        );
        assert_eq!(col, 13);
        let back = crate::logic::editor::markdown::reveal::rendered_col_with_reveal(
            line,
            &parsed,
            VisualSlice::first(),
            13,
            None,
        );
        assert_eq!(back, 8);
    }

    #[test]
    fn a_click_on_any_digit_lands_at_the_marker_start() {
        use crate::logic::editor::markdown::reveal::rendered_col_to_logical_with;
        let line = "a[^woz]b";
        let parsed = stamped(line, &[(1, 12)]);
        // `a¹²b`: both digits map to the `[`, and `b` to itself.
        let at =
            |cell| rendered_col_to_logical_with(line, &parsed, VisualSlice::first(), cell, None);
        assert_eq!(at(1), 1);
        assert_eq!(at(2), 1, "the second digit is not inside the marker");
        assert_eq!(at(3), 7);
    }

    #[test]
    fn a_numbered_definition_draws_number_space_text() {
        assert_eq!(
            joined(&stamped_runs("[^woz]: Steve", &[(0, 1)], None)),
            "¹ Steve"
        );
        assert_eq!(
            joined(&stamped_runs("[^woz]:Steve", &[(0, 1)], None)),
            "¹ Steve"
        );
        assert_eq!(joined(&stamped_runs("[^woz]:", &[(0, 1)], None)), "¹");
    }

    #[test]
    fn a_number_too_long_for_its_slots_keeps_the_label() {
        let line = "[^é]";
        let mut parsed = ParsedLine::parse(line);
        assert_eq!(
            parsed.set_footnote_numbers(line, &[(0, 1234)]),
            StampChange::None
        );
        assert!(parsed.footnote_numbers().is_empty());
        let rs = render_runs(line, line, &parsed, VisualSlice::first(), None, 80);
        assert_eq!(joined(&rs), "é");
    }

    #[test]
    fn set_footnote_numbers_reports_a_change() {
        let line = "a [^x]";
        let mut parsed = ParsedLine::parse(line);
        assert_eq!(
            parsed.set_footnote_numbers(line, &[(2, 1)]),
            StampChange::Slots
        );
        assert_eq!(
            parsed.set_footnote_numbers(line, &[(2, 1)]),
            StampChange::None
        );
        assert_eq!(
            parsed.set_footnote_numbers(line, &[(2, 4)]),
            StampChange::Glyphs
        );
        assert_eq!(
            parsed.set_footnote_numbers(line, &[(2, 12)]),
            StampChange::Slots
        );
        assert_eq!(parsed.set_footnote_numbers(line, &[]), StampChange::Slots);
    }

    #[test]
    fn a_pair_that_starts_no_footnote_gives_no_stamp() {
        let line = "a [^x] b";
        let mut parsed = ParsedLine::parse(line);
        assert_eq!(
            parsed.set_footnote_numbers(line, &[(0, 1)]),
            StampChange::None
        );
        assert_eq!(parsed.glyph_at(2), None);
        assert!(parsed.shows_content(4), "the label shows");
    }
}
