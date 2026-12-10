//! The view stamps of every row, which the row-look store owns (ADR 0078,
//! amendment of 2026-12-09: the store owns the view stamps).
//!
//! The parse never holds a stamp. The stamps follow their rows across an
//! edit, and the two writers, footnote stamping and table stamping, correct
//! every row whose stamp changed. Each write reports whether it changed.

use std::ops::Range;

use super::row_looks::renumber;
use crate::logic::editor::markdown::table::TableGrid;
use crate::logic::editor::markdown::{ParsedLine, StampChange, ViewStamps};

/// The view stamps of every row, in the numbering of the current text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct RowStamps {
    rows: Vec<ViewStamps>,
}

impl RowStamps {
    /// The stamps of `row`: none past the end.
    pub fn row(&self, row: usize) -> &ViewStamps {
        self.rows.get(row).unwrap_or(ViewStamps::none())
    }

    /// Follow an edit of `rows` (new numbering) with `delta` more rows. The
    /// new rows of the edit get empty stamps. With delta 0 nothing moves.
    /// An edit that does not fit the stamps resets them: the two writers
    /// walk every row, so they stamp each row again on the same update.
    pub fn follow_edit(&mut self, rows: &Range<usize>, delta: isize, row_count: usize) {
        if delta != 0 {
            // A row past the end holds no stamp, the same as an empty one:
            // pad to the old row count so that the edit fits.
            if let Some(old_count) = row_count.checked_add_signed(-delta)
                && self.rows.len() < old_count
            {
                self.rows.resize(old_count, ViewStamps::default());
            }
            if !renumber(&mut self.rows, rows, delta, ViewStamps::default()) {
                self.reset(row_count);
                return;
            }
        }
        self.rows.resize(row_count, ViewStamps::default());
    }

    /// A change with no known edit: every row starts with empty stamps.
    pub fn reset(&mut self, row_count: usize) {
        self.rows.clear();
        self.rows.resize(row_count, ViewStamps::default());
    }

    /// Stamp the grid of `row`, or clear it with `None`. Returns whether the
    /// stamp changed.
    pub fn set_grid(&mut self, row: usize, grid: Option<TableGrid>) -> bool {
        if grid.is_none() && row >= self.rows.len() {
            return false;
        }
        self.row_mut(row).set_grid(grid)
    }

    /// Stamp the footnote numbers of `row`, whose text is `line`, parsed as
    /// `parsed`. Returns what changed.
    pub fn set_footnotes(
        &mut self,
        row: usize,
        parsed: &ParsedLine,
        line: &str,
        numbers: &[(usize, usize)],
    ) -> StampChange {
        if numbers.is_empty() && row >= self.rows.len() {
            return StampChange::None;
        }
        self.row_mut(row).set_footnotes(parsed, line, numbers)
    }

    /// Whether the footnote stamp of `row` was last built from `numbers`.
    pub fn holds_numbers(&self, row: usize, numbers: &[(usize, usize)]) -> bool {
        self.row(row).holds_numbers(numbers)
    }

    /// The rows that hold a grid stamp now, in order.
    pub fn grid_rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, stamps)| stamps.grid().is_some())
            .map(|(row, _)| row)
    }

    /// The rows that hold footnote numbers now, in order.
    pub fn footnote_rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, stamps)| !stamps.footnotes().is_empty())
            .map(|(row, _)| row)
    }

    fn row_mut(&mut self, row: usize) -> &mut ViewStamps {
        if row >= self.rows.len() {
            self.rows.resize(row + 1, ViewStamps::default());
        }
        &mut self.rows[row]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(offset: usize) -> Option<TableGrid> {
        Some(TableGrid {
            widths: [3].into(),
            offset,
        })
    }

    /// Five rows, each with a grid whose offset is its row number.
    fn five() -> RowStamps {
        let mut stamps = RowStamps::default();
        stamps.reset(5);
        for row in 0..5 {
            stamps.set_grid(row, grid(row));
        }
        stamps
    }

    fn offsets(stamps: &RowStamps, rows: usize) -> Vec<Option<usize>> {
        (0..rows)
            .map(|row| stamps.row(row).grid().map(|g| g.offset))
            .collect()
    }

    #[test]
    fn a_row_insert_moves_the_stamps_below_it() {
        let mut stamps = five();
        // Row 2 split in two: the new rows 2..4 replace old row 2.
        stamps.follow_edit(&(2..4), 1, 6);
        assert_eq!(
            offsets(&stamps, 6),
            [Some(0), Some(1), None, None, Some(3), Some(4)]
        );
    }

    #[test]
    fn a_row_delete_drops_the_stamps_of_the_deleted_row() {
        let mut stamps = five();
        // Rows 1 and 2 joined: the new row 1 replaces old rows 1..3.
        stamps.follow_edit(&(1..2), -1, 4);
        assert_eq!(offsets(&stamps, 4), [Some(0), None, Some(3), Some(4)]);
    }

    #[test]
    fn an_edit_with_no_line_change_keeps_every_stamp() {
        let mut stamps = five();
        stamps.follow_edit(&(2..3), 0, 5);
        assert_eq!(stamps, five());
    }

    #[test]
    fn an_edit_that_does_not_fit_resets_every_stamp() {
        let mut stamps = five();
        // Rows 2..3 with 3 more rows: the old end, row 0, falls before the
        // edit start. The shared renumber refuses it, and no stamp is kept.
        stamps.follow_edit(&(2..3), 3, 8);
        assert_eq!(stamps.grid_rows().count(), 0);
        assert_eq!(offsets(&stamps, 8), [None; 8]);
    }

    #[test]
    fn stamps_shorter_than_the_old_text_follow_an_edit() {
        let mut stamps = RowStamps::default();
        stamps.set_grid(1, grid(1));
        // Two rows stamped of an old text of five: row 3 splits in two.
        stamps.follow_edit(&(3..5), 1, 6);
        assert_eq!(offsets(&stamps, 6), [None, Some(1), None, None, None, None]);
    }

    #[test]
    fn a_reset_clears_every_stamp() {
        let mut stamps = five();
        stamps.reset(5);
        assert_eq!(stamps.grid_rows().count(), 0);
        assert_eq!(offsets(&stamps, 5), [None; 5]);
    }

    #[test]
    fn the_same_numbers_on_a_row_outside_the_parse_skip_the_rebuild() {
        let line = "a [^x] b";
        let parsed = ParsedLine::parse(line);
        let mut stamps = RowStamps::default();
        stamps.reset(3);
        stamps.set_footnotes(1, &parsed, line, &[(2, 4)]);
        assert!(stamps.holds_numbers(1, &[(2, 4)]));
        assert!(!stamps.holds_numbers(1, &[(2, 5)]));
        assert!(!stamps.holds_numbers(0, &[(2, 4)]));
        // The numbers follow their row.
        stamps.follow_edit(&(0..2), 1, 4);
        assert!(stamps.holds_numbers(2, &[(2, 4)]));
    }
}
