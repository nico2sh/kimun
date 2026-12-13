//! Flipping a task's checkbox in note text. See `CONTEXT.md`, **Facet view**,
//! and ADR-0062.

use pulldown_cmark::{Event, Options, Parser, Tag};

use super::{list_marker::item_list_marker, walk};

/// `text` with the checkbox of the task on source line `line` (0-based) flipped:
/// `[ ]` becomes `[x]`, and `[x]` or `[X]` becomes `[ ]`.
///
/// A task is a list item whose text starts with `[ ]`, `[x]` or `[X]`, then a
/// space, a tab or the line end. The items come from a parse without the
/// tasklist option, as in the editor (ADR 0087): that option moves the content
/// column of an item past its box, so it reads some nested items as code.
///
/// `seen` is the line as the caller saw it, compared without its leading
/// whitespace. A chunk drawn from a nested item has lost that indent. The
/// result is `None`, and nothing changes, when the line is not a task line of
/// the note, or when its text is not `seen`: the note changed since the
/// caller read it. A `- [ ]` line inside a code block is not a task.
pub fn toggle_task(text: &str, line: usize, seen: &str) -> Option<String> {
    let (offset, _) = walk::body_start(text);
    let body = &text[offset..];
    let parser = Parser::new_ext(body, Options::ENABLE_TABLES).into_offset_iter();
    for (event, range) in parser {
        if !matches!(event, Event::Start(Tag::Item)) {
            continue;
        }
        let Some(marker) = item_list_marker(body, range) else {
            continue;
        };
        // A bare marker has no gap and so no box.
        if marker.gap.is_empty() || !is_box(&body[marker.gap.end..]) {
            continue;
        }
        let at = offset + marker.gap.end;
        if text[..at].matches('\n').count() != line {
            continue;
        }
        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        // A CRLF note loads with its `\r`: it is not part of the line's text.
        let same = |a: &str, b: &str| {
            a.trim_start().trim_end_matches('\r') == b.trim_start().trim_end_matches('\r')
        };
        if !same(&text[line_start..line_end], seen) {
            return None;
        }
        // The marker's three bytes are `[`, the state, `]`.
        let state = text.get(at..at + 3)?;
        let flipped = match state {
            "[ ]" => "[x]",
            "[x]" | "[X]" => "[ ]",
            _ => return None,
        };
        let mut out = String::with_capacity(text.len());
        out.push_str(&text[..at]);
        out.push_str(flipped);
        out.push_str(&text[at + 3..]);
        return Some(out);
    }
    None
}

/// Whether `rest`, the text of a list item, starts with a box: `[ ]`, `[x]`
/// or `[X]`, then a space, a tab or the line end.
fn is_box(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    matches!(bytes.get(..3), Some(b"[ ]" | b"[x]" | b"[X]"))
        && matches!(bytes.get(3), None | Some(b' ' | b'\t' | b'\r' | b'\n'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_task_closes_and_a_closed_one_opens() {
        let text = "intro\n- [ ] one\n- [x] two\n";
        let closed = toggle_task(text, 1, "- [ ] one").unwrap();
        assert_eq!(closed, "intro\n- [x] one\n- [x] two\n");
        let opened = toggle_task(&closed, 2, "- [x] two").unwrap();
        assert_eq!(opened, "intro\n- [x] one\n- [ ] two\n");
        let upper = toggle_task("- [X] up\n", 0, "- [X] up").unwrap();
        assert_eq!(upper, "- [ ] up\n");
    }

    #[test]
    fn a_nested_task_matches_without_its_indent() {
        let text = "- a\n  - [ ] deep\n";
        let out = toggle_task(text, 1, "- [ ] deep").unwrap();
        assert_eq!(out, "- a\n  - [x] deep\n");
    }

    #[test]
    fn a_task_nested_under_an_empty_task_toggles() {
        // The editor reads the indented line as a nested task (ADR 0087).
        // pulldown-cmark's tasklist option reads it as indented code.
        let text = "- [ ]\n\n    - [ ] nested\n";
        let out = toggle_task(text, 2, "- [ ] nested").unwrap();
        assert_eq!(out, "- [ ]\n\n    - [x] nested\n");
    }

    #[test]
    fn an_empty_task_on_the_last_line_without_a_line_break_toggles() {
        // pulldown-cmark's tasklist option read it as text (ADR 0087).
        assert_eq!(toggle_task("a\n\n- [ ]", 2, "- [ ]").unwrap(), "a\n\n- [x]");
        assert_eq!(toggle_task("- [ ]", 0, "- [ ]").unwrap(), "- [x]");
    }

    #[test]
    fn a_box_that_is_not_right_after_a_marker_is_no_task() {
        for (text, line) in [
            ("para\n\n    - [ ] code\n", 2),
            ("```\n- [ ] fenced\n```\n", 1),
            ("para\n2. [ ] lazy\n", 1),
            ("- one [ ] two\n", 0),
            ("- [ ]x\n", 0),
            ("-     [ ] code in item\n", 0),
        ] {
            let seen = text.lines().nth(line).unwrap();
            assert_eq!(toggle_task(text, line, seen), None, "{text:?}");
        }
    }

    #[test]
    fn a_note_that_changed_is_left_alone() {
        let text = "- [ ] one\n";
        assert_eq!(toggle_task(text, 0, "- [ ] other"), None);
        assert_eq!(toggle_task(text, 1, "- [ ] one"), None);
        assert_eq!(toggle_task("- plain\n", 0, "- plain"), None);
    }

    #[test]
    fn a_task_look_alike_in_code_is_not_a_task() {
        let text = "```\n- [ ] code\n```\n";
        assert_eq!(toggle_task(text, 1, "- [ ] code"), None);
    }

    #[test]
    fn frontmatter_shifts_no_line_number() {
        let text = "---\ntitle: x\n---\n- [ ] one\n";
        let out = toggle_task(text, 3, "- [ ] one").unwrap();
        assert_eq!(out, "---\ntitle: x\n---\n- [x] one\n");
    }

    #[test]
    fn a_crlf_note_matches_a_line_seen_without_its_return() {
        let text = "intro\r\n- [ ] one\r\n";
        let out = toggle_task(text, 1, "- [ ] one").unwrap();
        assert_eq!(out, "intro\r\n- [x] one\r\n");
    }

    #[test]
    fn a_quoted_task_flips() {
        let text = "> - [ ] one\n";
        let out = toggle_task(text, 0, "> - [ ] one").unwrap();
        assert_eq!(out, "> - [x] one\n");
    }
}
