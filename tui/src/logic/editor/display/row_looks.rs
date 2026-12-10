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

use super::row_stamps::RowStamps;

use crate::logic::editor::markdown::{ParsedBuffer, RowFacts, blockquote_gutter_width, reveal};
use crate::logic::editor::note_parse::NoteParse;
use crate::ropetext::{Column, Layout, Metrics, RowHints, Text, Viewport};

/// A note of this many rows or more lays out in the background: a full
/// change installs a `Layout::unwrapped` stub and a [`PendingLayout`],
/// instead of blocking the typing thread. The note parse owns the number.
pub(super) use crate::logic::editor::note_parse::LARGE_BUFFER_THRESHOLD;

/// A `Layout::unwrapped` stub awaiting a background `Layout::compute`, the
/// layout-side twin of `ParseState::Placeholder`. `generation` is the
/// `content_revision` the stub was installed for, and `width` the wrap
/// width. `looks` is set once the job was handed out, so it is claimed
/// exactly once per stub.
#[derive(Debug, Clone)]
pub(super) struct PendingLayout {
    pub generation: u64,
    pub width: usize,
    /// The looks the job lays out with, as of the moment it was handed out.
    pub looks: Option<LookSnapshot>,
}

/// A copy of the looks, for a background layout: the job lays out with it,
/// and the install compares it with the looks of that moment.
#[derive(Debug, Clone, PartialEq)]
pub struct LookSnapshot {
    masks: Vec<Vec<bool>>,
    insets: Vec<usize>,
    reserves: Vec<usize>,
    hidden: Option<Range<usize>>,
    no_wrap: Vec<bool>,
}

impl LookSnapshot {
    /// The layout hints of every row.
    pub fn hints(&self) -> Vec<RowHints<'_>> {
        row_hints(
            &self.masks,
            &self.insets,
            &self.reserves,
            self.hidden.as_ref(),
            &self.no_wrap,
        )
    }
}

/// The layout hints of every row, from the five look lists.
fn row_hints<'a>(
    masks: &'a [Vec<bool>],
    insets: &[usize],
    reserves: &[usize],
    hidden: Option<&Range<usize>>,
    no_wrap: &[bool],
) -> Vec<RowHints<'a>> {
    let rows = masks.len().max(insets.len()).max(reserves.len());
    (0..rows)
        .map(|row| RowHints {
            visible: masks.get(row).map(Vec::as_slice).unwrap_or(&[]),
            inset: insets.get(row).copied().unwrap_or(0),
            hidden: hidden.is_some_and(|rows| rows.contains(&row)),
            reserve: reserves.get(row).copied().unwrap_or(0),
            no_wrap: no_wrap.get(row).copied().unwrap_or(false),
        })
        .collect()
}

/// What the apply step keeps in step with the layout: the viewport stays
/// on the same text, and the cursor's visual row is found again.
pub(super) struct ViewKeep<'a> {
    pub viewport: &'a mut Viewport,
    pub cursor_vrow: &'a mut usize,
    pub cursor: (usize, usize),
}

/// The looks of every row, in the numbering of the current text, and the
/// layout made from them.
#[derive(Debug, Clone)]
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
    /// The display's layout. Only [`Self::apply`] lays it out.
    layout: Layout,
    /// Set while a stub waits for a background layout.
    pending: Option<PendingLayout>,
    /// The view stamps of every row: the table grids and the footnote
    /// numbers. Their writers report the rows that changed.
    stamps: RowStamps,
    /// How many snapshots `take_job` took. Tests only.
    #[cfg(test)]
    snapshots_taken: usize,
}

impl Default for RowLooks {
    fn default() -> Self {
        Self {
            masks: Vec::new(),
            insets: Vec::new(),
            reserves: Vec::new(),
            image_lines: Vec::new(),
            hidden: None,
            no_wrap: Vec::new(),
            layout: Layout::compute(&Text::new(), 0, Metrics::default(), &[]),
            pending: None,
            stamps: RowStamps::default(),
            #[cfg(test)]
            snapshots_taken: 0,
        }
    }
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

impl<'a> LookInputs<'a> {
    /// The inputs of `text` and `cursor`, with the parse fields read from
    /// `parse`, and `hidden`, the rows that this frame hides.
    pub fn new(
        text: &'a Text,
        parse: &'a NoteParse,
        hidden: Option<Range<usize>>,
        cursor: (usize, usize),
    ) -> Self {
        Self {
            text,
            parsed: parse.buf(),
            fence_ranges: parse.fence_ranges(),
            frontmatter: parse.frontmatter().map(|block| &block.lines),
            hidden,
            cursor,
        }
    }
}

/// The rows whose look may have changed, as a trigger knows them.
#[derive(Debug, Default)]
pub(super) struct Candidates {
    /// Every row, with no renumbering known.
    all: bool,
    /// Lay out every row, whatever the compare finds.
    relayout_all: bool,
    /// Report every row whose laid pad lines differ from its reserve.
    stale_pads: bool,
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
    /// Every row whose laid pad lines differ from its reserve: the reserves
    /// changed outside a compare, or the layout lost a pad count.
    pub fn stale_pads(&mut self) {
        self.stale_pads = true;
    }

    pub fn relayout_all(&mut self) {
        self.relayout_all = true;
    }
}

/// A run of rows to lay out again, in the new numbering, with the change
/// in the line count that it carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RelayoutRun {
    rows: Range<usize>,
    delta: isize,
}

impl RelayoutRun {
    /// The rows of the run, in the new numbering.
    #[cfg(test)]
    pub(super) fn rows(&self) -> Range<usize> {
        self.rows.clone()
    }
}

/// The rows whose look changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum LookReport {
    Same,
    /// The edit run first when there is one, with the line delta. Then
    /// the other runs, top down, each with delta 0. New numbering.
    Runs(Vec<RelayoutRun>),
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
/// and leaves `list` alone, when the numbers do not fit it. Every list of
/// the store renumbers here, the view stamps too (ADR 0078 decision 3).
pub(super) fn renumber<T: Clone>(
    list: &mut Vec<T>,
    rows: &Range<usize>,
    delta: isize,
    fill: T,
) -> bool {
    let Some(old_end) = rows.end.checked_add_signed(-delta) else {
        return false;
    };
    if old_end < rows.start || old_end > list.len() {
        return false;
    }
    list.splice(rows.start..old_end, std::iter::repeat_n(fill, rows.len()));
    true
}

/// `range`, an old range of rows, in the new numbering after an edit of
/// `edit` (new numbering) with `delta` more rows. A row before the edit
/// keeps its number, and a row after it moves by `delta`. An end that falls
/// inside the edit takes the end of the edit, so the range keeps every row
/// it may cover.
fn renumber_range(range: Range<usize>, edit: &Range<usize>, delta: isize) -> Range<usize> {
    let old_end = edit.end.saturating_add_signed(-delta);
    let start = if range.start < edit.start {
        range.start
    } else if range.start >= old_end {
        range.start.saturating_add_signed(delta)
    } else {
        edit.start
    };
    let end = if range.end <= edit.start {
        range.end
    } else if range.end >= old_end {
        range.end.saturating_add_signed(delta)
    } else {
        edit.end
    };
    start..end.max(start)
}

impl RowLooks {
    #[cfg(test)]
    pub(super) fn masks(&self) -> &[Vec<bool>] {
        &self.masks
    }

    pub(super) fn insets(&self) -> &[usize] {
        &self.insets
    }

    #[cfg(test)]
    pub(super) fn reserves(&self) -> &[usize] {
        &self.reserves
    }

    pub(super) fn image_lines(&self) -> &[Option<usize>] {
        &self.image_lines
    }

    pub(super) fn hidden(&self) -> Option<&Range<usize>> {
        self.hidden.as_ref()
    }

    #[cfg(test)]
    pub(super) fn no_wrap(&self) -> &[bool] {
        &self.no_wrap
    }

    pub(super) fn stamps(&self) -> &RowStamps {
        &self.stamps
    }

    pub(super) fn stamps_mut(&mut self) -> &mut RowStamps {
        &mut self.stamps
    }

    pub(super) fn layout(&self) -> &Layout {
        &self.layout
    }

    pub(super) fn pending(&self) -> Option<&PendingLayout> {
        self.pending.as_ref()
    }

    /// The background layout that a new stub waits for, or `None`: no stub
    /// is installed, or its job was already handed out.
    pub(super) fn take_job(
        &mut self,
        text: &Text,
        width: usize,
    ) -> Option<super::PendingLayoutJob> {
        // The owner asks on every frame: copy the looks only for a job that
        // is due.
        if !self.pending.as_ref().is_some_and(|p| p.looks.is_none()) {
            return None;
        }
        let snapshot = LookSnapshot {
            masks: self.masks.clone(),
            insets: self.insets.clone(),
            reserves: self.reserves.clone(),
            hidden: self.hidden.clone(),
            no_wrap: self.no_wrap.clone(),
        };
        #[cfg(test)]
        {
            self.snapshots_taken += 1;
        }
        let pending = self.pending.as_mut()?;
        pending.looks = Some(snapshot.clone());
        Some(super::PendingLayoutJob {
            generation: pending.generation,
            text: text.clone(),
            width,
            looks: snapshot,
        })
    }

    /// Put a background layout in place of the stub. The rows whose look
    /// changed since the job was handed out lay out again. Refused, with
    /// `false`, when no handed-out job waits for `generation`, or when the
    /// layout's width is not the stub's.
    pub(super) fn install(
        &mut self,
        text: &Text,
        generation: u64,
        layout: Layout,
        keep: ViewKeep<'_>,
    ) -> bool {
        let Some(pending) = self.pending.take_if(|p| {
            p.generation == generation && p.width == layout.width() && p.looks.is_some()
        }) else {
            return false;
        };
        let snapshot = pending.looks.expect("a handed-out job keeps its snapshot");
        self.layout = layout;
        let rows = self.layout.row_count();
        let hidden = |range: &Option<Range<usize>>, row: usize| {
            range.as_ref().is_some_and(|h| h.contains(&row))
        };
        let changed: Vec<usize> = (0..rows)
            .filter(|&row| {
                snapshot.masks.get(row) != self.masks.get(row)
                    || snapshot.insets.get(row) != self.insets.get(row)
                    || snapshot.reserves.get(row) != self.reserves.get(row)
                    || snapshot.no_wrap.get(row) != self.no_wrap.get(row)
                    || hidden(&snapshot.hidden, row) != hidden(&self.hidden, row)
            })
            .collect();
        // With no edit, the report holds runs only, so the width goes unused.
        let report = runs_of(&changed, None);
        let width = u16::try_from(pending.width).unwrap_or(u16::MAX);
        self.apply(text, &report, width, generation, keep);
        true
    }

    #[cfg(test)]
    pub(super) fn snapshots_taken_for_testing(&self) -> usize {
        self.snapshots_taken
    }

    /// Put `layout` in place. Tests only.
    #[cfg(test)]
    pub(super) fn set_layout_for_testing(&mut self, layout: Layout) {
        self.layout = layout;
    }

    /// The rows whose laid pad lines differ from their reserve: a hidden
    /// row lays out no pads, whatever it reserves.
    fn rows_with_stale_pads(&self) -> Vec<usize> {
        if self.reserves.is_empty() {
            return Vec::new();
        }
        let rows = self.layout.row_count();
        let mut laid = vec![0; rows];
        for line in self.layout.visual_lines().iter().filter(|l| l.pad) {
            if let Some(count) = laid.get_mut(line.logical_row) {
                *count += 1;
            }
        }
        let wanted = |row: usize| {
            let hidden = self.hidden.as_ref().is_some_and(|h| h.contains(&row));
            if hidden {
                0
            } else {
                self.reserves.get(row).copied().unwrap_or(0)
            }
        };
        (0..rows).filter(|&row| laid[row] != wanted(row)).collect()
    }

    /// Lay out what `report` names: the only code that writes the layout.
    ///
    /// - `All`: the whole note, or a stub and a [`PendingLayout`] on a note
    ///   of [`LARGE_BUFFER_THRESHOLD`] rows or more.
    /// - `Runs`: each run alone, in the given order: the edit run first,
    ///   with the change in the line count. A run above the viewport keeps
    ///   the viewport on the same text.
    ///
    /// Then the cursor's visual row is found again.
    pub(super) fn apply(
        &mut self,
        text: &Text,
        report: &LookReport,
        width: u16,
        generation: u64,
        keep: ViewKeep<'_>,
    ) {
        let hints = row_hints(
            &self.masks,
            &self.insets,
            &self.reserves,
            self.hidden.as_ref(),
            &self.no_wrap,
        );
        match report {
            LookReport::Same => {}
            LookReport::All => {
                if text.line_count() >= LARGE_BUFFER_THRESHOLD {
                    self.layout = Layout::unwrapped(text);
                    self.pending = Some(PendingLayout {
                        generation,
                        width: width as usize,
                        looks: None,
                    });
                } else {
                    self.layout = Layout::compute(text, width as usize, Metrics::default(), &hints);
                    self.pending = None;
                }
            }
            // A stub lays out nothing more: the install compares the looks
            // and lays out the rows that changed.
            LookReport::Runs(_) if self.pending.is_some() => {}
            LookReport::Runs(runs) => {
                for run in runs {
                    // The row after the run, in the layout's numbering.
                    let after = run.rows.end.saturating_add_signed(-run.delta);
                    let below = self.layout.row_start(after);
                    let before = self.layout.visual_line_count();
                    self.layout
                        .relayout_rows(text, &hints, run.rows.clone(), run.delta);
                    let grown = self.layout.visual_line_count() as isize - before as isize;
                    if grown != 0 && below.is_some_and(|start| keep.viewport.top() >= start) {
                        keep.viewport.scroll_by(&self.layout, grown);
                    }
                }
            }
        }
        // The text is not always the buffer's: a replace preview's rows
        // can leave the cursor past the end of its row. Then the visual
        // row stays as it was, and the viewport with it.
        let (row, col) = keep.cursor;
        *keep.cursor_vrow = text
            .position(row, Column::new(col))
            .map(|at| self.layout.visual_row_of(at))
            .unwrap_or(*keep.cursor_vrow);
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
        row_hints(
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
                reveal::visible_positions_with(
                    &line,
                    RowFacts {
                        parsed,
                        stamps: self.stamps.row(row),
                    },
                    cursor_col,
                    force_raw,
                )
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
            no_wrap: self.stamps.row(row).grid().is_some(),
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
            renumbered_hidden = old_hidden.clone().map(|h| renumber_range(h, edit, *delta));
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
        if candidates.stale_pads {
            changed.extend(
                self.rows_with_stale_pads()
                    .into_iter()
                    .filter(|&row| row < rows),
            );
            changed.sort_unstable();
            changed.dedup();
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
                    .map(|rows| RelayoutRun { rows, delta: 0 })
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
            others.push(RelayoutRun {
                rows: run,
                delta: 0,
            });
        }
    }
    let mut out = vec![RelayoutRun {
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
    use crate::ropetext::{Metrics, Text};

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

    fn runs(report: LookReport) -> Vec<RelayoutRun> {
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
            LookReport::Runs(vec![RelayoutRun {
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
            LookReport::Runs(vec![RelayoutRun {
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
            LookReport::Runs(vec![RelayoutRun {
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
                RelayoutRun {
                    rows: 8..9,
                    delta: 1
                },
                RelayoutRun {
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
                RelayoutRun {
                    rows: 1..2,
                    delta: 0
                },
                RelayoutRun {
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
            RelayoutRun {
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
            LookReport::Runs(vec![RelayoutRun {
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
        let n = note(&lines);
        let mut tables = TableState::default();
        let mut looks = RowLooks::default();
        tables.rebuild(&n.parsed, looks.stamps(), &n.text);
        tables.stamp(looks.stamps_mut(), 0);
        looks.refresh(&inputs(&n, None, (0, 0)), Candidates::all());
        assert!(looks.no_wrap()[2], "a grid row does not wrap");
        // The cursor enters the table: it reveals, and its rows lose the grid.
        let restamped = tables.stamp(looks.stamps_mut(), 3);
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

    /// A store filled from `note` and laid out at `width`, with a viewport
    /// of `height` lines.
    fn laid(note: &Note, cursor: (usize, usize), width: u16) -> (RowLooks, Viewport, usize) {
        let mut looks = filled(note, cursor);
        let mut viewport = Viewport::new(10);
        let mut vrow = 0;
        looks.apply(
            &note.text,
            &LookReport::All,
            width,
            1,
            ViewKeep {
                viewport: &mut viewport,
                cursor_vrow: &mut vrow,
                cursor,
            },
        );
        (looks, viewport, vrow)
    }

    fn lines_of(layout: &Layout, row: usize) -> Vec<crate::ropetext::VisualLine> {
        layout
            .visual_lines()
            .iter()
            .filter(|l| l.logical_row == row)
            .cloned()
            .collect()
    }

    fn apply(
        looks: &mut RowLooks,
        note: &Note,
        report: &LookReport,
        viewport: &mut Viewport,
        vrow: &mut usize,
        cursor: (usize, usize),
    ) {
        looks.apply(
            &note.text,
            report,
            10,
            2,
            ViewKeep {
                viewport,
                cursor_vrow: vrow,
                cursor,
            },
        );
    }

    #[test]
    fn apply_lays_out_each_run_alone() {
        let mut lines = rows(30);
        lines[2] = "a [link](https://example.com/a) here".into();
        lines[25] = "b [link](https://example.com/b) here".into();
        let n = note(&strs(&lines));
        let (mut looks, mut viewport, mut vrow) = laid(&n, (2, 4), 10);
        let between = lines_of(looks.layout(), 10);
        let mut candidates = Candidates::default();
        candidates.row(2);
        candidates.row(25);
        let report = looks.refresh(&inputs(&n, None, (25, 4)), candidates);
        assert_eq!(runs(report.clone()).len(), 2);
        apply(&mut looks, &n, &report, &mut viewport, &mut vrow, (25, 4));
        assert_eq!(lines_of(looks.layout(), 10), between);
        let fresh = Layout::compute(&n.text, 10, Metrics::default(), &looks.hints());
        assert_eq!(looks.layout().visual_lines(), fresh.visual_lines());
    }

    #[test]
    fn apply_takes_the_edit_run_first() {
        let mut before = rows(12);
        before[2] = "a [link](https://example.com/a) here".into();
        before[3] = "b [link](https://example.com/b) here".into();
        let (mut looks, mut viewport, mut vrow) = laid(&note(&strs(&before)), (2, 4), 10);
        let mut after = before.clone();
        after.insert(8, "a new row that wraps".into());
        let n = note(&strs(&after));
        let mut candidates = Candidates::edit(8..9, 1);
        candidates.row(2);
        candidates.row(3);
        let report = looks.refresh(&inputs(&n, None, (3, 4)), candidates);
        apply(&mut looks, &n, &report, &mut viewport, &mut vrow, (3, 4));
        let fresh = Layout::compute(&n.text, 10, Metrics::default(), &looks.hints());
        assert_eq!(looks.layout().visual_lines(), fresh.visual_lines());
    }

    #[test]
    fn apply_keeps_the_viewport_on_the_same_text() {
        let before = rows(30);
        let (mut looks, mut viewport, mut vrow) = laid(&note(&strs(&before)), (25, 0), 20);
        let top_row = |looks: &RowLooks, viewport: &Viewport| {
            looks.layout().visual_lines()[viewport.top()].logical_row
        };
        viewport.scroll_by(looks.layout(), 20);
        let shown = top_row(&looks, &viewport);
        let top = viewport.top();
        let mut after = before.clone();
        after[3] = "a row long enough to wrap twice".into();
        let n = note(&strs(&after));
        let report = looks.refresh(&inputs(&n, None, (25, 0)), Candidates::edit(3..4, 0));
        looks.apply(
            &n.text,
            &report,
            20,
            2,
            ViewKeep {
                viewport: &mut viewport,
                cursor_vrow: &mut vrow,
                cursor: (25, 0),
            },
        );
        assert_eq!(viewport.top(), top + 1, "the row grew by one line");
        assert_eq!(top_row(&looks, &viewport), shown);
    }

    #[test]
    fn apply_finds_the_cursor_visual_row_again() {
        let before = rows(10);
        let (mut looks, mut viewport, mut vrow) = laid(&note(&strs(&before)), (8, 0), 20);
        assert_eq!(vrow, 8);
        let mut after = before.clone();
        after[3] = "a row long enough to wrap twice".into();
        let n = note(&strs(&after));
        let report = looks.refresh(&inputs(&n, None, (8, 0)), Candidates::edit(3..4, 0));
        looks.apply(
            &n.text,
            &report,
            20,
            2,
            ViewKeep {
                viewport: &mut viewport,
                cursor_vrow: &mut vrow,
                cursor: (8, 0),
            },
        );
        assert_eq!(vrow, 9);
    }

    #[test]
    fn apply_on_all_lays_out_a_stub_on_a_large_note() {
        let lines = rows(LARGE_BUFFER_THRESHOLD + 5);
        let n = note(&strs(&lines));
        let (looks, _, _) = laid(&n, (0, 0), 5);
        assert_eq!(looks.layout().visual_line_count(), lines.len());
        assert!(looks.pending().is_some(), "a background layout is due");
    }

    #[test]
    fn a_hidden_range_that_ends_at_the_edit_keeps_its_last_row() {
        // The block's rows 1 to 4 stay where they are when row 6 goes.
        assert_eq!(renumber_range(1..5, &(5..7), -1), 1..5);
        // A range after the edit moves with it.
        assert_eq!(renumber_range(9..12, &(5..7), -1), 8..11);
        // An end inside the edit takes the end of the edit.
        assert_eq!(renumber_range(1..6, &(5..7), -1), 1..7);
    }

    /// A large note with a link on row 5, laid out at width 10: a stub and
    /// a pending background layout.
    fn stubbed() -> (Note, RowLooks, Viewport, usize) {
        let mut lines = rows(LARGE_BUFFER_THRESHOLD + 5);
        lines[5] = "a [link](https://example.com/a) here".into();
        let n = note(&strs(&lines));
        let (looks, viewport, vrow) = laid(&n, (0, 0), 10);
        assert!(looks.pending().is_some(), "precondition: a stub");
        (n, looks, viewport, vrow)
    }

    /// Move the cursor onto the link of row 5 and apply the report.
    fn onto_the_link(n: &Note, looks: &mut RowLooks, viewport: &mut Viewport, vrow: &mut usize) {
        let mut candidates = Candidates::default();
        candidates.row(0);
        candidates.row(5);
        let report = looks.refresh(&inputs(n, None, (5, 4)), candidates);
        assert!(
            matches!(report, LookReport::Runs(_)),
            "the link row changed"
        );
        apply(looks, n, &report, viewport, vrow, (5, 4));
    }

    fn keep<'a>(viewport: &'a mut Viewport, vrow: &'a mut usize) -> ViewKeep<'a> {
        ViewKeep {
            viewport,
            cursor_vrow: vrow,
            cursor: (5, 4),
        }
    }

    #[test]
    fn while_a_stub_is_installed_runs_lay_out_nothing() {
        let (n, mut looks, mut viewport, mut vrow) = stubbed();
        let stub = looks.layout().visual_lines().to_vec();
        onto_the_link(&n, &mut looks, &mut viewport, &mut vrow);
        assert_eq!(looks.layout().visual_lines(), &stub[..], "the stub stays");
    }

    #[test]
    fn an_install_applies_the_rows_that_changed_since_the_snapshot() {
        let (n, mut looks, mut viewport, mut vrow) = stubbed();
        let job = looks.take_job(&n.text, 10).expect("a job is due");
        onto_the_link(&n, &mut looks, &mut viewport, &mut vrow);
        let layout = Layout::compute(&job.text, job.width, Metrics::default(), &job.looks.hints());
        assert!(looks.install(
            &n.text,
            job.generation,
            layout,
            keep(&mut viewport, &mut vrow)
        ));
        let fresh = Layout::compute(&n.text, 10, Metrics::default(), &looks.hints());
        assert_eq!(looks.layout().visual_lines(), fresh.visual_lines());
        assert!(looks.pending().is_none());
    }

    #[test]
    fn an_install_with_no_change_since_the_snapshot_lays_out_nothing_more() {
        let (n, mut looks, mut viewport, mut vrow) = stubbed();
        let job = looks.take_job(&n.text, 10).expect("a job is due");
        let layout = Layout::compute(&job.text, job.width, Metrics::default(), &job.looks.hints());
        let lines = layout.visual_lines().to_vec();
        assert!(looks.install(
            &n.text,
            job.generation,
            layout,
            keep(&mut viewport, &mut vrow)
        ));
        assert_eq!(looks.layout().visual_lines(), &lines[..]);
    }

    #[test]
    fn a_stale_install_is_refused() {
        let (n, mut looks, mut viewport, mut vrow) = stubbed();
        let job = looks.take_job(&n.text, 10).expect("a job is due");
        assert!(
            looks.take_job(&n.text, 10).is_none(),
            "a job is handed out once"
        );
        // A full change installs a new stub for a new generation.
        looks.refresh(&inputs(&n, None, (0, 0)), Candidates::all());
        looks.apply(
            &n.text,
            &LookReport::All,
            10,
            2,
            keep(&mut viewport, &mut vrow),
        );
        let stub = looks.layout().visual_lines().to_vec();
        let layout = Layout::compute(&job.text, job.width, Metrics::default(), &job.looks.hints());
        assert!(!looks.install(
            &n.text,
            job.generation,
            layout,
            keep(&mut viewport, &mut vrow)
        ));
        assert_eq!(looks.layout().visual_lines(), &stub[..]);
        assert!(looks.pending().is_some());
    }

    #[test]
    fn a_stale_pad_candidate_reports_the_rows_whose_pads_differ() {
        let n = note(&["a", "b", "c", "d"]);
        let (mut looks, _viewport, _vrow) = laid(&n, (0, 0), 10);
        looks.set_reserves_for_testing(vec![0, 2, 0, 1]);
        let mut candidates = Candidates::default();
        candidates.stale_pads();
        let report = looks.refresh(&inputs(&n, None, (0, 0)), candidates);
        assert_eq!(
            runs(report),
            vec![
                RelayoutRun {
                    rows: 1..2,
                    delta: 0
                },
                RelayoutRun {
                    rows: 3..4,
                    delta: 0
                },
            ]
        );
        // With no stale-pad candidate, the same reserves report nothing.
        let report = looks.refresh(&inputs(&n, None, (0, 0)), Candidates::default());
        assert_eq!(report, LookReport::Same);
    }

    #[test]
    fn take_job_with_no_stub_takes_no_snapshot() {
        let n = note(&["a", "b"]);
        let (mut looks, _viewport, _vrow) = laid(&n, (0, 0), 10);
        assert!(
            looks.pending().is_none(),
            "precondition: a small note has no stub"
        );
        assert!(looks.take_job(&n.text, 10).is_none());
        assert_eq!(looks.snapshots_taken_for_testing(), 0);
    }
}
