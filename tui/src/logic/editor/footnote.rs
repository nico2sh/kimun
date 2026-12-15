//! The **footnote peek**'s content, sizes and copy, shared by both apps (see
//! `CONTEXT.md`, **Footnote peek**). Each app draws its own peek from these.

use std::ops::Range;

use kimun_core::toolkit::scan::{Footnotes, frontmatter_lines};

use super::markdown::ParsedBuffer;

pub mod follow;
pub mod peek;

/// The widest a peek gets, in terminal columns, border included. The desktop
/// app takes the same number of editor cells.
pub const PEEK_MAX_COLS: u16 = 60;

/// The most inner rows a peek shows, the heading and the "Go to definition"
/// row included, so the definition gets 8. A longer definition scrolls
/// inside the peek.
pub const PEEK_MAX_ROWS: u16 = 10;

/// The peek's action row.
pub const GO_TO_DEFINITION: &str = "Go to definition";

/// The footnote model of a note from its editor parse: the spans the parse
/// tagged, which leaves out code, less the rows in `frontmatter`. `line`
/// gives the text of a row, and `None` past the end. This is the one rule
/// for what counts as a footnote.
pub fn footnotes_from_parse(
    parsed: &ParsedBuffer,
    frontmatter: Option<Range<usize>>,
    line: impl Fn(usize) -> Option<String>,
) -> Footnotes {
    let frontmatter = frontmatter.unwrap_or_default();
    let spans = parsed
        .lines
        .iter()
        .enumerate()
        .filter(|(row, _)| !frontmatter.contains(row))
        .flat_map(|(row, parsed)| {
            parsed
                .footnote_spans()
                .iter()
                .map(move |(span, definition)| (row, span.clone(), *definition))
        });
    Footnotes::from_spans(spans, line)
}

/// The footnote model of `text`, through the editor parse and the front
/// matter rule of core. For a note that no editor shows, such as a facet
/// view member.
pub fn note_footnotes(text: &str) -> Footnotes {
    let rows: Vec<String> = text
        .split('\n')
        .map(|row| row.strip_suffix('\r').unwrap_or(row).to_string())
        .collect();
    let parsed = ParsedBuffer::parse_lines(&rows);
    let frontmatter = frontmatter_lines(text).map(|block| block.lines);
    footnotes_from_parse(&parsed, frontmatter, |row| rows.get(row).cloned())
}

/// `n` in superscript digits, one for each decimal digit: `12` is `¹²`.
pub fn superscript_number(n: usize) -> String {
    const DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    n.to_string()
        .chars()
        .map(|d| DIGITS[d.to_digit(10).unwrap_or(0) as usize])
        .collect()
}

/// What a peek on a broken marker says, with the label as written.
pub fn missing_message(label: &str) -> String {
    format!("No definition for `[^{label}]`")
}

/// What a peek shows for one marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeekContent {
    /// The marker has a definition. `line` and `col` give where the
    /// definition text starts in the note, the target of the jump.
    /// `number` is the label's footnote number in the note.
    Definition {
        label: String,
        number: Option<usize>,
        text: String,
        line: usize,
        col: usize,
    },
    /// The marker is broken: the note has no definition for it.
    Missing {
        label: String,
        number: Option<usize>,
    },
}

impl PeekContent {
    /// The peek for the marker labelled `label` (as written), from a note's
    /// footnote model already read.
    pub fn of(footnotes: &Footnotes, label: &str) -> Self {
        let number = footnotes.number(label);
        match footnotes.definition(label) {
            Some(def) => Self::Definition {
                label: label.to_string(),
                number,
                text: def.text.clone(),
                line: def.text_start.0,
                col: def.text_start.1,
            },
            None => Self::Missing {
                label: label.to_string(),
                number,
            },
        }
    }

    /// The marker's label as written.
    pub fn label(&self) -> &str {
        match self {
            Self::Definition { label, .. } | Self::Missing { label, .. } => label,
        }
    }

    /// The peek's first line: the label's number in superscript, a space,
    /// and the label as written, such as `¹ woz`. The label alone when the
    /// label has no number.
    pub fn heading(&self) -> String {
        let number = match self {
            Self::Definition { number, .. } | Self::Missing { number, .. } => *number,
        };
        match number {
            Some(n) => format!("{} {}", superscript_number(n), self.label()),
            None => self.label().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The peek for `label` in the whole note `text`.
    fn peek_for(text: &str, label: &str) -> PeekContent {
        PeekContent::of(&note_footnotes(text), label)
    }

    #[test]
    fn peek_heading_shows_the_number_and_the_label() {
        let peek = peek_for("a [^x] [^Woz]\n\n[^woz]: W", "Woz");
        assert_eq!(peek.heading(), "² Woz");
        assert_eq!(peek_for("[^gone]", "gone").heading(), "¹ gone");
    }

    #[test]
    fn superscript_number_maps_each_digit() {
        assert_eq!(superscript_number(1), "¹");
        assert_eq!(superscript_number(10), "¹⁰");
        assert_eq!(superscript_number(907), "⁹⁰⁷");
        assert_eq!(superscript_number(23456), "²³⁴⁵⁶");
    }

    #[test]
    fn peek_content_for_a_broken_label_is_missing() {
        assert_eq!(missing_message("x"), "No definition for `[^x]`");
        assert_eq!(
            peek_for("a [^x] b", "x"),
            PeekContent::Missing {
                label: "x".into(),
                number: Some(1),
            }
        );
    }

    #[test]
    fn peek_content_holds_the_whole_definition_text() {
        let text = "a [^Woz] b\n\n[^woz]: Wozniak\n    and more\n\n    last";
        let peek = peek_for(text, "Woz");
        assert_eq!(
            peek,
            PeekContent::Definition {
                label: "Woz".into(),
                number: Some(1),
                text: "Wozniak\nand more\n\nlast".into(),
                line: 2,
                col: 8,
            }
        );
        assert_eq!(peek.label(), "Woz");
    }
}

#[cfg(test)]
mod note_footnotes_tests {
    use super::*;

    #[test]
    fn a_marker_in_a_code_span_or_block_does_not_count() {
        let f = note_footnotes("`[^code]` x\n\n```\n[^fence]\n```\n\n    [^indented]\n");
        assert!(f.markers().is_empty(), "{:?}", f.markers());
        assert!(f.definitions().is_empty());
    }

    #[test]
    fn a_marker_in_the_front_matter_does_not_count() {
        let f = note_footnotes("---\nnote: [^fm]\n---\nbody [^b]\n");
        let keys: Vec<_> = f
            .markers()
            .iter()
            .map(|m| (m.line, m.span.key.as_str()))
            .collect();
        assert_eq!(keys, [(3, "b")]);
    }

    #[test]
    fn a_one_word_definition_counts() {
        let f = note_footnotes("a [^woz]\n\n[^woz]: Wozniak");
        assert!(f.is_defined("woz"));
        assert_eq!(f.definition("woz").unwrap().text, "Wozniak");
    }

    #[test]
    fn labels_pair_in_any_case_and_spacing() {
        let f = note_footnotes("a [^Woz  Mem]\n\n[^woz mem]: Wozniak and more");
        assert!(f.is_defined("WOZ MEM"));
        assert_eq!(f.number("woz mem"), Some(1));
        assert_eq!(f.first_marker("Woz Mem").unwrap().line, 0);
    }

    #[test]
    fn a_marker_in_an_html_block_counts() {
        // The rule change: the editor parse draws it, so it counts.
        let f = note_footnotes("<div>\n[^x]\n</div>\n\n[^x]: d");
        assert_eq!(f.markers().len(), 1);
        assert!(f.is_defined("x"));
    }

    #[test]
    fn crlf_lines_count_like_lf() {
        let f = note_footnotes("a [^x]\r\n\r\n[^x]: def\r\n");
        assert_eq!(f.definition("x").unwrap().line, 2);
        assert_eq!(f.definition("x").unwrap().text, "def");
    }

    #[test]
    fn a_marker_in_a_later_definition_paragraph_is_code() {
        let f = note_footnotes("[^a]: x and y\n\n    see [^b]");
        assert!(f.markers().is_empty());
        assert_eq!(f.definition("a").unwrap().text, "x and y\n\nsee [^b]");
    }
}
