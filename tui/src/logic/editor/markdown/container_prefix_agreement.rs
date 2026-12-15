//! The task toggle reads a task row like the core container prefix rule
//! (ADR 0086). The shared case table gives each line's containers and
//! content start; a task row ends in an item and has `[ ]`, `[x]` or `[X]`
//! at the content start.

use crate::logic::editor::markdown::task_marker_cols;

/// (line, standalone, containers as ('q' | 'i', byte), content start).
type Case = (&'static str, bool, &'static [(char, usize)], usize);

const CASES: &[Case] = include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../core/tests/fixtures/container_prefix_cases.rs"
));

/// The box columns the table says `line` has, if it is a task row.
fn expected(
    line: &str,
    containers: &[(char, usize)],
    start: usize,
) -> Option<std::ops::Range<usize>> {
    if containers.last().map(|c| c.0) != Some('i') {
        return None;
    }
    // A bare marker has an empty gap: nothing blank before the content.
    if !line[..start].ends_with([' ', '\t']) {
        return None;
    }
    let rest = line.get(start..)?;
    let boxed = ["[ ]", "[x]", "[X]"].iter().any(|b| rest.starts_with(b));
    let ends = rest
        .get(3..)
        .is_none_or(|t| t.chars().next().is_none_or(|c| c.is_whitespace()));
    if !boxed || !ends {
        return None;
    }
    let col = line[..start].chars().count();
    Some(col..col + 3)
}

#[test]
fn the_task_box_starts_at_the_core_content_start() {
    let mut mismatches = Vec::new();
    for (line, _, containers, start) in CASES {
        // The line as it is, and the line with a box at its content start
        // when the content start is the line end.
        let mut lines = vec![line.to_string()];
        if *start == line.len() && line.ends_with([' ', '\t']) {
            lines.push(format!("{line}[x] t"));
            lines.push(format!("{line}[ ]"));
        }
        for text in lines {
            let want = expected(&text, containers, *start);
            let got = task_marker_cols(&text);
            if got != want {
                mismatches.push(format!("  {text:?}: want {want:?}, got {got:?}"));
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "the task toggle reads rows unlike the core rule:\n{}",
        mismatches.join("\n")
    );
}

#[test]
fn a_nested_task_with_a_four_space_indent_has_a_box() {
    assert_eq!(task_marker_cols("    - [ ] child"), Some(6..9));
}

// No-change guard: the old `task_marker_cols` gave the same result here.
#[test]
fn a_task_after_a_tab_quote_keeps_its_box() {
    assert_eq!(task_marker_cols(">\t- [ ] a"), Some(4..7));
}

#[test]
fn a_quoted_task_with_a_tab_gap_off_a_tab_stop_has_no_box() {
    use kimun_core::toolkit::toggle_task;

    // The gap counts from the line start: 5 columns, so it is 1 and the
    // tab is content. The old click target here toggled nothing.
    let line = "> - \t[ ] a";
    assert_eq!(task_marker_cols(line), None);
    assert_eq!(toggle_task(line, 0, line), None);
}

#[test]
fn a_bare_marker_has_no_box() {
    assert_eq!(task_marker_cols("-"), None);
}

/// The chars the table says a quoted list item hides off the caret row:
/// the end of the last quote before the first item, or 0 when an item
/// comes first. A quote range is the `>` and at most one space or tab.
fn expected_quote_hidden_end(line: &str, containers: &[(char, usize)]) -> usize {
    let end = containers
        .iter()
        .take_while(|c| c.0 == 'q')
        .last()
        .map_or(0, |&(_, q)| {
            q + 1 + usize::from(line[q + 1..].starts_with([' ', '\t']))
        });
    line[..end].chars().count()
}

/// The table rows that hold a quote and an item but that the parse,
/// reading the line alone, does not give both a quote depth and a list
/// sigil. The cell plan hides nothing on them.
const GUARD_ROWS: &[&str] = &[">     - b"];

#[test]
fn a_quoted_item_hides_only_the_quotes_before_its_first_item() {
    use crate::logic::editor::markdown::cell_plan::RowPlan;
    use crate::logic::editor::markdown::{ParsedBuffer, RowFacts};

    let mut mismatches = Vec::new();
    let mut guarded = Vec::new();
    for (line, _, containers, _) in CASES {
        let kinds: Vec<char> = containers.iter().map(|c| c.0).collect();
        if !(kinds.contains(&'q') && kinds.contains(&'i')) {
            continue;
        }
        let parsed = ParsedBuffer::parse_lines(&[line.to_string()]).lines;
        let row = &parsed[0];
        let want = if row.blockquote_depth().is_none() || row.list_sigil_end().is_none() {
            guarded.push(*line);
            0
        } else {
            expected_quote_hidden_end(line, containers)
        };
        let got = RowPlan::new(line, RowFacts::unstamped(row), None, false).quote_hidden_end();
        if got != want {
            mismatches.push(format!("  {line:?}: want {want}, got {got}"));
        }
    }
    assert!(
        mismatches.is_empty(),
        "the cell plan hides a quote prefix unlike the core rule:\n{}",
        mismatches.join("\n")
    );
    assert_eq!(guarded, GUARD_ROWS);
}

#[test]
fn an_indented_item_that_holds_a_quote_hides_nothing() {
    use crate::logic::editor::markdown::cell_plan::RowPlan;
    use crate::logic::editor::markdown::{ParsedBuffer, RowFacts};

    let text = ["- x".to_string(), "  - > a".to_string()];
    let parsed = ParsedBuffer::parse_lines(&text).lines;
    let plan = RowPlan::new(&text[1], RowFacts::unstamped(&parsed[1]), None, false);
    assert_eq!(plan.quote_hidden_end(), 0);
}

/// The depth the editor parse gives a row: the quote containers before the
/// first item. The old count read the run of `>`, spaces and tabs.
#[test]
fn the_quote_depth_counts_the_quotes_before_the_first_item() {
    use super::parsed_buffer::quote_depth;

    let mut mismatches = Vec::new();
    for (line, _, containers, _) in CASES {
        let want = containers.iter().take_while(|c| c.0 == 'q').count() as u8;
        let got = quote_depth(line);
        if got != want {
            mismatches.push(format!("  {line:?}: want {want}, got {got}"));
        }
    }
    assert!(
        mismatches.is_empty(),
        "the quote depth differs from the core rule:\n{}",
        mismatches.join("\n")
    );
}

#[test]
fn the_task_toggle_flips_the_box_the_task_cols_report() {
    use kimun_core::toolkit::toggle_task;

    // (note, line index of the task line)
    let notes: &[(&str, usize)] = &[
        ("- [ ] a", 0),
        ("> - [ ] a", 0),
        (">\t- [ ] a", 0),
        ("- parent\n    - [ ] child", 1),
        ("> - > 1. [x] a", 0),
    ];
    for (note, row) in notes {
        let line = note.lines().nth(*row).unwrap();
        let cols = task_marker_cols(line).unwrap_or_else(|| panic!("no box in {line:?}"));
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        let byte_of = |col: usize| chars.get(col).map_or(line.len(), |c| c.0);
        let (open, close) = (byte_of(cols.start), byte_of(cols.end));
        let flipped =
            toggle_task(note, *row, line).unwrap_or_else(|| panic!("core does not flip {line:?}"));
        let line_start = note.lines().take(*row).map(|l| l.len() + 1).sum::<usize>();
        let at = line_start + open;
        let mut want = note.to_string();
        let state = &note[at + 1..at + 2];
        want.replace_range(at + 1..at + 2, if state == " " { "x" } else { " " });
        assert_eq!(
            flipped, want,
            "toggle of {line:?}, box bytes {open}..{close}"
        );
    }
}
