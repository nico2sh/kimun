//! The one rule that reads a list item's marker (ADR 0085).
//!
//! A marker has an indent, a bullet or a number, and a gap before the text.
//! pulldown-cmark is the reference for what counts as a marker. The
//! functions take byte offsets of the text that the caller passes.

use std::ops::Range;

/// What starts a list item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkerKind {
    /// `-`, `*` or `+`.
    Bullet(char),
    /// 1 to 9 digits and `.` or `)`.
    Number { delimiter: char },
}

/// The marker of one list item. Byte ranges in the text that the caller
/// passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListMarker {
    /// The spaces and tabs before the marker on its line. Empty inside a
    /// quote, where `>` comes before the marker. From `container_prefix`, it
    /// runs from the end of the previous container to the marker.
    pub indent: Range<usize>,
    /// The bullet, or the digits and the delimiter.
    pub marker: Range<usize>,
    /// The spaces and tabs from the marker to the content column (ADR 0085,
    /// decision 3). Never holds `\r` or `\n`.
    pub gap: Range<usize>,
    pub kind: MarkerKind,
}

/// The marker of the item that pulldown-cmark reports at `item`. The range
/// can start inside the indent, at the line break before the item, or at
/// the `>` of a quote when a tab follows it.
pub fn item_list_marker(text: &str, item: Range<usize>) -> Option<ListMarker> {
    let bytes = text.as_bytes();
    let mut at = item.start;
    while at < item.end && matches!(bytes[at], b' ' | b'\t' | b'\r' | b'\n' | b'>') {
        at += 1;
    }
    marker_at(text, at)
}

/// The marker at the start of `line`, after its indent. `line` holds no
/// `\n`. `None` if the line does not start with a marker.
#[cfg(any(test, feature = "toolkit"))]
pub fn line_list_marker(line: &str) -> Option<ListMarker> {
    let at = line
        .bytes()
        .position(|b| !matches!(b, b' ' | b'\t'))
        .unwrap_or(line.len());
    marker_at(line, at)
}

/// The marker that starts at byte `at` of `text`. The columns count from
/// the start of the line that holds `at`.
fn marker_at(text: &str, at: usize) -> Option<ListMarker> {
    marker_with_indent(text, at, None)
}

/// The marker at byte `at` of `text`, with its indent starting at byte
/// `indent_start` (`container_prefix` passes the end of the previous
/// container). With `None`, the indent is the run of spaces and tabs before
/// `at`, and it is empty after a quote. The columns count from the start of
/// the line that holds `at`.
pub(super) fn marker_with_indent(
    text: &str,
    at: usize,
    indent_start: Option<usize>,
) -> Option<ListMarker> {
    let bytes = text.as_bytes();
    let (len, kind) = match *bytes.get(at)? {
        b @ (b'-' | b'*' | b'+') => (1, MarkerKind::Bullet(b as char)),
        b'0'..=b'9' => {
            let digits = bytes[at..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            let delimiter = match bytes.get(at + digits) {
                Some(b'.') => '.',
                Some(b')') => ')',
                _ => return None,
            };
            if digits > 9 {
                return None;
            }
            (digits + 1, MarkerKind::Number { delimiter })
        }
        _ => return None,
    };
    let marker_end = at + len;
    // A space, a tab or the line end follows the marker.
    if !matches!(
        bytes.get(marker_end),
        None | Some(b' ' | b'\t' | b'\r' | b'\n')
    ) {
        return None;
    }

    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let before = &bytes[line_start..at];
    let indent_len = before
        .iter()
        .rev()
        .take_while(|b| matches!(b, b' ' | b'\t'))
        .count();
    // A quote prefix (`>`) comes before the marker: no indent then.
    let indent = match indent_start {
        Some(start) => start..at,
        None if indent_len == before.len() => line_start..at,
        None => at..at,
    };

    let gap_len = bytes[marker_end..]
        .iter()
        .take_while(|b| matches!(b, b' ' | b'\t'))
        .count();
    let after_gap = marker_end + gap_len;
    let item_is_empty = matches!(bytes.get(after_gap), None | Some(b'\r' | b'\n'));
    // From the start of the line, with tab stops of 4 columns.
    let mut col = text[line_start..marker_end].chars().fold(0, |col, c| {
        if c == '\t' {
            col + 4 - col % 4
        } else {
            col + 1
        }
    });
    let marker_col = col;
    for &b in &bytes[marker_end..after_gap] {
        col = if b == b'\t' {
            col + 4 - col % 4
        } else {
            col + 1
        };
    }
    // 5 columns or more: the rest is an indented code block, and the gap is
    // 1 column. An item with no content has a gap of 1 column too.
    let gap_end = if gap_len > 0 && (col - marker_col >= 5 || item_is_empty) {
        marker_end + 1
    } else {
        after_gap
    };

    Some(ListMarker {
        indent,
        marker: at..marker_end,
        gap: marker_end..gap_end,
        kind,
    })
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

    use super::*;
    use crate::note::walk;

    const CASES: &[(&str, &[(&str, &str)])] = include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/list_marker_cases.rs"
    ));

    fn option_sets() -> [Options; 2] {
        [
            Options::empty(),
            Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES,
        ]
    }

    /// An item that pulldown-cmark reports: its range, and the start of the
    /// next event inside it. `None` for an empty item. `code` is true when
    /// that event starts an indented code block.
    struct Found {
        range: Range<usize>,
        next_start: Option<usize>,
        code: bool,
    }

    fn items(body: &str, options: Options) -> Vec<Found> {
        let events: Vec<(Event, Range<usize>)> =
            Parser::new_ext(body, options).into_offset_iter().collect();
        let mut out = Vec::new();
        for (i, (event, range)) in events.iter().enumerate() {
            if !matches!(event, Event::Start(Tag::Item)) {
                continue;
            }
            let (next, code) = match events.get(i + 1) {
                Some((Event::End(TagEnd::Item), _)) | None => (None, false),
                Some((Event::Start(Tag::CodeBlock(_)), r)) => (Some(r.start), true),
                Some((_, r)) => (Some(r.start), false),
            };
            out.push(Found {
                range: range.clone(),
                next_start: next,
                code,
            });
        }
        out
    }

    /// The facts that hold for every item against pulldown-cmark. Returns
    /// the marker.
    fn check_against_pulldown(body: &str, found: &Found, ctx: &str) -> ListMarker {
        let m = item_list_marker(body, found.range.clone())
            .unwrap_or_else(|| panic!("{ctx}: no marker for item {:?}", found.range));
        if let Some(next) = found.next_start {
            if !found.code {
                assert_eq!(
                    m.gap.end, next,
                    "{ctx}: gap end vs next event for item {:?}",
                    found.range
                );
            }
        }
        assert!(!body[m.gap.clone()].contains(['\r', '\n']), "{ctx}");
        m
    }

    #[test]
    fn cases_agree_with_pulldown_cmark() {
        for (text, expected) in CASES {
            let (offset, _) = walk::body_start(text);
            let body = &text[offset..];
            for options in option_sets() {
                let found = items(body, options);
                assert_eq!(found.len(), expected.len(), "item count in {text:?}");
                for (f, (marker, gap)) in found.iter().zip(expected.iter()) {
                    let m = check_against_pulldown(body, f, &format!("{text:?}"));
                    assert_eq!(&body[m.marker.clone()], *marker, "marker in {text:?}");
                    assert_eq!(&body[m.gap.clone()], *gap, "gap in {text:?}");
                }
            }
        }
    }

    #[test]
    fn grid_agrees_with_pulldown_cmark() {
        let mut checked = 0;
        for quote in ["", "> "] {
            for child_indent in ["  ", "    ", "\t", "  \t"] {
                for marker in ["-", "*", "+", "1.", "1)"] {
                    for gap in [" ", "   ", "     ", "\t"] {
                        let text =
                            format!("{quote}{marker}{gap}p\n{quote}{child_indent}{marker}{gap}c\n");
                        for options in option_sets() {
                            let found = items(&text, options);
                            if found.len() != 2 {
                                continue;
                            }
                            for f in &found {
                                let m = check_against_pulldown(&text, f, &format!("{text:?}"));
                                assert_eq!(&text[m.marker.clone()], marker, "{text:?}");
                            }
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 100, "only {checked} combinations had two items");
    }

    #[test]
    fn line_rule() {
        let m = line_list_marker("  12) x").unwrap();
        assert_eq!(m.indent, 0..2);
        assert_eq!(m.marker, 2..5);
        assert_eq!(m.gap, 5..6);
        assert_eq!(m.kind, MarkerKind::Number { delimiter: ')' });
        assert!(line_list_marker("-x").is_none());
        assert!(line_list_marker("1234567890. x").is_none());
        assert!(line_list_marker("> - x").is_none());
        assert!(line_list_marker("text").is_none());
    }
}
