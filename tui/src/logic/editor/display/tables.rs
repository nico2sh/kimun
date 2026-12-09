//! The tables of one editor display (ADR 0077): where each top-level table
//! is, how wide its columns draw, which table the cursor reveals, and which
//! rows draw as a grid and do not wrap.
//!
//! The display owns one [`TableState`]. It rebuilds or patches it when the
//! text changes, and stamps the grids on the parsed rows on every update.

use std::ops::Range;
use std::sync::Arc;

use crate::logic::editor::markdown::cell_plan::RowPlan;
use crate::logic::editor::markdown::table::{TableGrid, TableRowRole};
use crate::logic::editor::markdown::{ParsedBuffer, ParsedLine};
use crate::logic::editor::parse_incremental::table_ranges_from_kinds;
use crate::ropetext::Text;

/// The tables of a note and how each one draws.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct TableState {
    /// Every top-level table of the note, sorted by row. Rebuilt when the
    /// text changes.
    spans: Vec<TableSpan>,
    /// The index in `spans` of the table that holds the cursor row: it
    /// shows its raw text. A display that shows no caret row never reveals
    /// one. A rebuild clears it unless the reveal is held, and the next
    /// stamp decides it again.
    revealed: Option<usize>,
    /// While set, `revealed` keeps its value: a drag over a grid does not
    /// reveal it ([`Self::hold`]).
    held: bool,
    /// Per logical row: the row draws as a grid, so it lays out as one
    /// visual line. Empty when the note has no table.
    no_wrap: Vec<bool>,
    /// The row count of the last stamp. After a change, the rows under
    /// the edit have new numbers.
    row_count: usize,
}

/// One top-level table of the note, and the grid it draws off the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TableSpan {
    /// The rows of the table, header first.
    rows: Range<usize>,
    /// The drawn width of each column: the widest cell text of the column
    /// over the header and the body rows.
    widths: Arc<[usize]>,
    /// The cells the grid is scrolled to the left.
    offset: usize,
}

impl TableState {
    /// Rebuild the spans from `parsed`, the parse of `text`: every
    /// top-level table, with the widths of its columns. Each offset starts
    /// at 0.
    pub(super) fn rebuild(&mut self, parsed: &ParsedBuffer, text: &Text) {
        let held = self.held_start();
        self.spans = table_ranges_from_kinds(&parsed.kinds, &parsed.lines)
            .into_iter()
            .map(|rows| measure(parsed, text, rows))
            .collect();
        self.keep_held(held);
    }

    /// Update the spans after an incremental parse of `damaged`: a table
    /// that overlaps the edit measures again, and any other table keeps its
    /// widths. The line count did not change, so an untouched table keeps
    /// its rows. Every offset goes back to 0 (rule 18).
    pub(super) fn patch(&mut self, parsed: &ParsedBuffer, text: &Text, damaged: Range<usize>) {
        let held = self.held_start();
        let old = std::mem::take(&mut self.spans);
        self.spans = table_ranges_from_kinds(&parsed.kinds, &parsed.lines)
            .into_iter()
            .map(|rows| {
                let untouched = rows.end <= damaged.start || rows.start >= damaged.end;
                match old.iter().find(|t| t.rows == rows) {
                    Some(span) if untouched => TableSpan {
                        rows,
                        widths: span.widths.clone(),
                        offset: 0,
                    },
                    _ => measure(parsed, text, rows),
                }
            })
            .collect();
        self.keep_held(held);
    }

    /// Decide which table the cursor row reveals, unless the reveal is
    /// held, then stamp each table row of `lines`: a grid off the revealed
    /// table, none on it. Returns the rows whose stamp or no-wrap hint
    /// changed, sorted: their masks and their wrap rebuild. Also keeps the
    /// no-wrap hints in step, on a frame where the text, the reveal or a
    /// stamp changed.
    ///
    /// `edit_start` is the first row of the edit that changed the row
    /// count, when the display knows it: the hints of later rows compare
    /// with their old rows, which had other numbers.
    pub(super) fn stamp(
        &mut self,
        lines: &mut [ParsedLine],
        cursor_row: usize,
        text_changed: bool,
        edit_start: Option<usize>,
    ) -> Vec<usize> {
        let was_revealed = self.revealed;
        if !self.held {
            self.revealed = self.spans.iter().position(|t| t.rows.contains(&cursor_row));
        }
        let mut changed = Vec::new();
        for (i, span) in self.spans.iter().enumerate() {
            let grid = (self.revealed != Some(i)).then(|| TableGrid {
                widths: span.widths.clone(),
                offset: span.offset,
            });
            for row in span.rows.clone() {
                if let Some(line) = lines.get_mut(row)
                    && line.set_table_grid(grid.clone())
                {
                    changed.push(row);
                }
            }
        }
        // The no-wrap hints follow the stamps. A parse replaces rows with no
        // stamp, so a row can flip with no stamp change: compare the whole
        // list, and relayout each row that flipped.
        let row_count = lines.len();
        let stale = text_changed
            || self.row_count != row_count
            || was_revealed != self.revealed
            || !changed.is_empty()
            || self.no_wrap.len() != if self.spans.is_empty() { 0 } else { row_count };
        if !stale {
            return changed;
        }
        let no_wrap = if self.spans.is_empty() {
            Vec::new()
        } else {
            let mut no_wrap = vec![false; row_count];
            for (i, span) in self.spans.iter().enumerate() {
                if self.revealed != Some(i) {
                    for row in span.rows.clone().filter(|&r| r < row_count) {
                        no_wrap[row] = true;
                    }
                }
            }
            no_wrap
        };
        let old_count = std::mem::replace(&mut self.row_count, row_count);
        let delta = row_count as isize - old_count as isize;
        // An old row before the edit keeps its number. Any later row moved
        // by the row delta. A row count change with no known edit start
        // lays the whole note out again, so it needs no compare.
        let new_index = |row: usize| match edit_start {
            Some(start) if row >= start => row.checked_add_signed(delta),
            Some(_) => Some(row),
            None if delta == 0 => Some(row),
            None => None,
        };
        if no_wrap != self.no_wrap || delta != 0 {
            let flag = |list: &[bool], row: usize| list.get(row).copied().unwrap_or(false);
            let mut was = vec![false; row_count];
            for (row, _) in self.no_wrap.iter().enumerate().filter(|(_, on)| **on) {
                if let Some(at) = new_index(row).filter(|&at| at < row_count) {
                    was[at] = true;
                }
            }
            changed.extend((0..row_count).filter(|&row| flag(&no_wrap, row) != was[row]));
            self.no_wrap = no_wrap;
        }
        // A revealed table's rows keep no stamp, so after a row count
        // change they report no change of their own: report them all.
        if old_count != row_count
            && let Some(rows) = self.revealed_rows()
        {
            changed.extend(rows.filter(|&r| r < row_count));
        }
        changed.sort_unstable();
        changed.dedup();
        changed
    }

    /// The table at `row` when it draws as a grid wider than `width`, the
    /// pane width: only such a grid scrolls (rule 17).
    pub(super) fn scrollable_at(&self, row: usize, width: usize) -> Option<usize> {
        let index = self.spans.iter().position(|t| t.rows.contains(&row))?;
        (self.revealed != Some(index) && self.spans[index].width() > width).then_some(index)
    }

    /// Move the grid of table `index` by `delta` cells, clamped so that it
    /// never scrolls past either edge in a pane `width` wide. Returns
    /// whether the offset moved. The next [`Self::stamp`] draws the move.
    pub(super) fn scroll(&mut self, index: usize, delta: isize, width: usize) -> bool {
        let Some(span) = self.spans.get_mut(index) else {
            return false;
        };
        let max = span.width().saturating_sub(width);
        let offset = span.offset.saturating_add_signed(delta).min(max);
        std::mem::replace(&mut span.offset, offset) != offset
    }

    /// Clamp every offset to a pane `width` wide, on each layout. A pane
    /// that grows until a grid fits shows the grid from its first column
    /// again: no scroll could move it back, because a grid that fits does
    /// not scroll.
    pub(super) fn clamp(&mut self, width: usize) {
        for span in &mut self.spans {
            span.offset = span.offset.min(span.width().saturating_sub(width));
        }
    }

    /// Hold the reveal while a drag runs over the note (rule 13a), or
    /// release it. Releasing lets the next stamp decide again.
    pub(super) fn hold(&mut self, hold: bool) {
        self.held = hold;
    }

    /// Per logical row: the row draws as a grid and does not wrap. Empty
    /// when the note has no table.
    pub(super) fn no_wrap(&self) -> &[bool] {
        &self.no_wrap
    }

    /// Whether the note has no top-level table.
    pub(super) fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Whether the reveal is held, for the oracle that copies it.
    #[cfg(test)]
    pub(super) fn held_for_testing(&self) -> bool {
        self.held
    }

    /// The index of the revealed table, for the oracle: a held reveal is
    /// history that a fresh view cannot rebuild.
    #[cfg(test)]
    pub(super) fn revealed_index_for_testing(&self) -> Option<usize> {
        self.revealed
    }

    /// Set the index of the revealed table, for the oracle.
    #[cfg(test)]
    pub(super) fn set_revealed_index_for_testing(&mut self, revealed: Option<usize>) {
        self.revealed = revealed;
    }

    /// The offset of each table, in order.
    #[cfg(test)]
    pub(super) fn offsets_for_testing(&self) -> Vec<usize> {
        self.spans.iter().map(|t| t.offset).collect()
    }

    /// Set the offset of each table, in order, for a test that copies the
    /// scroll of another view.
    #[cfg(test)]
    pub(super) fn set_offsets_for_testing(&mut self, offsets: &[usize]) {
        for (span, &offset) in self.spans.iter_mut().zip(offsets) {
            span.offset = offset;
        }
    }

    /// The rows of each table, in order.
    #[cfg(test)]
    pub(super) fn rows(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.spans.iter().map(|t| t.rows.clone())
    }

    /// The rows of the revealed table, if a table is revealed.
    pub(super) fn revealed_rows(&self) -> Option<Range<usize>> {
        self.revealed
            .and_then(|i| self.spans.get(i))
            .map(|t| t.rows.clone())
    }

    /// The first row of the held table, so a rebuild can find it again.
    fn held_start(&self) -> Option<usize> {
        if !self.held {
            return None;
        }
        self.revealed_rows().map(|rows| rows.start)
    }

    /// After a rebuild, point `revealed` at the table that holds `held`,
    /// the first row of the held table. If an edit during a drag moves that
    /// row, the hold finds no table and the reveal ends.
    fn keep_held(&mut self, held: Option<usize>) {
        self.revealed = if self.held {
            held.and_then(|row| self.spans.iter().position(|t| t.rows.contains(&row)))
        } else {
            None
        };
    }
}

impl TableSpan {
    /// The drawn width of the grid ([`grid_width`](crate::logic::editor::markdown::table::grid_width)).
    fn width(&self) -> usize {
        crate::logic::editor::markdown::table::grid_width(&self.widths)
    }
}

/// The table in `rows` of `parsed`, with each column as wide as its widest
/// drawn cell text over the header and the body rows. The delimiter row
/// does not count. The widths do not depend on the pane width.
fn measure(parsed: &ParsedBuffer, text: &Text, rows: Range<usize>) -> TableSpan {
    let mut widths: Vec<usize> = Vec::new();
    for row in rows.clone() {
        let (Some(line), Some(parsed)) = (text.line(row), parsed.lines.get(row)) else {
            continue;
        };
        let Some(table) = parsed.table_row() else {
            continue;
        };
        if table.role == TableRowRole::Delimiter {
            continue;
        }
        let plan = RowPlan::flat(&line, parsed);
        for (col, cell) in table.cells.iter().enumerate() {
            let width = plan.cell_text_width(cell.clone());
            match widths.get_mut(col) {
                Some(w) => *w = (*w).max(width),
                None => widths.push(width),
            }
        }
    }
    TableSpan {
        rows,
        widths: widths.into(),
        offset: 0,
    }
}
