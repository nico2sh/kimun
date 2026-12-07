//! Footnotes: a marker `[^label]` in the text and a definition
//! `[^label]: text` on its own line (see `CONTEXT.md`, **Footnote**).
//!
//! One syntax serves every caller. The line scanners
//! ([`footnote_marker_spans`], [`footnote_definition_span`]) read a single
//! line, so the editor parser can run them on the slice it re-parses. The
//! whole-note model ([`Footnotes`]) runs the same scanners over a note, drops
//! what sits in the front matter or in code, and pairs each marker with its
//! definition by [`footnote_label_key`].

use std::collections::BTreeSet;
use std::ops::Range;

use super::content_extractor::{code_char_ranges, frontmatter_end_byte};

/// The key that pairs a marker with its definition, as CommonMark matches
/// labels: trimmed, each whitespace run collapsed to one space, lowercase.
///
/// ```
/// use kimun_core::note::scan::footnote_label_key;
/// assert_eq!(footnote_label_key("  Woz \t Mem "), "woz mem");
/// ```
pub fn footnote_label_key(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// A marker or a definition start on one line, in char columns.
///
/// For a marker, `start..end` covers `[^label]`. For a definition, it covers
/// `[^label]:`. `label` covers the label text only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FootnoteSpan {
    /// Char column of the opening `[`.
    pub start: usize,
    /// Char column just past the closing `]` (marker) or `:` (definition).
    pub end: usize,
    /// Char columns of the label text, without `[^` and `]`.
    pub label: Range<usize>,
    /// The label's [`footnote_label_key`].
    pub key: String,
}

/// Reads `[^label]` at char column `at` of `chars`: the column of the
/// closing `]`, or `None` when no valid label follows. A label is one or
/// more chars with no `[`, `]` or line break, and not all whitespace.
fn label_at(chars: &[char], at: usize) -> Option<usize> {
    if chars.get(at) != Some(&'[') || chars.get(at + 1) != Some(&'^') {
        return None;
    }
    let mut i = at + 2;
    while let Some(&c) = chars.get(i) {
        match c {
            ']' => {
                let label = &chars[at + 2..i];
                return (!label.is_empty() && label.iter().any(|c| !c.is_whitespace()))
                    .then_some(i);
            }
            '[' | '\n' | '\r' => return None,
            _ => i += 1,
        }
    }
    None
}

fn span(chars: &[char], start: usize, close: usize, end: usize) -> FootnoteSpan {
    let label: String = chars[start + 2..close].iter().collect();
    FootnoteSpan {
        start,
        end,
        label: start + 2..close,
        key: footnote_label_key(&label),
    }
}

/// The footnote markers of one line, left to right.
///
/// A marker is `[^label]`, not preceded by `\` or `!` and not followed by
/// `(`. So `![^x]` is not a marker. The definition start of a definition
/// line is not a marker.
///
/// ```
/// use kimun_core::note::scan::footnote_marker_spans;
/// let spans = footnote_marker_spans("see [^woz] and [^x](url)");
/// assert_eq!(spans.len(), 1);
/// assert_eq!((spans[0].start, spans[0].end), (4, 10));
/// ```
pub fn footnote_marker_spans(line: &str) -> Vec<FootnoteSpan> {
    let chars: Vec<char> = line.chars().collect();
    let definition_start = footnote_definition_span(line).map(|d| d.start);
    let mut spans = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let Some(close) = label_at(&chars, i) else {
            i += 1;
            continue;
        };
        let escaped = i > 0 && matches!(chars[i - 1], '\\' | '!');
        let link = chars.get(close + 1) == Some(&'(');
        if escaped || link || definition_start == Some(i) {
            i = close + 1;
            continue;
        }
        spans.push(span(&chars, i, close, close + 1));
        i = close + 1;
    }
    spans
}

/// The definition start of one line, `[^label]:` after at most 3 spaces of
/// indent, or `None` when the line is no definition. A definition in a block
/// quote or a list item, such as `> [^x]: y` or `- [^x]: y`, is not one.
///
/// ```
/// use kimun_core::note::scan::footnote_definition_span;
/// let def = footnote_definition_span("[^Woz]: Wozniak").unwrap();
/// assert_eq!((def.start, def.end, def.key.as_str()), (0, 7, "woz"));
/// assert!(footnote_definition_span("    [^woz]: code").is_none());
/// ```
pub fn footnote_definition_span(line: &str) -> Option<FootnoteSpan> {
    let chars: Vec<char> = line.chars().collect();
    let indent = chars.iter().take_while(|c| **c == ' ').count();
    if indent > 3 {
        return None;
    }
    let close = label_at(&chars, indent)?;
    (chars.get(close + 1) == Some(&':')).then(|| span(&chars, indent, close, close + 2))
}

/// A marker in a note: its line and its span on that line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FootnoteMarker {
    /// 0-based line in the note text, front matter included.
    pub line: usize,
    /// Where the marker sits on `line`.
    pub span: FootnoteSpan,
}

/// A definition in a note, with its continuation lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FootnoteDefinition {
    /// 0-based line of the definition start, front matter included.
    pub line: usize,
    /// Where `[^label]:` sits on `line`.
    pub span: FootnoteSpan,
    /// Char column on `line` where the definition text starts.
    pub text_col: usize,
    /// Line and char column where the definition text starts: `(line,
    /// text_col)`, or the first continuation line when the first line holds
    /// no text. A jump to the definition lands here.
    pub text_start: (usize, usize),
    /// From `line` through the last continuation line.
    pub lines: Range<usize>,
    /// The definition text, continuation indent removed, lines joined by
    /// `\n`.
    pub text: String,
}

/// The footnotes of a whole note: every marker and every definition outside
/// the front matter and code, in document order.
///
/// Code zones come from a CommonMark parse without footnotes. So a later
/// paragraph of a definition, indented after a blank line, is an indented
/// code block, and a marker in it is not listed. The editor draws that line
/// as code too.
///
/// ```
/// use kimun_core::note::scan::Footnotes;
/// let f = Footnotes::of("see [^Woz]\n\n[^woz]: Wozniak, 1990");
/// assert_eq!(f.definition("woz").unwrap().text, "Wozniak, 1990");
/// assert_eq!(f.first_marker("woz").unwrap().line, 0);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Footnotes {
    markers: Vec<FootnoteMarker>,
    definitions: Vec<FootnoteDefinition>,
}

/// A continuation line: indented by 4 or more spaces or by a tab. Returns
/// the line with that indent removed.
fn continuation(line: &str) -> Option<&str> {
    line.strip_prefix('\t')
        .or_else(|| line.strip_prefix("    "))
}

/// The byte offset of char column `col` in `line`.
fn byte_of(line: &str, col: usize) -> usize {
    line.char_indices().nth(col).map_or(line.len(), |(b, _)| b)
}

impl Footnotes {
    /// Reads the markers and definitions of `text`.
    pub fn of(text: &str) -> Self {
        let frontmatter_end = frontmatter_end_byte(text);
        let code = code_char_ranges(text);
        // A start byte inside `s..e` is in the zone. The bound is inclusive at
        // `s`, unlike `ExclusionZones::in_any`, because a span that starts on
        // the zone's first byte (the opening backtick) is in it.
        let excluded = |byte: usize| {
            byte < frontmatter_end || code.iter().any(|(s, e)| (*s..*e).contains(&byte))
        };

        // Lines split on `\n` with a trailing `\r` dropped, as
        // `frontmatter_lines` counts them, each with its start byte.
        let mut lines = Vec::new();
        let mut start = 0;
        for raw in text.split('\n') {
            lines.push((start, raw.strip_suffix('\r').unwrap_or(raw)));
            start += raw.len() + 1;
        }

        let mut markers = Vec::new();
        let mut definitions = Vec::new();
        for (n, (line_start, line)) in lines.iter().enumerate() {
            for span in footnote_marker_spans(line) {
                if !excluded(line_start + byte_of(line, span.start)) {
                    markers.push(FootnoteMarker { line: n, span });
                }
            }
            let Some(span) = footnote_definition_span(line) else {
                continue;
            };
            if excluded(line_start + byte_of(line, span.start)) {
                continue;
            }
            definitions.push(Self::definition_from(&lines, n, span));
        }
        Self {
            markers,
            definitions,
        }
    }

    fn definition_from(
        lines: &[(usize, &str)],
        n: usize,
        span: FootnoteSpan,
    ) -> FootnoteDefinition {
        let first = lines[n].1;
        let after: Vec<char> = first.chars().skip(span.end).collect();
        let skipped = after.iter().take_while(|c| c.is_whitespace()).count();
        let text_col = span.end + skipped;
        let mut text = vec![after[skipped..].iter().collect::<String>()];
        let mut text_start = (!text[0].is_empty()).then_some((n, text_col));

        // Continuation lines, with the blank lines before one of them.
        let mut last = n;
        let mut next = n + 1;
        while next < lines.len() {
            let blank_run = lines[next..]
                .iter()
                .take_while(|(_, l)| l.trim().is_empty())
                .count();
            let Some(body) = lines
                .get(next + blank_run)
                .and_then(|(_, l)| continuation(l))
            else {
                break;
            };
            text.extend(std::iter::repeat_n(String::new(), blank_run));
            text.push(body.to_string());
            last = next + blank_run;
            let indent = lines[last].1.chars().count() - body.chars().count();
            text_start.get_or_insert((last, indent));
            next = last + 1;
        }
        FootnoteDefinition {
            line: n,
            span,
            text_col,
            text_start: text_start.unwrap_or((n, text_col)),
            lines: n..last + 1,
            // A definition that starts on the next line has no first-line
            // text: drop the empty rows before the first text.
            text: text.join("\n").trim_start_matches('\n').to_string(),
        }
    }

    /// Every marker, in document order.
    pub fn markers(&self) -> &[FootnoteMarker] {
        &self.markers
    }

    /// Every definition, in document order, repeated labels included.
    pub fn definitions(&self) -> &[FootnoteDefinition] {
        &self.definitions
    }

    /// The definition that counts for `key`: the first one with that key.
    pub fn definition(&self, key: &str) -> Option<&FootnoteDefinition> {
        let key = footnote_label_key(key);
        self.definitions.iter().find(|d| d.span.key == key)
    }

    /// The first marker with `key` in the note.
    pub fn first_marker(&self, key: &str) -> Option<&FootnoteMarker> {
        let key = footnote_label_key(key);
        self.markers.iter().find(|m| m.span.key == key)
    }

    /// The marker that covers char column `col` of `line`.
    pub fn marker_at(&self, line: usize, col: usize) -> Option<&FootnoteMarker> {
        self.markers
            .iter()
            .find(|m| m.line == line && (m.span.start..m.span.end).contains(&col))
    }

    /// The definition whose `[^label]:` covers char column `col` of `line`.
    pub fn definition_at(&self, line: usize, col: usize) -> Option<&FootnoteDefinition> {
        self.definitions
            .iter()
            .find(|d| d.line == line && (d.span.start..d.span.end).contains(&col))
    }

    /// The keys that have a definition.
    pub fn defined_keys(&self) -> BTreeSet<String> {
        self.definitions
            .iter()
            .map(|d| d.span.key.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_key_folds_case_and_spaces() {
        assert_eq!(footnote_label_key("  Woz \t Mem "), "woz mem");
    }

    #[test]
    fn marker_spans_hide_nothing_but_find_the_label() {
        let spans = footnote_marker_spans("see [^wozniak-supermemo] for more");
        assert_eq!(spans.len(), 1);
        assert_eq!((spans[0].start, spans[0].end), (4, 24));
        assert_eq!(spans[0].label, 6..23);
        assert_eq!(spans[0].key, "wozniak-supermemo");
    }

    #[test]
    fn half_typed_and_link_shapes_are_not_markers() {
        for line in [
            "[^",
            "a [^wo",
            "a [^]",
            "a [^ ]",
            "a [^x](https://e.org)",
            "a \\[^x]",
            "a ![^x]",
        ] {
            assert!(footnote_marker_spans(line).is_empty(), "{line:?}");
        }
    }

    #[test]
    fn a_definition_start_is_not_a_marker() {
        assert!(footnote_marker_spans("[^woz]: Wozniak").is_empty());
        let def = footnote_definition_span("   [^Woz]: Wozniak").unwrap();
        assert_eq!((def.start, def.end), (3, 10));
        assert_eq!(def.key, "woz");
        assert!(footnote_definition_span("    [^woz]: indented code").is_none());
    }

    #[test]
    fn a_definition_can_hold_markers() {
        let spans = footnote_marker_spans("[^a]: see [^b]");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].key, "b");
    }

    #[test]
    fn the_model_pairs_markers_with_the_first_definition() {
        let text = "a [^Woz  Mem] b [^nope]\n\n[^woz mem]: Wozniak\n    more text\n\n    and more\nplain\n\n[^woz mem]: second\n";
        let f = Footnotes::of(text);
        assert_eq!(f.markers().len(), 2);
        let def = f.definition("woz mem").unwrap();
        assert_eq!(def.line, 2);
        assert_eq!(def.lines, 2..6);
        assert_eq!(def.text, "Wozniak\nmore text\n\nand more");
        assert_eq!(def.text_col, 12);
        assert_eq!(def.text_start, (2, 12));
        assert!(f.definition("nope").is_none());
        assert_eq!(
            f.defined_keys().into_iter().collect::<Vec<_>>(),
            ["woz mem"]
        );
        assert_eq!(f.first_marker("woz mem").unwrap().line, 0);
        assert_eq!(f.marker_at(0, 5).unwrap().span.key, "woz mem");
        assert!(f.definition_at(2, 3).is_some());
    }

    #[test]
    fn code_and_front_matter_hold_no_footnotes() {
        let text =
            "---\nnote: [^fm]\n---\n`[^code]` x\n\n```\n[^fence]: x\n```\n\n    [^indented]\n";
        let f = Footnotes::of(text);
        assert!(f.markers().is_empty());
        assert!(f.definitions().is_empty());
    }

    #[test]
    fn crlf_lines_count_like_lf() {
        let f = Footnotes::of("a [^x]\r\n\r\n[^x]: def\r\n");
        assert_eq!(f.definition("x").unwrap().line, 2);
        assert_eq!(f.definition("x").unwrap().text, "def");
    }

    #[test]
    fn a_definition_with_no_text_has_an_empty_text() {
        let f = Footnotes::of("[^x]:");
        let def = f.definition("x").unwrap();
        assert_eq!((def.text_col, def.text.as_str()), (5, ""));
        assert_eq!(def.text_start, (0, 5));
    }

    #[test]
    fn continuation_keeps_its_deeper_indent() {
        let f = Footnotes::of(
            "[^x]: list
    - a
        - b",
        );
        assert_eq!(
            f.definition("x").unwrap().text,
            "list
- a
    - b"
        );
    }

    #[test]
    fn a_definition_that_starts_on_the_next_line_has_no_blank_first_row() {
        let f = Footnotes::of(
            "[^x]:
    cont",
        );
        assert_eq!(f.definition("x").unwrap().text, "cont");
        assert_eq!(f.definition("x").unwrap().text_col, 5);
        assert_eq!(f.definition("x").unwrap().text_start, (1, 4));
    }

    #[test]
    fn a_marker_in_a_later_definition_paragraph_is_code() {
        let f = Footnotes::of("[^a]: x\n\n    see [^b]");
        assert!(f.markers().is_empty());
        assert_eq!(f.definition("a").unwrap().text, "x\n\nsee [^b]");
    }

    #[test]
    fn a_definition_in_a_quote_or_list_is_not_one() {
        assert!(footnote_definition_span("> [^x]: y").is_none());
        assert!(footnote_definition_span("- [^x]: y").is_none());
    }

    #[test]
    fn a_tab_indent_continues_a_definition() {
        let f = Footnotes::of("[^x]: one\n\ttwo\nthree");
        let def = f.definition("x").unwrap();
        assert_eq!(def.lines, 0..2);
        assert_eq!(def.text, "one\ntwo");
    }
}
