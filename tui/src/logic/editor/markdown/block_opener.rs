//! Context-free CommonMark block-opener shape detection.
//!
//! These heuristics are NOT a parser — `parsed_buffer.rs` (pulldown) is
//! the real classifier. This module exists only for the incremental-splice
//! structural guard in `NoteParse::try_incremental_parse` (`note_parse.rs`), which needs to ask
//! a single question about a single line WITHOUT parsing: "does the prefix
//! shape of this line look like it opens (or closes) a block construct?".
//!
//! The guard compares the shape of a line BEFORE and AFTER an edit and bails
//! to a full rebuild on any flip — because a line gaining or losing a
//! lazy-continuable opener (list, blockquote, indented code, HTML block) can
//! reshape the document beyond any window the widener could splice. The
//! detection is deliberately approximate and conservative: a false positive
//! costs one harmless full rebuild, and the post-slice verify is the
//! correctness backstop if the heuristic ever diverges from pulldown.

use kimun_core::toolkit::scan::line_list_marker;

/// Maximum leading-space indent before a block marker. CommonMark §4: a
/// construct marker indented 4+ spaces is instead indented code.
const MAX_BLOCK_INDENT: usize = 3;

/// Minimum run length of `` ` `` or `~` that opens a fenced code block
/// (CommonMark §4.5).
const FENCE_MIN_RUN: usize = 3;

/// The context-free block-opener shapes a single line exhibits. Each field
/// is independent: a line can satisfy more than one (they are not mutually
/// exclusive), and the splice guard bails when ANY field differs across an
/// edit, so comparing two `OpenerShape`s for equality reproduces the prior
/// per-shape flip checks exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct OpenerShape {
    /// Fenced code marker: ≤3 indent then 3+ backticks or 3+ tildes.
    pub fence: bool,
    /// Setext underline: a line of only `=` or only `-` (CommonMark §4.3).
    pub setext_underline: bool,
    /// Indented code opener: 4+ leading spaces (or a leading tab) followed
    /// by non-whitespace content (CommonMark §4.4).
    pub indented_code: bool,
    /// HTML block opener: ≤3 indent then `<` (conservative — catches both
    /// block-level and inline HTML; CommonMark §4.6).
    pub html_block: bool,
    /// List marker: ≤3 indent then `-`/`*`/`+` or `N.`/`N)`, followed by
    /// whitespace AND non-whitespace content (CommonMark §5.2).
    pub list_marker: bool,
    /// Blockquote marker: ≤3 indent then `>` (CommonMark §5.1).
    pub blockquote: bool,
}

/// Classify the context-free block-opener shape(s) of a single line.
pub(crate) fn opener_shape(line: &str) -> OpenerShape {
    OpenerShape {
        fence: is_fence_marker(line),
        setext_underline: is_setext_underline(line),
        indented_code: is_indented_code(line),
        html_block: is_html_block_opener(line),
        list_marker: is_list_marker(line),
        blockquote: is_blockquote_marker(line),
    }
}

/// Leading-space count and the line with that indent stripped. Used by the
/// ≤3-indent block markers so the indent literal lives in one place.
fn split_indent(line: &str) -> (usize, &str) {
    let trimmed = line.trim_start_matches(' ');
    (line.len() - trimmed.len(), trimmed)
}

/// ≤3 indent then a run of `FENCE_MIN_RUN`+ backticks or tildes (no mixing).
fn is_fence_marker(line: &str) -> bool {
    let (indent, trimmed) = split_indent(line);
    if indent > MAX_BLOCK_INDENT {
        return false;
    }
    let run = |c: char| {
        trimmed.starts_with(c) && trimmed.chars().take_while(|&x| x == c).count() >= FENCE_MIN_RUN
    };
    run('`') || run('~')
}

/// A non-empty line of only `=` or only `-` (ignoring surrounding space).
fn is_setext_underline(line: &str) -> bool {
    let trimmed = line.trim();
    !trimmed.is_empty() && (trimmed.chars().all(|c| c == '=') || trimmed.chars().all(|c| c == '-'))
}

/// 4+ leading spaces (or a leading tab) followed by non-whitespace content.
/// A whitespace-only line does NOT open indented code in pulldown's
/// tokenization, so `"    "` → `"    !"` is a real flip we must detect.
fn is_indented_code(line: &str) -> bool {
    if let Some(rest) = line.strip_prefix('\t') {
        return !rest.trim().is_empty();
    }
    let leading_spaces = line.chars().take_while(|c| *c == ' ').count();
    if leading_spaces <= MAX_BLOCK_INDENT {
        return false;
    }
    !line[leading_spaces..].trim().is_empty()
}

/// ≤3 indent then `<`.
fn is_html_block_opener(line: &str) -> bool {
    let (indent, trimmed) = split_indent(line);
    indent <= MAX_BLOCK_INDENT && trimmed.starts_with('<')
}

/// ≤3 indent then `>`.
fn is_blockquote_marker(line: &str) -> bool {
    let (indent, trimmed) = split_indent(line);
    indent <= MAX_BLOCK_INDENT && trimmed.starts_with('>')
}

/// ≤3 indent then an unordered (`-`/`*`/`+`) or ordered (`N.`/`N)`, N ≤ 9
/// digits) marker, followed by whitespace AND non-whitespace content.
///
/// The "non-whitespace content after the marker" requirement mirrors
/// pulldown: a marker followed by only trailing whitespace (`"- "`,
/// `"*     "`) is a paragraph, not a list, so a flip from that to
/// `"- x"` promotes the row to a list and must be detected.
fn is_list_marker(line: &str) -> bool {
    let (indent, _) = split_indent(line);
    if indent > MAX_BLOCK_INDENT {
        return false;
    }
    let Some(marker) = line_list_marker(line) else {
        return false;
    };
    !line[marker.gap.end..].trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indented_code_detects_tab_and_4_spaces() {
        assert!(opener_shape("\tcode").indented_code);
        assert!(opener_shape("    code").indented_code);
        assert!(opener_shape("     code").indented_code);
        assert!(!opener_shape("   code").indented_code);
        assert!(!opener_shape("code").indented_code);
    }

    #[test]
    fn indented_code_rejects_whitespace_only() {
        // Whitespace-only lines never open indented code in pulldown's
        // tokenization, so the predicate requires non-whitespace content
        // after the 4+ space (or tab) prefix.
        assert!(!opener_shape("    ").indented_code);
        assert!(!opener_shape("     ").indented_code);
        assert!(!opener_shape("\t").indented_code);
        assert!(!opener_shape("\t   ").indented_code);
        assert!(opener_shape("    x").indented_code);
        assert!(opener_shape("\tx").indented_code);
    }

    #[test]
    fn list_marker_reads_the_core_rule() {
        assert!(opener_shape("1) a").list_marker);
        assert!(opener_shape("-\ta").list_marker);
        assert!(opener_shape("-   a").list_marker);
        assert!(opener_shape("-     code").list_marker);
        assert!(!opener_shape("-").list_marker);
        assert!(!opener_shape("-  ").list_marker);
        assert!(!opener_shape("1) ").list_marker);
        assert!(!opener_shape("-a").list_marker);
    }

    #[test]
    fn list_marker_recognizes_pulldown_pattern() {
        // A marker followed by ONLY whitespace is a paragraph, not a list.
        assert!(opener_shape("* a").list_marker);
        assert!(opener_shape("- a").list_marker);
        assert!(opener_shape("+ a").list_marker);
        assert!(opener_shape("1. a").list_marker);
        assert!(opener_shape("12) a").list_marker);
        assert!(opener_shape("   * a").list_marker);
        assert!(!opener_shape("*").list_marker);
        assert!(!opener_shape("* ").list_marker);
        assert!(!opener_shape("*     ").list_marker);
        assert!(!opener_shape("1.").list_marker);
        assert!(!opener_shape("1. ").list_marker);
        assert!(!opener_shape("    * a").list_marker); // 4-space indent = code
        assert!(!opener_shape("1234567890. a").list_marker); // > 9 digits
    }

    #[test]
    fn blockquote_marker_recognizes_leading_gt() {
        assert!(opener_shape(">").blockquote);
        assert!(opener_shape("> a").blockquote);
        assert!(opener_shape("   > a").blockquote);
        assert!(!opener_shape("    > a").blockquote); // 4-space indent = code
        assert!(!opener_shape("a > b").blockquote);
        assert!(!opener_shape("").blockquote);
    }

    #[test]
    fn html_block_opener_detects_leading_lt() {
        assert!(opener_shape("<div>").html_block);
        assert!(opener_shape("  <div>").html_block);
        assert!(opener_shape("   <table>").html_block);
        assert!(!opener_shape("    <div>").html_block); // 4-space indent = code
        assert!(!opener_shape("text <span>").html_block);
    }

    #[test]
    fn fence_marker_requires_three_run() {
        assert!(opener_shape("```").fence);
        assert!(opener_shape("~~~rust").fence);
        assert!(opener_shape("   ```").fence);
        assert!(!opener_shape("``").fence);
        assert!(!opener_shape("    ```").fence); // 4-space indent = code
        assert!(!opener_shape("``~").fence); // no mixing / short run
    }

    #[test]
    fn setext_underline_all_same_char() {
        assert!(opener_shape("===").setext_underline);
        assert!(opener_shape("---").setext_underline);
        assert!(opener_shape("  ==  ").setext_underline);
        assert!(!opener_shape("=-=").setext_underline);
        assert!(!opener_shape("").setext_underline);
    }

    #[test]
    fn plain_prose_has_no_shape() {
        assert_eq!(opener_shape("just some words"), OpenerShape::default());
        assert_eq!(opener_shape(""), OpenerShape::default());
    }

    #[test]
    fn equality_detects_any_flip() {
        // The guard relies on `!=` catching a flip in any single field.
        assert_ne!(opener_shape("x"), opener_shape("> x")); // blockquote gained
        assert_ne!(opener_shape("x"), opener_shape("- x")); // list gained
        assert_ne!(opener_shape("text"), opener_shape("```")); // fence gained
        // Pure content edit inside a list item: shape unchanged.
        assert_eq!(opener_shape("- a"), opener_shape("- ab"));
    }

    const LIST_MARKER_CASES: &[(&str, &[(&str, &str)])] = include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../core/tests/fixtures/list_marker_cases.rs"
    ));

    /// `is_list_marker` agrees with the core case table (ADR 0085, decision
    /// 7). An item line is a list marker line when it has content, sits
    /// outside a quote and has at most `MAX_BLOCK_INDENT` leading spaces.
    /// Every other line of a case is not one.
    #[test]
    fn is_list_marker_reads_the_case_table() {
        let mut mismatches = Vec::new();
        for (text, items) in LIST_MARKER_CASES {
            let mut next = 0;
            for line in text.split('\n') {
                // The item this line opens, if it starts with the next
                // marker and gap after its indent or quote prefix.
                let opened = items.get(next).filter(|(marker, gap)| {
                    line.trim_start_matches([' ', '\t', '>'])
                        .strip_prefix(marker)
                        .and_then(|rest| rest.strip_prefix(gap))
                        .is_some_and(|rest| !gap.is_empty() || rest.trim().is_empty())
                });
                let want = match opened {
                    Some((_, gap)) => {
                        next += 1;
                        let quoted = line.trim_start().starts_with('>');
                        let (spaces, _) = split_indent(line);
                        !gap.is_empty() && !quoted && spaces <= MAX_BLOCK_INDENT
                    }
                    None => false,
                };
                if is_list_marker(line) != want {
                    mismatches.push(format!("  {text:?} line {line:?}: want {want}"));
                }
            }
            if next != items.len() {
                mismatches.push(format!("  {text:?}: matched {next} of {}", items.len()));
            }
        }
        assert!(
            mismatches.is_empty(),
            "is_list_marker reads the case table unlike core:\n{}",
            mismatches.join("\n")
        );
    }
}
