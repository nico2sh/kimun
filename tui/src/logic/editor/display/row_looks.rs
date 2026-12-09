//! The row looks: everything the layout needs to know about each row.
//!
//! A row look is the visible cells (the mask), the inset, the hidden flag,
//! the reserve and the no-wrap flag of one row (ADR 0078). [`RowLooks`]
//! holds them, with the image lines that the reserves come from.

use std::ops::Range;

use crate::ropetext::RowHints;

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
    /// line, in dense form.
    image_lines: Vec<Option<usize>>,
    /// The rows the layout hides: a folded front matter block's rows after
    /// its opening fence.
    hidden: Option<Range<usize>>,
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

    // Task 3 removes the mutable accessors: the store then refreshes its
    // looks itself.
    pub(super) fn masks_mut(&mut self) -> &mut Vec<Vec<bool>> {
        &mut self.masks
    }

    pub(super) fn insets_mut(&mut self) -> &mut Vec<usize> {
        &mut self.insets
    }

    pub(super) fn reserves_mut(&mut self) -> &mut Vec<usize> {
        &mut self.reserves
    }

    pub(super) fn image_lines_mut(&mut self) -> &mut Vec<Option<usize>> {
        &mut self.image_lines
    }

    pub(super) fn hidden_mut(&mut self) -> &mut Option<Range<usize>> {
        &mut self.hidden
    }

    /// The layout hints of every row, with the no-wrap flags that the
    /// tables still own until Task 3.
    pub(super) fn hints<'a>(&'a self, no_wrap: &[bool]) -> Vec<RowHints<'a>> {
        super::row_hints(
            &self.masks,
            &self.insets,
            &self.reserves,
            self.hidden.as_ref(),
            no_wrap,
        )
    }
}
