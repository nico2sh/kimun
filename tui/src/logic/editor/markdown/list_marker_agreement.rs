//! The editor parse reads a list item's marker like the core rule (ADR
//! 0085). The case table holds the markers and gaps that pulldown-cmark
//! reports; each marker row must end its sigil where the gap ends.

use super::{ParsedBuffer, ParsedLine};

const CASES: &[(&str, &[(&str, &str)])] = include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../core/tests/fixtures/list_marker_cases.rs"
));

/// The char column where the marker and its gap end on `line`, if the line
/// starts with `marker` and `gap` after an indent or a quote prefix.
fn sigil_end(line: &str, marker: &str, gap: &str) -> Option<usize> {
    let prefix = line.len() - line.trim_start_matches([' ', '\t', '>']).len();
    let rest = line[prefix..].strip_prefix(marker)?.strip_prefix(gap)?;
    // An empty gap means the marker ends the line.
    if gap.is_empty() && !rest.trim_end_matches('\r').is_empty() {
        return None;
    }
    Some(line[..line.len() - rest.len()].chars().count())
}

fn lines_of(text: &str) -> Vec<String> {
    text.split('\n').map(str::to_string).collect()
}

#[test]
fn the_sigil_ends_where_the_core_gap_ends() {
    let mut mismatches = Vec::new();
    for (text, items) in CASES {
        let lines = lines_of(text);
        let parsed = ParsedBuffer::parse_lines(&lines);
        let mut next = 0;
        for (row, line) in lines.iter().enumerate() {
            let want = items
                .get(next)
                .and_then(|(marker, gap)| sigil_end(line, marker, gap));
            if want.is_some() {
                next += 1;
            }
            let got = parsed.lines[row].list_sigil_end();
            if got != want {
                mismatches.push(format!("  {text:?} row {row}: want {want:?}, got {got:?}"));
            }
        }
        if next != items.len() {
            mismatches.push(format!(
                "  {text:?}: matched {next} of {} items",
                items.len()
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "the editor parse reads markers unlike the core rule:\n{}",
        mismatches.join("\n")
    );
}

fn sigil_ends(text: &str) -> Vec<Option<usize>> {
    let parsed = ParsedBuffer::parse_lines(&lines_of(text));
    parsed.lines.iter().map(|l| l.list_sigil_end()).collect()
}

#[test]
fn a_paren_number_gets_a_sigil_end() {
    assert_eq!(sigil_ends("1) a"), [Some(3)]);
}

#[test]
fn a_tab_gap_gets_a_sigil_end() {
    assert_eq!(sigil_ends("-\ta"), [Some(2)]);
    assert_eq!(sigil_ends("1.\ta"), [Some(3)]);
}

#[test]
fn a_wide_gap_ends_at_the_content_column() {
    assert_eq!(sigil_ends("-   a"), [Some(4)]);
}

#[test]
fn an_indented_line_alone_gets_its_synthetic_parent() {
    // Alone, `  1) a` would be an indented code line.
    assert_eq!(ParsedLine::parse("  1) a").list_sigil_end(), Some(5));
    assert_eq!(ParsedLine::parse("\t-\ta").list_sigil_end(), Some(3));
}

#[test]
fn a_bare_marker_gets_a_sigil_end() {
    // An empty item has an empty gap: the sigil ends right after the marker.
    assert_eq!(sigil_ends("-"), [Some(1)]);
    assert_eq!(sigil_ends("-\n- b"), [Some(1), Some(2)]);
}
