//! The view stamps of a row and the facts the cell plan reads.
//!
//! A view stamp is a fact that the display writes on a row after the parse:
//! the grid of a table row and the numbers of its footnotes. The parse never
//! holds them. [`RowFacts`] bundles a row's parse with its stamps, and every
//! reader of what a character draws takes it (ADR 0076, amendment of
//! 2026-12-09).

use super::table::TableGrid;
use super::{ElementKind, ParsedLine};

/// What [`ViewStamps::set_footnotes`] changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StampChange {
    /// The stamp is as it was.
    None,
    /// Only the drawn digits changed, such as `³` to `⁴`. The visible
    /// cells, and so the mask and the wrap, are the same: the row only
    /// draws again.
    Glyphs,
    /// The slots changed, such as `⁹` to `¹⁰`, or a stamp came or went.
    /// The row's mask and wrap change.
    Slots,
}

/// A footnote marker or definition label that draws as a number. The range
/// is the element's. Each digit draws on one slot: a char of the range that
/// is ASCII graphic, so the slot and the digit are both one cell wide.
/// `glyphs` holds each slot and the char it draws, in position order. Every
/// other char of the range is hidden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FootnoteNumber {
    pub(crate) start_char: usize,
    pub(crate) end_char: usize,
    pub(crate) glyphs: Vec<(usize, char)>,
}

/// The view stamps of one row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewStamps {
    grid: Option<TableGrid>,
    footnotes: Vec<FootnoteNumber>,
    /// The `(start, number)` pairs the footnote stamp was last built from.
    numbers: Vec<(usize, usize)>,
}

/// No grid and no numbers, to borrow for a row with no stamps.
static NO_STAMPS: ViewStamps = ViewStamps::EMPTY;

impl ViewStamps {
    /// No grid and no numbers.
    pub const EMPTY: ViewStamps = ViewStamps {
        grid: None,
        footnotes: Vec::new(),
        numbers: Vec::new(),
    };

    /// The stamps of a row that has none, borrowed for any lifetime.
    pub fn none() -> &'static ViewStamps {
        &NO_STAMPS
    }

    /// The grid stamped on this table row, if any.
    pub(crate) fn grid(&self) -> Option<&TableGrid> {
        self.grid.as_ref()
    }

    /// Stamp the grid of this table row, or clear it with `None`. Returns
    /// whether the stamp changed.
    pub(crate) fn set_grid(&mut self, grid: Option<TableGrid>) -> bool {
        let changed = self.grid != grid;
        self.grid = grid;
        changed
    }

    /// The footnote numbers stamped on this row, by start char.
    pub(crate) fn footnotes(&self) -> &[FootnoteNumber] {
        &self.footnotes
    }

    /// Stamp the footnote numbers of `line`, parsed as `parsed`. Each pair
    /// is a footnote element's start char and its number. The stamp
    /// replaces the old one. A pair whose start is no footnote element, or
    /// whose number has more digits than the element has slots, gives no
    /// stamp: that element keeps its label look. Returns what changed.
    pub(crate) fn set_footnotes(
        &mut self,
        parsed: &ParsedLine,
        line: &str,
        numbers: &[(usize, usize)],
    ) -> StampChange {
        let chars: Vec<char> = line.chars().collect();
        let mut stamps: Vec<FootnoteNumber> = numbers
            .iter()
            .filter_map(|&(start, number)| footnote_stamp(parsed, &chars, start, number))
            .collect();
        stamps.sort_by_key(|stamp| stamp.start_char);
        stamps.dedup_by_key(|stamp| stamp.start_char);
        let slots = |stamps: &[FootnoteNumber]| -> Vec<(usize, usize, Vec<usize>)> {
            stamps
                .iter()
                .map(|s| {
                    let at = s.glyphs.iter().map(|(slot, _)| *slot).collect();
                    (s.start_char, s.end_char, at)
                })
                .collect()
        };
        let change = if stamps == self.footnotes {
            StampChange::None
        } else if slots(&stamps) == slots(&self.footnotes) {
            StampChange::Glyphs
        } else {
            StampChange::Slots
        };
        self.footnotes = stamps;
        self.numbers = numbers.to_vec();
        change
    }

    /// Whether the footnote stamp was last built from `numbers`. On a row
    /// whose text did not change, the same numbers build the same stamp.
    pub(crate) fn holds_numbers(&self, numbers: &[(usize, usize)]) -> bool {
        self.numbers == numbers
    }

    /// The stamp whose range holds `pos`.
    fn stamp_at(&self, pos: usize) -> Option<&FootnoteNumber> {
        self.footnotes
            .iter()
            .find(|stamp| stamp.start_char <= pos && pos < stamp.end_char)
    }

    /// Whether the char at `pos` draws as content off the caret: inside a
    /// stamped number only its slots do, elsewhere the parse's
    /// `content_vis` decides.
    pub(crate) fn shows_content(&self, parsed: &ParsedLine, pos: usize) -> bool {
        match self.stamp_at(pos) {
            Some(stamp) => stamp.glyphs.iter().any(|(slot, _)| *slot == pos),
            None => parsed.content_vis.get(pos).copied().unwrap_or(false),
        }
    }

    /// The char a stamped number draws on slot `pos`, else `None`.
    pub(crate) fn glyph_at(&self, pos: usize) -> Option<char> {
        self.stamp_at(pos)?
            .glyphs
            .iter()
            .find(|(slot, _)| *slot == pos)
            .map(|(_, glyph)| *glyph)
    }

    /// The start of the stamped number whose slot is `pos`: a click on any
    /// of its digits lands there, before the `[`, as on its first digit.
    pub(crate) fn stamp_start_at_slot(&self, pos: usize) -> Option<usize> {
        let stamp = self.stamp_at(pos)?;
        stamp
            .glyphs
            .iter()
            .any(|(slot, _)| *slot == pos)
            .then_some(stamp.start_char)
    }
}

/// The stamp of the footnote element of `parsed` that starts at `start`,
/// drawing `number`. A definition followed by a char that is not
/// whitespace takes one more slot, which draws a space.
fn footnote_stamp(
    parsed: &ParsedLine,
    chars: &[char],
    start: usize,
    number: usize,
) -> Option<FootnoteNumber> {
    let element = parsed.elements.iter().find(|e| {
        e.start_char == start
            && matches!(
                e.kind,
                ElementKind::FootnoteMarker | ElementKind::FootnoteDefinition
            )
    })?;
    let mut glyphs: Vec<char> = crate::logic::editor::footnote::superscript_number(number)
        .chars()
        .collect();
    let followed = chars
        .get(element.end_char)
        .is_some_and(|c| !c.is_whitespace());
    if element.kind == ElementKind::FootnoteDefinition && followed {
        glyphs.push(' ');
    }
    let slots: Vec<usize> = (element.start_char..element.end_char.min(chars.len()))
        .filter(|&pos| chars[pos].is_ascii_graphic())
        .take(glyphs.len())
        .collect();
    (slots.len() == glyphs.len()).then(|| FootnoteNumber {
        start_char: element.start_char,
        end_char: element.end_char,
        glyphs: slots.into_iter().zip(glyphs).collect(),
    })
}

/// Everything that decides what each character of one row draws as.
#[derive(Debug, Clone, Copy)]
pub struct RowFacts<'a> {
    pub parsed: &'a ParsedLine,
    pub stamps: &'a ViewStamps,
}

impl<'a> RowFacts<'a> {
    /// A row with no view stamps: a test, or a caller with no display.
    pub fn unstamped(parsed: &'a ParsedLine) -> Self {
        Self {
            parsed,
            stamps: ViewStamps::none(),
        }
    }

    /// Whether the char at `pos` draws as content off the caret.
    pub(crate) fn shows_content(self, pos: usize) -> bool {
        self.stamps.shows_content(self.parsed, pos)
    }
}

/// A parsed line with its own view stamps, for tests that stamp a line
/// with no display.
#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct StampedLine {
    pub(crate) parsed: ParsedLine,
    pub(crate) stamps: ViewStamps,
}

#[cfg(test)]
impl StampedLine {
    /// `line` parsed, with no stamps yet.
    pub(crate) fn of(parsed: ParsedLine) -> Self {
        Self {
            parsed,
            stamps: ViewStamps::default(),
        }
    }

    /// `line` parsed and stamped with `numbers` (element start, number).
    pub(crate) fn with_numbers(line: &str, numbers: &[(usize, usize)]) -> Self {
        let mut stamped = Self::of(ParsedLine::parse(line));
        stamped.stamps.set_footnotes(&stamped.parsed, line, numbers);
        stamped
    }

    pub(crate) fn facts(&self) -> RowFacts<'_> {
        RowFacts {
            parsed: &self.parsed,
            stamps: &self.stamps,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamped(line: &str, numbers: &[(usize, usize)]) -> (ParsedLine, ViewStamps) {
        let parsed = ParsedLine::parse(line);
        let mut stamps = ViewStamps::default();
        stamps.set_footnotes(&parsed, line, numbers);
        (parsed, stamps)
    }

    #[test]
    fn an_unstamped_row_shows_its_content_as_the_parse_says() {
        let line = "a [^x] **b**";
        let parsed = ParsedLine::parse(line);
        let facts = RowFacts::unstamped(&parsed);
        for (pos, &visible) in parsed.content_vis.iter().enumerate() {
            assert_eq!(facts.shows_content(pos), visible, "char {pos}");
        }
        assert_eq!(facts.stamps, &ViewStamps::EMPTY);
    }

    #[test]
    fn the_same_numbers_again_report_no_change() {
        let line = "a [^x]";
        let (parsed, mut stamps) = stamped(line, &[(2, 1)]);
        assert_eq!(
            stamps.set_footnotes(&parsed, line, &[(2, 1)]),
            StampChange::None
        );
    }

    #[test]
    fn a_digit_of_the_same_width_reports_glyphs() {
        let line = "a [^x]";
        let (parsed, mut stamps) = stamped(line, &[(2, 3)]);
        assert_eq!(
            stamps.set_footnotes(&parsed, line, &[(2, 4)]),
            StampChange::Glyphs
        );
    }

    #[test]
    fn a_number_that_grows_a_digit_reports_slots() {
        let line = "a [^x]";
        let parsed = ParsedLine::parse(line);
        let mut stamps = ViewStamps::default();
        // A first stamp, from no stamp, takes the slots of the label.
        assert_eq!(
            stamps.set_footnotes(&parsed, line, &[(2, 9)]),
            StampChange::Slots
        );
        assert_eq!(
            stamps.set_footnotes(&parsed, line, &[(2, 10)]),
            StampChange::Slots
        );
        assert_eq!(stamps.set_footnotes(&parsed, line, &[]), StampChange::Slots);
    }

    #[test]
    fn a_number_too_long_for_its_slots_gives_no_stamp() {
        let line = "[^é]";
        let (_, stamps) = stamped(line, &[(0, 1234)]);
        assert!(stamps.footnotes().is_empty());
    }

    #[test]
    fn a_pair_that_starts_no_footnote_gives_no_stamp() {
        let line = "a [^x] b";
        let (parsed, stamps) = stamped(line, &[(0, 1)]);
        assert!(stamps.footnotes().is_empty());
        assert_eq!(stamps.glyph_at(2), None);
        assert!(stamps.shows_content(&parsed, 4), "the label shows");
    }
}
