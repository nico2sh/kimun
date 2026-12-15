//! Footnotes: a marker `[^label]` in the text and a definition
//! `[^label]: text` on its own line (see `CONTEXT.md`, **Footnote**).
//!
//! One syntax serves every caller. The line scanners
//! ([`footnote_marker_spans`], [`footnote_definition_span`]) read a single
//! line, so the editor parser can run them on the slice it re-parses. The
//! whole-note model ([`Footnotes`]) is built from the spans the editor parse
//! tagged ([`Footnotes::from_spans`]): the parse decides what is code. It
//! pairs each marker with its definition by [`footnote_label_key`].

#[cfg(any(test, feature = "toolkit"))]
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// The key that pairs a marker with its definition, as CommonMark matches
/// labels: trimmed, each whitespace run collapsed to one space, lowercase.
///
/// ```
/// # #[cfg(feature = "toolkit")] {
/// use kimun_core::toolkit::scan::footnote_label_key;
/// assert_eq!(footnote_label_key("  Woz \t Mem "), "woz mem");
/// # }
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
/// # #[cfg(feature = "toolkit")] {
/// use kimun_core::toolkit::scan::footnote_marker_spans;
/// let spans = footnote_marker_spans("see [^woz] and [^x](url)");
/// assert_eq!(spans.len(), 1);
/// assert_eq!((spans[0].start, spans[0].end), (4, 10));
/// # }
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
/// # #[cfg(feature = "toolkit")] {
/// use kimun_core::toolkit::scan::footnote_definition_span;
/// let def = footnote_definition_span("[^Woz]: Wozniak").unwrap();
/// assert_eq!((def.start, def.end, def.key.as_str()), (0, 7, "woz"));
/// assert!(footnote_definition_span("    [^woz]: code").is_none());
/// # }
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
#[cfg(any(test, feature = "toolkit"))]
pub struct FootnoteMarker {
    /// 0-based line in the note text, front matter included.
    pub line: usize,
    /// Where the marker sits on `line`.
    pub span: FootnoteSpan,
}

/// A definition in a note, with its continuation lines.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(any(test, feature = "toolkit"))]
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

/// The footnotes of a whole note: every marker and every definition that
/// the caller found, in document order. The editor parse finds them, so a
/// marker in code or in the front matter is never one (see
/// [`Footnotes::from_spans`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg(any(test, feature = "toolkit"))]
pub struct Footnotes {
    markers: Vec<FootnoteMarker>,
    definitions: Vec<FootnoteDefinition>,
    /// The defined keys and the numbers, made once by the builder.
    index: FootnoteIndex,
}

/// A continuation line: indented by 4 or more spaces or by a tab. Returns
/// the line with that indent removed.
#[cfg(any(test, feature = "toolkit"))]
fn continuation(line: &str) -> Option<&str> {
    line.strip_prefix('\t')
        .or_else(|| line.strip_prefix("    "))
}

#[cfg(any(test, feature = "toolkit"))]
impl Footnotes {
    /// The model of a note from the footnote spans that a parse found:
    /// each item is a line number, a span on that line, and whether the
    /// span is a definition, in document order. `line` gives the text of a
    /// line, for the continuation lines of a definition. It must return
    /// `None` past the end: a blank `Some` there keeps the continuation
    /// scan going forever.
    ///
    /// The builder tests no code or front matter: the caller passes only
    /// the spans that count.
    ///
    /// ```
    /// use kimun_core::toolkit::scan::{Footnotes, footnote_definition_span, footnote_marker_spans};
    /// let lines = ["see [^Woz]", "", "[^woz]: Wozniak"];
    /// let mut spans = Vec::new();
    /// for (n, line) in lines.iter().enumerate() {
    ///     spans.extend(footnote_marker_spans(line).into_iter().map(|s| (n, s, false)));
    ///     spans.extend(footnote_definition_span(line).map(|s| (n, s, true)));
    /// }
    /// let f = Footnotes::from_spans(spans, |n| lines.get(n).map(|l| l.to_string()));
    /// assert_eq!(f.definition("woz").unwrap().text, "Wozniak");
    /// assert_eq!(f.number("woz"), Some(1));
    /// ```
    pub fn from_spans(
        spans: impl IntoIterator<Item = (usize, FootnoteSpan, bool)>,
        line: impl Fn(usize) -> Option<String>,
    ) -> Self {
        let mut markers = Vec::new();
        let mut definitions = Vec::new();
        for (n, span, definition) in spans {
            if definition {
                definitions.push(Self::definition_from(&line, n, span));
            } else {
                markers.push(FootnoteMarker { line: n, span });
            }
        }
        let index = FootnoteIndex::from_labels(
            markers
                .iter()
                .map(|m| (m.span.key.clone(), true))
                .chain(definitions.iter().map(|d| (d.span.key.clone(), false))),
        );
        Self {
            markers,
            definitions,
            index,
        }
    }

    fn definition_from(
        line: &impl Fn(usize) -> Option<String>,
        n: usize,
        span: FootnoteSpan,
    ) -> FootnoteDefinition {
        let first = line(n).unwrap_or_default();
        let after: Vec<char> = first.chars().skip(span.end).collect();
        let skipped = after.iter().take_while(|c| c.is_whitespace()).count();
        let text_col = span.end + skipped;
        let mut text = vec![after[skipped..].iter().collect::<String>()];
        let mut text_start = (!text[0].is_empty()).then_some((n, text_col));

        // Continuation lines, with the blank lines before one of them.
        let mut last = n;
        let mut next = n + 1;
        loop {
            let mut blank_run = 0;
            let candidate = loop {
                match line(next + blank_run) {
                    Some(l) if l.trim().is_empty() => blank_run += 1,
                    other => break other,
                }
            };
            let Some(candidate) = candidate else {
                break;
            };
            let Some(body) = continuation(&candidate) else {
                break;
            };
            text.extend(std::iter::repeat_n(String::new(), blank_run));
            text.push(body.to_string());
            last = next + blank_run;
            let indent = candidate.chars().count() - body.chars().count();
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
    #[cfg(feature = "toolkit")]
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

    /// The defined keys and the number of each marker key: the keys are
    /// numbered from 1 in the order of their first marker. A definition
    /// never makes a number. See [`FootnoteIndex::from_labels`].
    pub fn index(&self) -> &FootnoteIndex {
        &self.index
    }

    /// The number of `key`, keyed with [`footnote_label_key`] first.
    /// `None` when no marker uses it.
    pub fn number(&self, key: &str) -> Option<usize> {
        self.index.numbers.get(&footnote_label_key(key)).copied()
    }

    /// Whether a definition has `key`, keyed with [`footnote_label_key`]
    /// first.
    pub fn is_defined(&self, key: &str) -> bool {
        self.index.defined.contains(&footnote_label_key(key))
    }
}

/// What a note says about its footnote labels, by label key (see
/// [`footnote_label_key`]): the keys that have a definition, and the number
/// of each key that a marker uses, from 1, in the order of first use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg(any(test, feature = "toolkit"))]
pub struct FootnoteIndex {
    pub defined: BTreeSet<String>,
    pub numbers: BTreeMap<String, usize>,
}

#[cfg(any(test, feature = "toolkit"))]
impl FootnoteIndex {
    /// The index of `labels`: label keys in document order, each with
    /// whether it is a marker (else a definition). A definition adds its
    /// key to `defined`. A marker key that is new takes the next number,
    /// from 1. Every caller numbers through here, so the rule lives once.
    ///
    /// ```
    /// use kimun_core::toolkit::scan::FootnoteIndex;
    /// let labels = [("b", true), ("a", false), ("a", true), ("b", true)];
    /// let index = FootnoteIndex::from_labels(labels.map(|(k, m)| (k.to_string(), m)));
    /// assert_eq!(index.numbers["b"], 1);
    /// assert_eq!(index.numbers["a"], 2);
    /// assert!(index.defined.contains("a"));
    /// ```
    pub fn from_labels(labels: impl IntoIterator<Item = (String, bool)>) -> Self {
        let mut index = Self::default();
        for (key, marker) in labels {
            if marker {
                let next = index.numbers.len() + 1;
                index.numbers.entry(key).or_insert(next);
            } else {
                index.defined.insert(key);
            }
        }
        index
    }
}

/// Test helpers: a model over every span of a text, as a caller that
/// finds no code would build it.
#[cfg(test)]
mod build_support {
    use super::*;

    /// The spans of `text` as a parse finds them, no zone test, with a
    /// line reader over `text`.
    pub(super) fn spans_of(text: &str) -> (Vec<(usize, FootnoteSpan, bool)>, Vec<String>) {
        let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        let mut spans = Vec::new();
        for (n, line) in lines.iter().enumerate() {
            for span in footnote_marker_spans(line) {
                spans.push((n, span, false));
            }
            if let Some(span) = footnote_definition_span(line) {
                spans.push((n, span, true));
            }
        }
        (spans, lines)
    }

    pub(super) fn build(text: &str) -> Footnotes {
        let (spans, lines) = spans_of(text);
        Footnotes::from_spans(spans, |n| lines.get(n).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::build_support::build;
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
        let f = build(text);
        assert_eq!(f.markers().len(), 2);
        let def = f.definition("woz mem").unwrap();
        assert_eq!(def.line, 2);
        assert_eq!(def.lines, 2..6);
        assert_eq!(def.text, "Wozniak\nmore text\n\nand more");
        assert_eq!(def.text_col, 12);
        assert_eq!(def.text_start, (2, 12));
        assert!(f.definition("nope").is_none());
        assert_eq!(f.index().defined.iter().collect::<Vec<_>>(), ["woz mem"]);
        assert_eq!(f.first_marker("woz mem").unwrap().line, 0);
        assert_eq!(f.marker_at(0, 5).unwrap().span.key, "woz mem");
        assert!(f.definition_at(2, 3).is_some());
    }

    #[test]
    fn a_definition_with_no_text_has_an_empty_text() {
        let f = build("[^x]:");
        let def = f.definition("x").unwrap();
        assert_eq!((def.text_col, def.text.as_str()), (5, ""));
        assert_eq!(def.text_start, (0, 5));
    }

    #[test]
    fn continuation_keeps_its_deeper_indent() {
        let f = build(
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
        let f = build(
            "[^x]:
    cont",
        );
        assert_eq!(f.definition("x").unwrap().text, "cont");
        assert_eq!(f.definition("x").unwrap().text_col, 5);
        assert_eq!(f.definition("x").unwrap().text_start, (1, 4));
    }

    #[test]
    fn a_definition_in_a_quote_or_list_is_not_one() {
        assert!(footnote_definition_span("> [^x]: y").is_none());
        assert!(footnote_definition_span("- [^x]: y").is_none());
    }

    #[test]
    fn a_tab_indent_continues_a_definition() {
        let f = build("[^x]: one\n\ttwo\nthree");
        let def = f.definition("x").unwrap();
        assert_eq!(def.lines, 0..2);
        assert_eq!(def.text, "one\ntwo");
    }
}

#[cfg(test)]
mod number_tests {
    use super::build_support::build;

    #[test]
    fn numbers_follow_the_first_marker_of_each_label() {
        let f = build("b [^b] a [^a] b [^B]\n\n[^a]: x\n[^b]: y");
        let index = f.index();
        assert_eq!(index.numbers.get("b"), Some(&1));
        assert_eq!(index.numbers.get("a"), Some(&2));
        assert_eq!(index.numbers.len(), 2);
        assert_eq!(index.defined.iter().collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn a_broken_marker_gets_a_number() {
        let index = build("x [^gone]").index().clone();
        assert_eq!(index.numbers.get("gone"), Some(&1));
        assert!(index.defined.is_empty());
    }

    #[test]
    fn a_definition_with_no_marker_has_no_number() {
        assert_eq!(build("[^x]: alone").number("x"), None);
    }

    #[test]
    fn number_matches_any_case_and_spacing() {
        let f = build("see [^Woz  Mem]");
        assert_eq!(f.number("woz mem"), Some(1));
        assert_eq!(f.number("WOZ MEM"), Some(1));
    }
}

#[cfg(test)]
mod from_spans_tests {
    use super::build_support::build;

    #[test]
    fn from_spans_pairs_markers_and_definitions() {
        let f = build("x [^a]\ny [^A]\n\n[^a]: first\n    second");
        let def = f.definition("a").unwrap();
        assert_eq!(def.text, "first\nsecond");
        assert_eq!(def.text_start, (3, 6));
        assert_eq!(def.lines, 3..5);
        assert_eq!(f.first_marker("a").unwrap().line, 0);
        assert_eq!(f.markers().len(), 2);
    }

    #[test]
    fn from_spans_numbers_in_document_order() {
        let f = build("[^b] [^a] [^b]");
        assert_eq!(f.number("b"), Some(1));
        assert_eq!(f.number("a"), Some(2));
    }

    #[test]
    fn from_spans_skips_nothing_it_is_given() {
        // The builder takes what the caller passes, also a marker in a
        // fence: the caller decides.
        let f = build("```\n[^x]\n```\n\n[^x]: d");
        assert_eq!(f.markers().len(), 1);
        assert!(f.is_defined("x"));
    }

    #[test]
    fn number_and_is_defined_read_the_stored_index() {
        let f = build("[^b] [^a]\n\n[^a]: x\n[^c]: y");
        assert_eq!(f.number("a"), f.index().numbers.get("a").copied());
        assert_eq!(f.number("c"), None);
        assert!(f.is_defined("A"));
        assert!(f.is_defined("c"));
        assert!(!f.is_defined("b"));
        assert_eq!(f.index().defined.len(), 2);
    }
}
