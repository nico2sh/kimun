//! Pasted text in the Ask composer, shared by both frontends (spec Q17).
//!
//! A paste keeps every line, with its line endings made LF. A paste of more
//! than [`INLINE_LIMIT`] characters is held as a **pasted block**: the
//! composer shows a chip such as `pasted 2,400 characters` in its place, and
//! the full text goes with the question as a separate value
//! ([`crate::ask::Turn::pasted`]). A shorter paste is plain text in the
//! composer. With a pasted block in the composer, the typed text is always
//! sent as a question, so a typed `ingest` or `lint` does not run: "ingest
//! this" with a pasted block must reach the model (spec Q16).

use std::ops::Range;

/// The most characters a paste can have and still be inserted as plain text.
/// A longer paste becomes a chip. Characters, not bytes.
pub const INLINE_LIMIT: usize = 500;

/// What the history says after the title of a turn that had pasted blocks:
/// the model gets only the chips of an earlier turn, so it is told plainly.
pub const PASTED_TEXT_GONE: &str = "(The pasted text of this question is not available any more. If you need it, ask the user to paste it again.)";

/// The question of a turn as the history sends it: the title, and for a
/// turn with pasted blocks [`PASTED_TEXT_GONE`] after it.
pub fn history_question(question: &str, pasted: &[String]) -> String {
    let title = title(question, pasted);
    if pasted.is_empty() {
        title
    } else {
        format!("{title} {PASTED_TEXT_GONE}")
    }
}

/// `text` with every line ending made LF (`\r\n` and a lone `\r`), through
/// the core helper.
pub fn normalize(text: &str) -> String {
    kimun_core::nfs::to_lf(text)
}

/// Whether a paste of `text` is held as a chip rather than inserted.
pub fn is_block(text: &str) -> bool {
    text.chars().count() > INLINE_LIMIT
}

/// The chip of a pasted block: `pasted 2,400 characters`.
pub fn chip_label(text: &str) -> String {
    format!("pasted {} characters", thousands(text.chars().count()))
}

/// The title of a turn: the typed question, then the chip of each pasted
/// block in brackets. The pasted text itself never shows.
pub fn title(question: &str, pasted: &[String]) -> String {
    let chips = pasted.iter().map(|text| format!("[{}]", chip_label(text)));
    let question = question.trim();
    let parts: Vec<String> = (!question.is_empty())
        .then(|| question.to_string())
        .into_iter()
        .chain(chips)
        .collect();
    parts.join(" ")
}

/// The typed text of a composer: `text` without the byte ranges its chips
/// take (`chips`, in order, not overlapping). Where a chip sat between two
/// spaces, one of them goes, so `see [chip] now` is `see now`.
pub fn typed_text(text: &str, chips: &[Range<usize>]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for chip in chips {
        let before = &text[at..chip.start];
        out.push_str(before);
        at = chip.end;
        if out.ends_with(' ') && text[at..].starts_with(' ') {
            at += 1;
        }
    }
    out.push_str(&text[at..]);
    out
}

/// `n` with a `,` between each group of three digits: `2400` is `2,400`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_500_characters_is_inline_and_501_is_a_chip() {
        assert!(!is_block(&"a".repeat(500)));
        assert!(is_block(&"a".repeat(501)));
    }

    #[test]
    fn a_chip_counts_characters_not_bytes() {
        // 400 three-byte characters: 1,200 bytes, still inline.
        let text = "あ".repeat(400);
        assert_eq!(text.len(), 1200);
        assert!(!is_block(&text));
        assert_eq!(chip_label(&"あ".repeat(600)), "pasted 600 characters");
    }

    #[test]
    fn the_chip_groups_thousands() {
        assert_eq!(chip_label(&"a".repeat(2400)), "pasted 2,400 characters");
        assert_eq!(chip_label(&"a".repeat(501)), "pasted 501 characters");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(999), "999");
    }

    #[test]
    fn the_typed_text_leaves_the_chips_out() {
        let text = "see [c] now";
        assert_eq!(typed_text(text, std::slice::from_ref(&(4..7))), "see now");
        assert_eq!(typed_text("sum[c]!", std::slice::from_ref(&(3..6))), "sum!");
        assert_eq!(typed_text("[a][b]", &[0..3, 3..6]), "");
        assert_eq!(typed_text("why ", &[]), "why ");
    }

    #[test]
    fn crlf_paste_is_normalized() {
        assert_eq!(normalize("a\r\nb\rc\nd"), "a\nb\nc\nd");
    }

    #[test]
    fn the_pasted_text_never_shows_in_the_thread_title() {
        let long = "secret ".repeat(100);
        let t = title("summarize this", std::slice::from_ref(&long));
        assert_eq!(t, "summarize this [pasted 700 characters]");
        assert!(!t.contains("secret"));
        assert_eq!(
            title("", &[long.clone(), long]),
            "[pasted 700 characters] [pasted 700 characters]"
        );
        assert_eq!(title("why?", &[]), "why?");
    }
}
