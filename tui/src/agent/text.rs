//! Text helpers of the agent: cutting and flattening strings that go into a
//! prompt, a tool result or a log line, and [`plural`], which the CLI and
//! Ask also use. They live here because the agent module may not reach
//! into the rest of the crate.

/// `n` followed by `one` when `n` is 1, else by `many`: `1 page`, `3 pages`.
pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Cut `text` to at most `max_chars` characters, on a character boundary.
pub fn cut_chars(text: &mut String, max_chars: usize) {
    if let Some((index, _)) = text.char_indices().nth(max_chars) {
        text.truncate(index);
    }
}

/// The first `n` characters of `text`.
pub fn first_chars(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        None => text,
        Some((cut, _)) => &text[..cut],
    }
}

/// The first non-blank line of `text`, cut to `max_chars` characters. Logs
/// carry this much of a provider error, never the request content.
pub fn first_line(text: &str, max_chars: usize) -> String {
    text.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .chars()
        .take(max_chars)
        .collect()
}

/// `text` on one line, every run of whitespace as one space.
pub fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Put a field on one line. A line break would start a new line of prompt
/// text above the app's rules. Control characters and the Unicode line and
/// paragraph separators (U+2028, U+2029) become spaces, and the ends are
/// trimmed.
pub fn flatten_controls(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || c == '\u{2028}' || c == '\u{2029}' {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_picks_the_form_by_count() {
        assert_eq!(plural(1, "page", "pages"), "1 page");
        assert_eq!(plural(0, "page", "pages"), "0 pages");
        assert_eq!(plural(3, "page", "pages"), "3 pages");
    }

    #[test]
    fn cut_chars_cuts_on_a_character_boundary() {
        let mut text = "aéíou".to_string();
        cut_chars(&mut text, 3);
        assert_eq!(text, "aéí");
        cut_chars(&mut text, 10);
        assert_eq!(text, "aéí");
    }

    #[test]
    fn flatten_controls_replaces_control_characters_and_separators() {
        assert_eq!(flatten_controls("  a\nb\r\tc  "), "a b  c");
        assert_eq!(flatten_controls("a\u{2028}b\u{2029}c"), "a b c");
    }

    #[test]
    fn first_line_keeps_one_line_and_cuts_it() {
        assert_eq!(
            first_line("\n  {\"error\": \"no tools\"}\nsecret body", 200),
            "{\"error\": \"no tools\"}"
        );
        assert_eq!(first_line(&"é".repeat(300), 200).chars().count(), 200);
        assert_eq!(first_line("", 200), "");
    }

    #[test]
    fn collapse_whitespace_and_flatten_controls_differ() {
        assert_eq!(collapse_whitespace("a\u{2028}b  c"), "a b c");
        assert_eq!(flatten_controls("a\u{2028}b  c"), "a b  c");
    }
}
