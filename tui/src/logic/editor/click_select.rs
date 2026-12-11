//! Selection by click count: the word and the line a multi-click selects,
//! and how a drag that starts on one grows. Shared by the GUI editor and the
//! GUI read-only views, so both select by one rule. The TUI mouse does not
//! use it (ADR 0043).

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::rope_buffer::RopeBuffer;
use crate::ropetext::motion::Words;

/// A buffer position: row and char column, as [`RopeBuffer::cursor`] gives it.
pub type Pos = (usize, usize);

/// What a multi-click selects, and the step a drag after it grows by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickUnit {
    Word,
    Line,
}

impl ClickUnit {
    /// The unit of the `count`-th fast click in a run: none for a single
    /// click, a word for a double, a line for a triple and every click after
    /// it.
    pub fn from_count(count: usize) -> Option<ClickUnit> {
        match count {
            0 | 1 => None,
            2 => Some(ClickUnit::Word),
            _ => Some(ClickUnit::Line),
        }
    }
}

/// The char columns of the word at char column `col` of `line`: the run of
/// word chars (letters, digits, `_`) there, else the run of whitespace or of
/// other chars. This is the `w` and Ctrl+Right word of the editor
/// ([`Words::Small`]). The run is made of whole grapheme clusters, each
/// classed by its first char, so a combining mark (a virama, a decomposed
/// accent) stays in the word of its base char. A column past the end counts
/// as the last char. `None` on an empty line.
pub fn word_at(line: &str, col: usize) -> Option<Range<usize>> {
    // Each cluster as (first char column, char count, class).
    let mut clusters = Vec::new();
    let mut start_col = 0;
    for g in line.graphemes(true) {
        let len = g.chars().count();
        let first = g.chars().next()?;
        clusters.push((start_col, len, Words::Small.class_of(first)));
        start_col += len;
    }
    let total = start_col;
    let col = col.min(total.checked_sub(1)?);
    let at = clusters.iter().rposition(|&(c, _, _)| c <= col)?;
    let kind = clusters[at].2;
    let first = clusters[..at]
        .iter()
        .rposition(|&(_, _, k)| k != kind)
        .map_or(0, |i| i + 1);
    let last = clusters[at..]
        .iter()
        .position(|&(_, _, k)| k != kind)
        .map_or(clusters.len(), |i| at + i);
    let end = clusters.get(last).map_or(total, |&(c, _, _)| c);
    Some(clusters[first].0..end)
}

/// The half-open span of `unit` at `at`. A word on an empty row is the empty
/// span at the row start. A line holds its line break, except the last line,
/// which ends at the end of the text. `at` must be inside the buffer.
pub fn unit_span(buf: &RopeBuffer, unit: ClickUnit, at: Pos) -> (Pos, Pos) {
    let row = at.0;
    match unit {
        ClickUnit::Word => {
            let line = buf.row(row).unwrap_or_default();
            match word_at(&line, at.1) {
                Some(cols) => ((row, cols.start), (row, cols.end)),
                None => ((row, 0), (row, 0)),
            }
        }
        ClickUnit::Line => {
            if row + 1 < buf.row_count() {
                ((row, 0), (row + 1, 0))
            } else {
                ((row, 0), (row, buf.row_len(row)))
            }
        }
    }
}

/// The selection of a unit drag, as `(anchor, cursor)`: `first` is the unit
/// the multi-click selected, `now` the unit under the pointer. Behind the
/// press point, the selection runs from the end of `first` back to `now`.
/// Otherwise it runs from the start of `first` to the farther end, so the
/// first unit always stays selected.
pub fn drag_span(first: (Pos, Pos), now: (Pos, Pos)) -> (Pos, Pos) {
    if now.0 < first.0 {
        (first.1, now.0)
    } else {
        (first.0, first.1.max(now.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ropetext::Text;

    #[test]
    fn a_word_is_a_run_of_one_kind_of_char() {
        assert_eq!(word_at("a #idea b", 4), Some(3..7));
        assert_eq!(word_at("a #idea b", 2), Some(2..3), "the `#` alone");
        assert_eq!(word_at("a  b", 1), Some(1..3), "the spaces");
        assert_eq!(word_at("snake_case.rs", 3), Some(0..10));
        assert_eq!(word_at("été ok", 1), Some(0..3));
        assert_eq!(word_at("end", 9), Some(0..3), "past the end: the last word");
        assert_eq!(word_at("", 0), None);
    }

    #[test]
    fn a_combining_mark_stays_in_the_word_of_its_base_char() {
        // नमस्ते: न म स ् त े, the virama U+094D and the vowel sign U+0947
        // are combining marks.
        assert_eq!(word_at("नमस्ते x", 0), Some(0..6));
        assert_eq!(word_at("नमस्ते x", 3), Some(0..6), "on the virama");
        assert_eq!(word_at("cafe\u{301} x", 1), Some(0..5));
        assert_eq!(word_at("cafe\u{301} x", 4), Some(0..5), "on the accent");
        assert_eq!(word_at("cafe\u{301} x", 6), Some(6..7));
    }

    #[test]
    fn the_count_picks_the_unit() {
        assert_eq!(ClickUnit::from_count(0), None);
        assert_eq!(ClickUnit::from_count(1), None);
        assert_eq!(ClickUnit::from_count(2), Some(ClickUnit::Word));
        assert_eq!(ClickUnit::from_count(3), Some(ClickUnit::Line));
        assert_eq!(ClickUnit::from_count(4), Some(ClickUnit::Line));
    }

    #[test]
    fn a_line_span_holds_its_line_break_except_on_the_last_line() {
        let buf = RopeBuffer::new(Text::from("one\ntwo"));
        assert_eq!(unit_span(&buf, ClickUnit::Line, (0, 1)), ((0, 0), (1, 0)));
        assert_eq!(unit_span(&buf, ClickUnit::Line, (1, 1)), ((1, 0), (1, 3)));
        let trailing = RopeBuffer::new(Text::from("one\n"));
        assert_eq!(
            unit_span(&trailing, ClickUnit::Line, (1, 0)),
            ((1, 0), (1, 0)),
            "empty last line"
        );
    }

    #[test]
    fn a_word_span_on_an_empty_row_is_empty() {
        let buf = RopeBuffer::new(Text::from("a\n\nb"));
        assert_eq!(unit_span(&buf, ClickUnit::Word, (1, 0)), ((1, 0), (1, 0)));
        assert_eq!(
            unit_span(&buf, ClickUnit::Word, (0, 9)),
            ((0, 0), (0, 1)),
            "past the end"
        );
    }

    #[test]
    fn a_drag_keeps_the_first_unit_in_both_directions() {
        let first = ((0, 4), (0, 8));
        assert_eq!(drag_span(first, ((0, 10), (0, 14))), ((0, 4), (0, 14)));
        assert_eq!(drag_span(first, ((0, 0), (0, 3))), ((0, 8), (0, 0)));
        assert_eq!(drag_span(first, first), ((0, 4), (0, 8)));
    }
}
