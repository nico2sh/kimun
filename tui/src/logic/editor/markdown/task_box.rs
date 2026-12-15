//! The task box of a line (ADR 0087): the `[ ]`, `[x]` or `[X]` right
//! after a list item's marker. The editor display gates this line rule
//! with its parse, and the overlay and the click both use the result.

use std::ops::Range;

use kimun_core::toolkit::scan::{Container, container_prefix};

/// The char columns of the `[ ]`, `[x]` or `[X]` of a task line: the line's
/// last container is a list item with a gap, and the box starts at the
/// content start of the core container prefix rule (ADR 0086). `None` for a
/// line that is not a task line.
pub(crate) fn task_marker_cols(line: &str) -> Option<Range<usize>> {
    let prefix = container_prefix(line);
    // A bare marker has an empty gap and no box.
    let Some(Container::Item(marker)) = prefix.containers().last() else {
        return None;
    };
    if marker.gap.is_empty() {
        return None;
    }
    let start = prefix.content_start();
    let boxed = line.get(start..)?;
    let mut chars = boxed.chars();
    let open = chars.next()? == '[';
    let mark = chars.next()?;
    let close = chars.next()? == ']';
    // pulldown-cmark reads a box as a task before a space, a tab or the
    // line end.
    let ends = chars.next().is_none_or(|c| matches!(c, ' ' | '\t'));
    if !(open && matches!(mark, ' ' | 'x' | 'X') && close && ends) {
        return None;
    }
    let col = line[..start].chars().count();
    Some(col..col + 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_marker_cols_finds_the_box_of_a_task_line() {
        assert_eq!(task_marker_cols("- [ ] one"), Some(2..5));
        assert_eq!(task_marker_cols("  * [x] two"), Some(4..7));
        assert_eq!(task_marker_cols("12. [X] three"), Some(4..7));
        assert_eq!(task_marker_cols("> - [ ] quoted"), Some(4..7));
        assert_eq!(task_marker_cols("- [ ]"), Some(2..5));
    }

    #[test]
    fn task_marker_cols_accepts_a_tab_or_wide_gap() {
        assert_eq!(task_marker_cols("-\t[ ] x"), Some(2..5));
        assert_eq!(task_marker_cols("1)  [x] x"), Some(4..7));
    }

    #[test]
    fn task_marker_cols_ignores_other_lines() {
        assert_eq!(task_marker_cols("- one [ ] two"), None);
        assert_eq!(task_marker_cols("- [] one"), None);
        assert_eq!(task_marker_cols("- [ ]one"), None);
        assert_eq!(task_marker_cols("[ ] one"), None);
        assert_eq!(task_marker_cols("plain"), None);
        assert_eq!(task_marker_cols("- [ ]\u{a0}x"), None);
    }
}
