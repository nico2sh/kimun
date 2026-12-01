//! Text cleanup for the data that comes with an Ask request.
//!
//! The app sends wiki facts, a lint report and an ingest source. The server
//! does not trust them: it cuts every field to a limit and puts every field on
//! one line before the text reaches the prompt. The limits and the two helpers
//! live here, so the three kinds of data cannot drift apart.

/// The most characters of one path.
pub const MAX_PATH_CHARS: usize = 500;
/// The most characters of a rule name or a severity.
pub const MAX_RULE_CHARS: usize = 40;
/// The most rule counts.
pub const MAX_COUNTS: usize = 50;

/// Cut `text` to at most `max` characters, on a character boundary.
pub fn cut_chars(text: &mut String, max: usize) {
    if let Some((index, _)) = text.char_indices().nth(max) {
        text.truncate(index);
    }
}

/// Put a field on one line. A line break would start a new line of prompt
/// text above the server rules. Control characters and the Unicode line and
/// paragraph separators (U+2028, U+2029) become spaces, and the ends are
/// trimmed.
pub fn one_line(text: &str) -> String {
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
    fn cut_chars_cuts_on_a_character_boundary() {
        let mut text = "aéíou".to_string();
        cut_chars(&mut text, 3);
        assert_eq!(text, "aéí");
        cut_chars(&mut text, 10);
        assert_eq!(text, "aéí");
    }

    #[test]
    fn one_line_replaces_control_characters_and_trims() {
        assert_eq!(one_line("  a\nb\r\tc  "), "a b  c");
    }

    #[test]
    fn one_line_replaces_the_unicode_line_and_paragraph_separators() {
        assert_eq!(one_line("a\u{2028}b\u{2029}c"), "a b c");
    }
}
