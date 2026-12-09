//! The row looks: everything the layout needs to know about each row.
//!
//! A row look is the visible cells (the mask), the inset, the hidden flag,
//! the reserve and the no-wrap flag of one row (ADR 0078). [`RowLooks`]
//! holds them, with the image lines that the reserves come from.
//!
//! One refresh rule: a trigger only adds candidate rows. [`RowLooks::refresh`]
//! computes the look of each candidate, compares it with the old look,
//! renumbered across a change in the line count, and reports every row
//! that differs.

use std::ops::Range;

use crate::logic::editor::markdown::{ParsedBuffer, blockquote_gutter_width, reveal};
use crate::ropetext::{RowHints, Text};

/// The looks of every row, in the numbering of the current text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct RowLooks {
    /// The visible cells of each row: `false` where the markup hides a
    /// character.
    masks: Vec<Vec<bool>>,
    /// The gutter cells of each row: `depth + 1` on a quote row that is not
    /// the cursor row, else 0.
    insets: Vec<usize>,
    /// The pad lines that each row reserves under it for an inline image.
    /// Empty unless a frontend hands image lines in.
    reserves: Vec<usize>,
    /// The image height in lines of each row that is a standalone image
    /// line, in dense form. Empty unless a frontend hands image lines in.
    image_lines: Vec<Option<usize>>,
    /// The rows the layout hides: a folded front matter block's rows after
    /// its opening fence.
    hidden: Option<Range<usize>>,
    /// Per row: the row draws as a table grid, so it lays out as one
    /// visual line.
    no_wrap: Vec<bool>,
}

/// What the look of a row is computed from. The store reads these and owns
/// none of them.
pub(super) struct LookInputs<'a> {
    pub text: &'a Text,
    /// The parse, with its table and footnote stamps.
    pub parsed: &'a ParsedBuffer,
    pub fence_ranges: &'a [Range<usize>],
    /// The rows of the front matter block, fences included.
    pub frontmatter: Option<&'a Range<usize>>,
    /// The rows that this frame hides.
    pub hidden: Option<Range<usize>>,
    /// The cursor, or `(usize::MAX, 0)` on a view that shows no caret row.
    pub cursor: (usize, usize),
}

/// The rows whose look may have changed, as a trigger knows them.
#[derive(Debug, Default)]
pub(super) struct Candidates {
    /// Every row, with no renumbering known.
    all: bool,
    /// Lay out every row, whatever the compare finds.
    relayout_all: bool,
    /// The edit, in the new numbering, and the change in the line count.
    edit: Option<(Range<usize>, isize)>,
    rows: Vec<usize>,
}

impl Candidates {
    /// Every row, with no renumbering known: a full change.
    pub fn all() -> Self {
        Self {
            all: true,
            ..Self::default()
        }
    }

    /// The rows of an edit in the new numbering, as `note_damage` gives
    /// them, and the change in the line count.
    pub fn edit(rows: Range<usize>, delta: isize) -> Self {
        Self {
            edit: Some((rows, delta)),
            ..Self::default()
        }
    }

    pub fn row(&mut self, row: usize) {
        self.rows.push(row);
    }

    pub fn rows(&mut self, rows: Range<usize>) {
        self.rows.extend(rows);
    }

    /// A width change or a new stub: every row lays out again.
    pub fn relayout_all(&mut self) {
        self.relayout_all = true;
    }
}

/// A run of rows to lay out again, in the new numbering, with the change
/// in the line count that it carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Run {
    pub rows: Range<usize>,
    pub delta: isize,
}

/// The rows whose look changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum LookReport {
    Same,
    /// The edit run first when there is one, with the line delta. Then
    /// the other runs, top down, each with delta 0. New numbering.
    Runs(Vec<Run>),
    All,
}

/// The look of one row.
#[derive(Debug)]
struct Look {
    mask: Vec<bool>,
    inset: usize,
    hidden: bool,
    reserve: usize,
    no_wrap: bool,
}

/// Renumber `list` in place across an edit of `rows` (new numbering) with
/// `delta` more rows: the rows of the edit get `fill`. Returns `false`,
/// and leaves `list` alone, when the numbers do not fit it.
fn renumber<T: Clone>(list: &mut Vec<T>, rows: &Range<usize>, delta: isize, fill: T) -> bool {
    let Some(old_end) = rows.end.checked_add_signed(-delta) else {
        return false;
    };
    if old_end < rows.start || old_end > list.len() {
        return false;
    }
    list.splice(rows.start..old_end, std::iter::repeat_n(fill, rows.len()));
    true
}

impl RowLooks {
    pub(super) fn masks(&self) -> &[Vec<bool>] {
        &self.masks
    }

    pub(super) fn insets(&self) -> &[usize] {
        &self.insets
    }

    pub(super) fn reserves(&self) -> &[usize] {
        &self.reserves
    }

    pub(super) fn image_lines(&self) -> &[Option<usize>] {
        &self.image_lines
    }

    pub(super) fn hidden(&self) -> Option<&Range<usize>> {
        self.hidden.as_ref()
    }

    pub(super) fn no_wrap(&self) -> &[bool] {
        &self.no_wrap
    }

    /// Set the reserves without image lines. Tests only.
    #[cfg(test)]
    pub(super) fn set_reserves_for_testing(&mut self, reserves: Vec<usize>) {
        self.reserves = reserves;
    }

    /// Break one mask or inset, for the oracle's own tests.
    #[cfg(test)]
    pub(super) fn masks_mut_for_testing(&mut self) -> &mut Vec<Vec<bool>> {
        &mut self.masks
    }

    #[cfg(test)]
    pub(super) fn insets_mut_for_testing(&mut self) -> &mut Vec<usize> {
        &mut self.insets
    }

    /// The layout hints of every row.
    pub(super) fn hints(&self) -> Vec<RowHints<'_>> {
        super::row_hints(
            &self.masks,
            &self.insets,
            &self.reserves,
            self.hidden.as_ref(),
            &self.no_wrap,
        )
    }

    /// Whether `row` is an image line drawn as nothing: it embeds an image
    /// and is not the cursor row.
    fn conceals(&self, row: usize, cursor: (usize, usize)) -> bool {
        row != cursor.0 && self.image_lines.get(row).is_some_and(Option::is_some)
    }

    /// The look of `row`, from the inputs and the image line of the row.
    fn look(&self, inputs: &LookInputs<'_>, row: usize) -> Look {
        let parsed = &inputs.parsed.lines[row];
        let mask = {
            let line = inputs.text.line(row).unwrap_or_default();
            if self.conceals(row, inputs.cursor) {
                vec![false; line.chars().count()]
            } else {
                let force_raw = inputs.fence_ranges.iter().any(|r| r.contains(&row))
                    || inputs.frontmatter.is_some_and(|block| block.contains(&row));
                let cursor_col = (row == inputs.cursor.0).then_some(inputs.cursor.1);
                reveal::visible_positions_with(&line, parsed, cursor_col, force_raw)
            }
        };
        let inset = if row == inputs.cursor.0 {
            0
        } else {
            parsed.blockquote_depth().map_or(0, blockquote_gutter_width)
        };
        // With no image lines handed in, a reserve set by a test stays.
        let reserve = if self.image_lines.is_empty() {
            self.reserves.get(row).copied().unwrap_or(0)
        } else {
            match self.image_lines[row] {
                Some(n) if row == inputs.cursor.0 => n,
                Some(n) => n.saturating_sub(1),
                None => 0,
            }
        };
        Look {
            mask,
            inset,
            hidden: inputs.hidden.as_ref().is_some_and(|h| h.contains(&row)),
            reserve,
            no_wrap: parsed.table_grid().is_some(),
        }
    }

    /// Whether `look` equals the stored look of `row`, with the stored
    /// hidden flag from `hidden`.
    fn is_stored(&self, row: usize, look: &Look, hidden: Option<&Range<usize>>) -> bool {
        self.masks[row] == look.mask
            && self.insets[row] == look.inset
            && hidden.is_some_and(|h| h.contains(&row)) == look.hidden
            && self.reserves.get(row).copied().unwrap_or(0) == look.reserve
            && self.no_wrap[row] == look.no_wrap
    }

    fn store(&mut self, row: usize, look: Look) {
        self.masks[row] = look.mask;
        self.insets[row] = look.inset;
        if let Some(reserve) = self.reserves.get_mut(row) {
            *reserve = look.reserve;
        }
        self.no_wrap[row] = look.no_wrap;
    }

    /// Compute every look again.
    fn rebuild(&mut self, inputs: &LookInputs<'_>) {
        let rows = inputs.text.line_count();
        self.image_lines
            .resize(if self.image_lines.is_empty() { 0 } else { rows }, None);
        let looks: Vec<Look> = (0..rows).map(|row| self.look(inputs, row)).collect();
        // Reserves stay empty until a frontend hands image lines in. A test
        // can set them with no image lines: they stay while the rows do.
        if !self.image_lines.is_empty() {
            self.reserves = looks.iter().map(|l| l.reserve).collect();
        } else if self.reserves.len() != rows {
            self.reserves = Vec::new();
        }
        self.insets = looks.iter().map(|l| l.inset).collect();
        self.no_wrap = looks.iter().map(|l| l.no_wrap).collect();
        self.masks = looks.into_iter().map(|l| l.mask).collect();
        self.hidden = inputs.hidden.clone();
    }

    /// Bring the looks up to date with `inputs` and report the rows whose
    /// look changed. Only the candidates are computed, so a keystroke costs
    /// its candidate rows and not the note.
    pub(super) fn refresh(
        &mut self,
        inputs: &LookInputs<'_>,
        candidates: Candidates,
    ) -> LookReport {
        let rows = inputs.text.line_count();
        if candidates.all {
            self.rebuild(inputs);
            return LookReport::All;
        }
        // Renumber the old looks into the new numbering.
        let old_hidden = self.hidden.clone();
        let mut renumbered_hidden = old_hidden.clone();
        if let Some((edit, delta)) = &candidates.edit {
            let fits =
                self.masks.len().checked_add_signed(*delta) == Some(rows) && edit.end <= rows;
            // With no change in the line count, no row moves: the edit rows
            // are computed again below, and an edit row keeps its image line
            // until the frontend hands new ones in.
            if *delta != 0 {
                let moved = fits
                    && renumber(&mut self.masks, edit, *delta, Vec::new())
                    && renumber(&mut self.insets, edit, *delta, 0)
                    && renumber(&mut self.no_wrap, edit, *delta, false);
                if !moved {
                    self.rebuild(inputs);
                    return LookReport::All;
                }
                if !self.reserves.is_empty() && !renumber(&mut self.reserves, edit, *delta, 0) {
                    self.reserves = vec![0; rows];
                }
                if !self.image_lines.is_empty()
                    && !renumber(&mut self.image_lines, edit, *delta, None)
                {
                    self.image_lines = vec![None; rows];
                }
            } else if !fits {
                self.rebuild(inputs);
                return LookReport::All;
            }
            renumbered_hidden = old_hidden
                .clone()
                .map(|h| crate::logic::editor::rope_buffer::shift_rows(h, edit.start, *delta));
        } else if self.masks.len() != rows {
            self.rebuild(inputs);
            return LookReport::All;
        }
        // A hidden range that flips adds its old and its new rows.
        let mut candidate_rows = candidates.rows;
        if inputs.hidden != renumbered_hidden {
            candidate_rows.extend(renumbered_hidden.clone().into_iter().flatten());
            candidate_rows.extend(inputs.hidden.clone().into_iter().flatten());
        }
        self.hidden = inputs.hidden.clone();
        let edit_rows = candidates
            .edit
            .as_ref()
            .map(|(rows, _)| rows.clone())
            .unwrap_or(0..0);
        candidate_rows.extend(edit_rows.clone());
        candidate_rows.retain(|&row| row < rows);
        candidate_rows.sort_unstable();
        candidate_rows.dedup();
        let mut changed = Vec::new();
        for row in candidate_rows {
            let look = self.look(inputs, row);
            if edit_rows.contains(&row) || !self.is_stored(row, &look, renumbered_hidden.as_ref()) {
                changed.push(row);
            }
            self.store(row, look);
        }
        if candidates.relayout_all {
            return LookReport::All;
        }
        runs_of(&changed, candidates.edit)
    }

    /// Set the image lines, in dense form, in the current numbering.
    /// Returns the rows whose image line changed: their looks are to be
    /// refreshed.
    pub(super) fn set_image_lines(&mut self, dense: Vec<Option<usize>>) -> Vec<usize> {
        let rows = dense.len();
        let changed = (0..rows)
            .filter(|&row| self.image_lines.get(row).copied().flatten() != dense[row])
            .collect();
        if self.reserves.len() != rows {
            self.reserves = vec![0; rows];
        }
        self.image_lines = dense;
        changed
    }
}

/// The runs of the sorted rows in `changed`, the edit run first.
fn runs_of(changed: &[usize], edit: Option<(Range<usize>, isize)>) -> LookReport {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for &row in changed {
        match runs.last_mut() {
            Some(last) if last.end == row => last.end = row + 1,
            _ => runs.push(row..row + 1),
        }
    }
    let Some((edit, delta)) = edit else {
        return if runs.is_empty() {
            LookReport::Same
        } else {
            LookReport::Runs(
                runs.into_iter()
                    .map(|rows| Run { rows, delta: 0 })
                    .collect(),
            )
        };
    };
    // The edit run takes every run that touches the edit.
    let mut edit_run = edit.clone();
    let mut others = Vec::new();
    for run in runs {
        if run.start <= edit_run.end && run.end >= edit_run.start {
            edit_run = edit_run.start.min(run.start)..edit_run.end.max(run.end);
        } else {
            others.push(Run {
                rows: run,
                delta: 0,
            });
        }
    }
    let mut out = vec![Run {
        rows: edit_run,
        delta,
    }];
    out.extend(others);
    LookReport::Runs(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::editor::markdown::ParsedBuffer;
    use crate::logic::editor::parse_incremental::fence_ranges_from_kinds;
    use crate::ropetext::Text;

    /// The parse of a note, as the display holds it.
    struct Note {
        text: Text,
        parsed: ParsedBuffer,
        fences: Vec<Range<usize>>,
    }

    fn note(lines: &[&str]) -> Note {
        let text = Text::from(lines.join("\n").as_str());
        let parsed = ParsedBuffer::parse(&text);
        let fences = fence_ranges_from_kinds(&parsed.kinds);
        Note {
            text,
            parsed,
            fences,
        }
    }

    fn inputs<'a>(
        note: &'a Note,
        hidden: Option<Range<usize>>,
        cursor: (usize, usize),
    ) -> LookInputs<'a> {
        LookInputs {
            text: &note.text,
            parsed: &note.parsed,
            fence_ranges: &note.fences,
            frontmatter: None,
            hidden,
            cursor,
        }
    }

    /// A store filled from `note` with the cursor at `cursor`.
    fn filled(note: &Note, cursor: (usize, usize)) -> RowLooks {
        let mut looks = RowLooks::default();
        assert_eq!(
            looks.refresh(&inputs(note, None, cursor), Candidates::all()),
            LookReport::All
        );
        looks
    }

    fn runs(report: LookReport) -> Vec<Run> {
        match report {
            LookReport::Runs(runs) => runs,
            other => panic!("expected runs, got {other:?}"),
        }
    }

    fn rows(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("plain row {i}")).collect()
    }

    fn strs(lines: &[String]) -> Vec<&str> {
        lines.iter().map(String::as_str).collect()
    }

    #[test]
    fn a_candidate_whose_look_did_not_change_is_not_reported() {
        let n = note(&["one", "two", "three"]);
        let mut looks = filled(&n, (0, 0));
        let mut candidates = Candidates::default();
        candidates.row(0);
        candidates.row(1);
        assert_eq!(
            looks.refresh(&inputs(&n, None, (1, 0)), candidates),
            LookReport::Same
        );
    }

    #[test]
    fn a_cursor_move_onto_a_link_reports_that_row() {
        let n = note(&["intro", "a [link](x) here"]);
        let mut looks = filled(&n, (0, 0));
        let mut candidates = Candidates::default();
        candidates.row(0);
        candidates.row(1);
        assert_eq!(
            looks.refresh(&inputs(&n, None, (1, 4)), candidates),
            LookReport::Runs(vec![Run {
                rows: 1..2,
                delta: 0
            }])
        );
    }

    #[test]
    fn a_row_insert_renumbers_the_rows_below() {
        let before = rows(10);
        let mut looks = filled(&note(&strs(&before)), (0, 0));
        let mut after = before.clone();
        after.insert(2, String::new());
        let n = note(&strs(&after));
        assert_eq!(
            looks.refresh(&inputs(&n, None, (0, 0)), Candidates::edit(2..3, 1)),
            LookReport::Runs(vec![Run {
                rows: 2..3,
                delta: 1
            }])
        );
        assert_eq!(looks.masks().len(), 11);
    }

    #[test]
    fn a_blank_row_that_ends_a_lazy_quote_reports_the_row_below() {
        let mut looks = filled(&note(&["> a", "lazy"]), (0, 0));
        let n = note(&["> a", "", "lazy"]);
        let mut candidates = Candidates::edit(1..2, 1);
        candidates.row(2);
        assert_eq!(
            looks.refresh(&inputs(&n, None, (0, 0)), candidates),
            LookReport::Runs(vec![Run {
                rows: 1..3,
                delta: 1
            }])
        );
    }

    #[test]
    fn the_edit_run_comes_first() {
        let mut before = rows(12);
        before[2] = "a [link](x) here".into();
        before[3] = "b [link](y) here".into();
        let mut looks = filled(&note(&strs(&before)), (2, 4));
        let mut after = before.clone();
        after.insert(8, String::new());
        let n = note(&strs(&after));
        let mut candidates = Candidates::edit(8..9, 1);
        candidates.row(2);
        candidates.row(3);
        let runs = runs(looks.refresh(&inputs(&n, None, (3, 4)), candidates));
        assert_eq!(
            runs,
            vec![
                Run {
                    rows: 8..9,
                    delta: 1
                },
                Run {
                    rows: 2..4,
                    delta: 0
                }
            ]
        );
    }

    #[test]
    fn two_far_rows_make_two_runs() {
        let mut lines = rows(42);
        lines[1] = "a [link](x) here".into();
        lines[40] = "b [link](y) here".into();
        let n = note(&strs(&lines));
        let mut looks = filled(&n, (1, 4));
        let mut candidates = Candidates::default();
        candidates.row(1);
        candidates.row(40);
        assert_eq!(
            runs(looks.refresh(&inputs(&n, None, (40, 4)), candidates)),
            vec![
                Run {
                    rows: 1..2,
                    delta: 0
                },
                Run {
                    rows: 40..41,
                    delta: 0
                }
            ]
        );
    }

    #[test]
    fn deleting_the_last_row_reports_an_empty_edit_run() {
        let mut looks = filled(&note(&["a", "b", "c"]), (0, 0));
        let n = note(&["a", "b"]);
        let runs = runs(looks.refresh(&inputs(&n, None, (0, 0)), Candidates::edit(2..2, -1)));
        assert_eq!(
            runs[0],
            Run {
                rows: 2..2,
                delta: -1
            }
        );
        assert_eq!(looks.masks().len(), 2);
    }

    #[test]
    fn a_line_change_with_no_edit_range_reports_all() {
        let mut looks = filled(&note(&["a", "b", "c"]), (0, 0));
        let n = note(&["a", "b"]);
        let mut candidates = Candidates::default();
        candidates.row(0);
        assert_eq!(
            looks.refresh(&inputs(&n, None, (0, 0)), candidates),
            LookReport::All
        );
        assert_eq!(looks.masks().len(), 2);
    }

    #[test]
    fn a_hidden_range_that_flips_reports_its_rows() {
        let n = note(&["one", "two", "three", "four"]);
        let mut looks = RowLooks::default();
        looks.refresh(&inputs(&n, Some(1..3), (0, 0)), Candidates::all());
        assert_eq!(
            looks.refresh(&inputs(&n, None, (0, 0)), Candidates::default()),
            LookReport::Runs(vec![Run {
                rows: 1..3,
                delta: 0
            }])
        );
        assert_eq!(looks.hidden(), None);
    }

    #[test]
    fn image_reserves_follow_a_row_insert_above() {
        let mut before = rows(6);
        before[4] = "![alt](pic.png)".into();
        let mut looks = filled(&note(&strs(&before)), (0, 0));
        let mut dense = vec![None; 6];
        dense[4] = Some(3);
        looks.set_image_lines(dense);
        let mut candidates = Candidates::default();
        candidates.row(4);
        looks.refresh(&inputs(&note(&strs(&before)), None, (0, 0)), candidates);
        assert_eq!(looks.reserves()[4], 2);
        let mut after = before.clone();
        after.insert(1, String::new());
        looks.refresh(
            &inputs(&note(&strs(&after)), None, (0, 0)),
            Candidates::edit(1..2, 1),
        );
        assert_eq!(looks.reserves()[5], 2, "the image moved down a row");
        assert_eq!(looks.reserves()[4], 0);
        assert_eq!(looks.image_lines()[5], Some(3));
    }

    #[test]
    fn a_restamped_grid_row_reports_its_no_wrap_flip() {
        use super::super::tables::TableState;
        let lines = [
            "intro",
            "",
            "| a | b |",
            "|---|---|",
            "| 1 | 2 |",
            "",
            "end",
        ];
        let mut n = note(&lines);
        let mut tables = TableState::default();
        tables.rebuild(&n.parsed, &n.text);
        tables.stamp(&mut n.parsed.lines, 0);
        let mut looks = filled(&n, (0, 0));
        assert!(looks.no_wrap()[2], "a grid row does not wrap");
        // The cursor enters the table: it reveals, and its rows lose the grid.
        let restamped = tables.stamp(&mut n.parsed.lines, 3);
        let mut candidates = Candidates::default();
        for row in restamped {
            candidates.row(row);
        }
        let runs = runs(looks.refresh(&inputs(&n, None, (3, 0)), candidates));
        assert!(
            runs.iter()
                .any(|r| r.rows.contains(&2) && r.rows.contains(&4)),
            "{runs:?}"
        );
        assert!(!looks.no_wrap()[2]);
    }
}
