//! Terminal-free cell arithmetic for the markdown editor: where a logical
//! column lands on screen once the sigils the caret has not revealed are
//! concealed, and the inverse, plus the wrap mask. Each function here is an
//! adapter over the row's cell plan (`cell_plan`), which decides
//! what each char draws as for the renderer too. See ADR-0049 and ADR 0076.

use super::cell_plan::RowPlan;
use super::{ParsedLine, VisualSlice};

/// Rendered screen column for `cursor_col`, treating that same column as
/// the caret — so the markdown element it lands in counts as revealed.
///
/// Correct for mapping the real caret. To map an arbitrary column (a
/// selection edge, a **replace preview** span boundary) use
/// [`rendered_col_with_reveal`] and pass the caret separately:
/// otherwise the mapper reveals whatever element the *boundary* touches,
/// counts that element's hidden sigils as drawn, and the highlight lands
/// right of the text it belongs to.
pub fn rendered_cursor_col_with(
    logical_line: &str,
    parsed: &ParsedLine,
    visual_start_col: usize,
    cursor_col: usize,
    is_first_visual_line: bool,
    force_raw: bool,
) -> usize {
    rendered_col_with_reveal(
        logical_line,
        parsed,
        VisualSlice {
            start_col: visual_start_col,
            is_first: is_first_visual_line,
            force_raw,
        },
        cursor_col,
        Some(cursor_col),
    )
}

/// Rendered screen column for `target_col`, with element reveal driven by
/// `reveal_col` — the row's real caret column, or `None` when the caret is
/// on another row.
///
/// The split matters because `render_runs` reveals only the element under
/// the *caret*. Any mapping that assumed the measured column was the caret
/// would disagree with what was actually drawn.
pub fn rendered_col_with_reveal(
    logical_line: &str,
    parsed: &ParsedLine,
    slice: VisualSlice,
    cursor_col: usize,
    reveal_col: Option<usize>,
) -> usize {
    RowPlan::new(logical_line, parsed, reveal_col, slice.force_raw)
        .cell_of(slice.start_col, cursor_col)
}

/// The wrap mask: per char of the row, whether it draws. The cell plan
/// decides (ADR 0076).
pub fn visible_positions_with(
    logical_line: &str,
    parsed: &ParsedLine,
    cursor_col: Option<usize>,
    force_raw: bool,
) -> Vec<bool> {
    RowPlan::new(logical_line, parsed, cursor_col, force_raw).visible()
}

/// Whether the caret's own row reveals in full rather than element-wise.
///
/// **Reveal** is scoped to the element under the caret, and at end of line
/// there is no element under the caret — `elem_at` is half-open — so a row
/// that is *entirely* concealed markdown (`[](url)`, `**<br/>**`) reveals
/// nothing and draws nothing, while the caret sits on it. A row the caret
/// is on must never be invisible, so the whole row reveals instead.
///
/// A fact about the logical row, not about a visual slice of it, so both
/// the wrap mask and the renderer derive it from the same predicate and
/// cannot disagree. The empty-content fallback this replaces was keyed on
/// the *slice* — which is decided by the wrap that the mask feeds, and so
/// could never be stated as a hint. The cell plan decides (ADR 0076).
pub(crate) fn row_reveals_whole(
    logical_line: &str,
    parsed: &ParsedLine,
    cursor_col: Option<usize>,
    force_raw: bool,
) -> bool {
    // Only the caret's row can reveal in full. The display asks for every
    // row it marks, so a row without the caret skips the plan's row facts.
    cursor_col.is_some()
        && RowPlan::new(logical_line, parsed, cursor_col, force_raw).reveals_whole_row()
}

/// Logical column for the cell at `rendered_col`, inverse of
/// [`rendered_col_with_reveal`].
///
/// `reveal_col` is the row's real caret column, or `None` when the caret is
/// on another row — the same value the render loop passes as `cursor_col`.
/// It has to be threaded here because `render_runs` reveals the element
/// under the caret, and a revealed element's sigils occupy cells: measuring
/// the row as if nothing were revealed put every column past the first
/// revealed sigil out by the width of what was wrongly skipped.
pub fn rendered_col_to_logical_with(
    logical_line: &str,
    parsed: &ParsedLine,
    slice: VisualSlice,
    rendered_col: usize,
    reveal_col: Option<usize>,
) -> usize {
    RowPlan::new(logical_line, parsed, reveal_col, slice.force_raw)
        .col_at(slice.start_col, rendered_col)
}
