use std::ops::Range;

use kimun_core::toolkit::scan::{
    ExclusionZones, is_inside_code_link_or_frontmatter, is_inside_exclusion_zone,
    is_tag_at_word_boundary, is_tag_name_char, is_tag_name_separator, tag_name_end,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerKind {
    /// `[[` in a note (note trigger only).
    Wikilink,
    /// A `#` tag in a note, or a label value in a query.
    Hashtag,
    /// A note-name value in a query: `<`, `>`, `=` or a long form (query
    /// trigger only).
    LinkFilter,
    /// A leading `?` in a query input: autocompletes saved-search names.
    /// Accepting expands to the search's stored query (query trigger only).
    SavedSearch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerContext {
    pub kind: TriggerKind,
    /// The text already typed between the trigger sigil (`[[` or `#`) and
    /// the cursor — used as the prefix for the core suggestion query.
    pub query: String,
    /// Byte range that will be replaced when the user accepts a suggestion.
    /// Starts immediately after the sigil and ends at the cursor.
    pub replace_range: Range<usize>,
    /// Byte offset of `replace_range.start`, kept as a separate field so the
    /// host can map it to a screen anchor without re-parsing.
    pub anchor_col: usize,
    /// For a `LinkFilter` trigger, the operator char that opened it (`<`,
    /// `>`, or `=`) so the popup can render the correct sigil. `None` for
    /// `Wikilink` and `Hashtag` triggers, which have fixed sigils.
    pub opener: Option<char>,
    /// The quote that opens the value being completed, in a query box
    /// (`<"my n`). `None` for an unquoted value and in the note editor.
    pub quote: Option<char>,
    /// The quote is still open, so accepting a suggestion closes it.
    pub quote_open: bool,
}

/// Inspect `text` at `cursor` (a byte offset) and decide whether an
/// autocomplete popup should be active.
///
/// Returns `Some(TriggerContext)` when the cursor sits inside an open
/// wikilink target (`[[…|`) or an open hashtag word (`#…`). Returns `None`
/// otherwise — including when the cursor is inside a code span, fenced
/// block, frontmatter, or already-closed wikilink/markdown link (delegated
/// to `kimun_core::toolkit::scan::is_inside_exclusion_zone`).
///
/// Disambiguation rules in play:
/// - **Hashtag vs. Markdown header**: a `#` at the start of a line only
///   triggers the popup once the user has typed the next character AND
///   that character is not a space (a space means `# Heading`).
/// - **Wikilink target vs. alias**: in `[[target|alias]]`, only the
///   `target` portion triggers; the cursor crossing the `|` deactivates
///   the popup.
///
/// This is the note trigger, for Markdown text. A search-query box uses
/// [`super::query_trigger::detect_query_trigger`].
pub fn detect_trigger(text: &str, cursor: usize) -> Option<TriggerContext> {
    detect_trigger_with_zones(text, cursor, None)
}

/// Lazily answers the two exclusion-zone queries the trigger veto
/// needs. Consulted ONLY after a wikilink/hashtag opener is found in the
/// local backward scan, so a keystroke with no trigger candidate never
/// pays for the full-buffer `ExclusionZones` scan (one pulldown parse with
/// the core tag placement fold, adr/0082, so the vetoes follow the index).
/// Implementors decide whether to precompute, recompute, or memoize.
pub trait ZoneOracle {
    /// Mirror of `ExclusionZones::contains` — the hashtag veto.
    fn contains(&mut self, cursor: usize) -> bool;
    /// Mirror of `ExclusionZones::contains_code_link_or_frontmatter` —
    /// the wikilink veto.
    fn contains_code_link_or_frontmatter(&mut self, cursor: usize) -> bool;
}

/// Oracle backed by a precomputed `ExclusionZones`.
struct PrecomputedOracle<'a>(&'a ExclusionZones);
impl ZoneOracle for PrecomputedOracle<'_> {
    fn contains(&mut self, cursor: usize) -> bool {
        self.0.contains(cursor)
    }
    fn contains_code_link_or_frontmatter(&mut self, cursor: usize) -> bool {
        self.0.contains_code_link_or_frontmatter(cursor)
    }
}

/// Oracle that recomputes per query from `text`. Used by the no-cache
/// convenience path (`detect_trigger`) and
/// tests; at most one veto query runs per call, so the recompute is
/// paid only when a candidate opener is actually present.
struct RecomputeOracle<'t>(&'t str);
impl ZoneOracle for RecomputeOracle<'_> {
    fn contains(&mut self, cursor: usize) -> bool {
        is_inside_exclusion_zone(self.0, cursor)
    }
    fn contains_code_link_or_frontmatter(&mut self, cursor: usize) -> bool {
        is_inside_code_link_or_frontmatter(self.0, cursor)
    }
}

/// Variant of [`detect_trigger`] that accepts a precomputed
/// `ExclusionZones` for the same `text`. When `zones` is `None`, the
/// exclusion check recomputes per call (used by tests and the no-cache
/// convenience function). Thin wrapper over [`detect_trigger_with_oracle`].
pub fn detect_trigger_with_zones(
    text: &str,
    cursor: usize,
    zones: Option<&ExclusionZones>,
) -> Option<TriggerContext> {
    match zones {
        Some(z) => detect_trigger_with_oracle(text, cursor, &mut PrecomputedOracle(z)),
        None => detect_trigger_with_oracle(text, cursor, &mut RecomputeOracle(text)),
    }
}

/// Core trigger detection. The local backward scan from `cursor` runs
/// unconditionally; `oracle` is consulted only at the exclusion veto,
/// reached only once a `[[`/`#` opener has been found — so the caller's
/// zone computation can stay lazy.
pub fn detect_trigger_with_oracle(
    text: &str,
    cursor: usize,
    oracle: &mut dyn ZoneOracle,
) -> Option<TriggerContext> {
    if cursor > text.len() || !text.is_char_boundary(cursor) {
        return None;
    }

    // The exclusion-zone check is applied selectively below — only for
    // hashtags. A wikilink trigger inside an already-closed `[[foo]]`
    // means the user is editing the target portion, which is
    // explicitly supported (alias-suffix preservation on acceptance). Applying exclusion up-front here would block that
    // reopen-mid-edit flow.

    // Walk backwards from the cursor, tracking the two possible trigger
    // contexts in parallel:
    //
    // - **hashtag**: only tag-name chars and separators (`core::note::
    //   scan::is_tag_name_char`, `is_tag_name_separator`) may sit between
    //   the `#` and the cursor. Any other char before we hit `#`, `*`
    //   included, makes a hashtag impossible. Whether the text is a tag
    //   name in progress is decided once the `#` is found, by the core
    //   rule.
    // - **wikilink**: any char except `]`, `\n`, `\r`, or a `|` already
    //   seen on the way back. A `]` closes a prior wikilink so we are not
    //   inside one; a `|` means the cursor is in the alias portion, which
    //   we don't autocomplete.
    //
    // The first context that hits its opener wins. Wikilink opener is
    // `[[`; when both `#` and `[[` are present, we keep scanning past `#`
    // and prefer `[[` (the outer context).
    let mut hash_pos: Option<usize> = None;
    let mut hash_possible = true;
    let mut wikilink_pos: Option<usize> = None;
    let mut wikilink_possible = true;
    let mut pipe_seen = false;
    let mut prev_was_bracket = false;

    let mut i = cursor;
    while i > 0 && (hash_possible || wikilink_possible) {
        let prev = prev_char_boundary(text, i);
        let c = text[prev..i].chars().next()?;

        if c == '\n' || c == '\r' {
            break;
        }

        if wikilink_possible {
            match c {
                ']' => wikilink_possible = false,
                '|' => pipe_seen = true,
                '[' if prev_was_bracket => {
                    wikilink_pos = Some(prev);
                    break;
                }
                _ => {}
            }
        }

        if hash_possible && hash_pos.is_none() {
            if c == '#' {
                hash_pos = Some(prev);
            } else if !(is_tag_name_char(c) || is_tag_name_separator(c)) {
                hash_possible = false;
            }
        }

        prev_was_bracket = c == '[';
        i = prev;
    }

    // Wikilink takes precedence when both are detected — it is the outer
    // context. A wikilink with a `|` between the opener and the cursor
    // means we are in the alias portion; bail.
    if let Some(open) = wikilink_pos {
        if pipe_seen {
            return None;
        }
        let inner_start = open + 2;
        if inner_start > cursor {
            return None;
        }
        // Suppress inside code, markdown link bodies, frontmatter —
        // but NOT inside an already-closed `[[…]]` (that is the
        // reopen-mid-target case that is supported).
        if oracle.contains_code_link_or_frontmatter(cursor) {
            return None;
        }
        let query = text[inner_start..cursor].to_string();
        return Some(TriggerContext {
            kind: TriggerKind::Wikilink,
            query,
            replace_range: inner_start..cursor,
            anchor_col: inner_start,
            opener: None,
            quote: None,
            quote_open: false,
        });
    }

    if let Some(hash) = hash_pos {
        let inner_start = hash + 1;
        if inner_start > cursor {
            return None;
        }

        // Hashtag-only: suppress inside code spans, fenced blocks,
        // frontmatter, markdown links, or already-closed wikilinks /
        // markdown link bodies. Checked before the word-boundary guard so a future
        // relaxation of the boundary rule cannot accidentally let popups
        // leak into excluded regions.
        if oracle.contains(cursor) {
            return None;
        }

        // The text from the `#` to the cursor must be a tag name in
        // progress, by the core rule (`tag_name_end`): nothing typed yet,
        // the cursor inside or at the end of a name, or one separator
        // (`is_tag_name_separator`: `-`, `/` or a zero-width joiner) typed
        // after a name. A doubled or leading separator is no tag the
        // indexer reads, so the popup closes.
        let name_end = tag_name_end(text, inner_start);
        // Exactly one char after the name, and it is a separator.
        let mut after_name = text.get(name_end..cursor).unwrap_or("").chars();
        let one_separator_typed = name_end > inner_start
            && matches!(
                (after_name.next(), after_name.next()),
                (Some(c), None) if is_tag_name_separator(c)
            );
        let in_progress = cursor == inner_start || name_end >= cursor || one_separator_typed;
        if !in_progress {
            return None;
        }

        // Word-boundary guard: the core one (`is_tag_at_word_boundary`),
        // which the indexer applies. A tag-name char, `#` or `&` before the
        // `#` blocks the tag, and so does a tag-name char or `#` after the
        // name. Both sides are needed because the popup may open with the
        // cursor inside an existing tag (`#tag#more`, cursor after `g`):
        // checking only the preceding char would suggest a label the
        // indexer then rejects. With no name yet, the char after it can
        // only block as a `#` (`##`, a Markdown header).
        if !is_tag_at_word_boundary(text, hash, name_end) {
            return None;
        }

        // Column-0 disambiguation: defer the trigger when the user has
        // just typed `#` at the start of a line, since the next keystroke
        // tells us whether this is a hashtag (anything non-space) or a
        // Markdown header (space).
        let at_line_start = hash == 0 || text.as_bytes().get(hash - 1) == Some(&b'\n');
        if at_line_start {
            if cursor == inner_start {
                return None;
            }
            let next_char = text[inner_start..].chars().next();
            if next_char == Some(' ') {
                return None;
            }
        }

        let query = text[inner_start..cursor].to_string();
        return Some(TriggerContext {
            kind: TriggerKind::Hashtag,
            query,
            replace_range: inner_start..cursor,
            anchor_col: inner_start,
            opener: None,
            quote: None,
            quote_open: false,
        });
    }

    None
}

fn prev_char_boundary(text: &str, i: usize) -> usize {
    (0..i)
        .rev()
        .find(|&p| text.is_char_boundary(p))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(text: &str, cursor: usize) -> Option<TriggerContext> {
        detect_trigger(text, cursor)
    }

    /// Records how many times the exclusion veto consulted the oracle.
    struct CountingOracle {
        calls: usize,
    }
    impl ZoneOracle for CountingOracle {
        fn contains(&mut self, _: usize) -> bool {
            self.calls += 1;
            false
        }
        fn contains_code_link_or_frontmatter(&mut self, _: usize) -> bool {
            self.calls += 1;
            false
        }
    }

    // ---- Sweeps over cursor positions (M11a) ----

    /// Every char-boundary cursor offset in `text`.
    fn boundaries(text: &str) -> impl Iterator<Item = usize> + '_ {
        (0..=text.len()).filter(|&i| text.is_char_boundary(i))
    }

    /// The cursor at the end of the first `needle` in `text` must open no
    /// popup: the match sits inside an exclusion zone.
    fn assert_vetoed(text: &str, needle: &str) {
        let cursor = text.find(needle).expect("needle in text") + needle.len();
        assert_eq!(ctx(text, cursor), None, "{text:?} at {cursor}");
    }

    #[test]
    fn no_trigger_anywhere_inside_a_code_span() {
        assert_vetoed("see `a #tag` now", "#tag");
        assert_vetoed("see `a [[note` now", "[[note");
    }

    #[test]
    fn no_trigger_inside_a_fenced_block() {
        assert_vetoed("```\n#tag\n```\n", "#tag");
        assert_vetoed("```rust\nlet a = [[0];\n```\n", "[[0");
    }

    #[test]
    fn no_trigger_inside_frontmatter() {
        assert_vetoed("---\ntags: #x\n---\nbody\n", "#x");
        assert_vetoed("---\ntitle: [[ab\n---\nbody\n", "[[ab");
    }

    #[test]
    fn no_trigger_inside_a_link_body() {
        assert_vetoed("a [text](page#frag) b", "#frag");
    }

    #[test]
    fn no_trigger_anywhere_on_a_heading_line() {
        let text = "# Heading text\n";
        for cursor in boundaries(text).filter(|&i| i <= "# Heading text".len()) {
            assert_eq!(ctx(text, cursor), None, "heading, cursor {cursor}");
        }
    }

    #[test]
    fn a_trigger_outside_the_zone_still_opens_next_to_one() {
        // The veto is local to the zone, not the line or the note.
        let text = "`code` then #ta";
        let t = ctx(text, text.len()).expect("hashtag after a code span");
        assert_eq!(t.kind, TriggerKind::Hashtag);
        assert_eq!(t.query, "ta");
    }

    mod props {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            /// Any text, any cursor: no panic, and a trigger's ranges are
            /// well-formed char-boundary slices that end at the cursor.
            #[test]
            fn detection_is_total_and_ranges_are_well_formed(
                text in "[ a-z#\\[\\]|`\\n>=<?é\"':-]{0,40}",
                pick in 0usize..64,
            ) {
                let offsets: Vec<usize> = boundaries(&text).collect();
                let cursor = offsets[pick % offsets.len()];
                let note = detect_trigger(&text, cursor);
                let query = crate::logic::autocomplete::query_trigger::detect_query_trigger(&text, cursor);
                for t in [note, query].into_iter().flatten() {
                    prop_assert!(t.replace_range.start <= t.replace_range.end);
                    prop_assert!(t.replace_range.end <= text.len());
                    prop_assert!(text.is_char_boundary(t.replace_range.start));
                    prop_assert!(text.is_char_boundary(t.replace_range.end));
                    prop_assert_eq!(t.replace_range.end, cursor);
                    prop_assert_eq!(t.anchor_col, t.replace_range.start);
                    prop_assert_eq!(&text[t.replace_range.clone()], t.query.as_str());
                }
            }
        }
    }

    // ---- Lazy exclusion oracle ----

    #[test]
    fn oracle_untouched_without_trigger_candidate() {
        // Plain prose, caret at end: the local backward scan finds no
        // `[[`/`#` opener, so the veto is never reached and the
        // (expensive in the real impl) zone query must not run.
        let mut o = CountingOracle { calls: 0 };
        let r = detect_trigger_with_oracle("hello world", 11, &mut o);
        assert!(r.is_none());
        assert_eq!(o.calls, 0, "no opener must not consult the zone oracle");
    }

    #[test]
    fn oracle_consulted_for_hashtag_candidate() {
        let mut o = CountingOracle { calls: 0 };
        let _ = detect_trigger_with_oracle("#tag", 4, &mut o);
        assert!(o.calls >= 1, "a # candidate must consult the veto oracle");
    }

    #[test]
    fn oracle_consulted_for_wikilink_candidate() {
        let mut o = CountingOracle { calls: 0 };
        let _ = detect_trigger_with_oracle("[[me", 4, &mut o);
        assert!(o.calls >= 1, "a [[ candidate must consult the veto oracle");
    }

    // ---- Wikilink trigger ----

    #[test]
    fn wikilink_opens_with_empty_query() {
        let t = ctx("[[", 2).unwrap();
        assert_eq!(t.kind, TriggerKind::Wikilink);
        assert_eq!(t.query, "");
        assert_eq!(t.replace_range, 2..2);
        assert_eq!(t.anchor_col, 2);
    }

    #[test]
    fn wikilink_filters_by_typed_prefix() {
        let t = ctx("see [[foo", 9).unwrap();
        assert_eq!(t.kind, TriggerKind::Wikilink);
        assert_eq!(t.query, "foo");
        assert_eq!(t.replace_range, 6..9);
    }

    #[test]
    fn wikilink_with_pipe_alias_does_not_trigger() {
        // Cursor inside alias portion.
        assert!(ctx("[[target|al", 11).is_none());
    }

    #[test]
    fn wikilink_after_closing_brackets_is_not_a_trigger() {
        assert!(ctx("[[done]] more", 13).is_none());
    }

    #[test]
    fn wikilink_with_newline_inside_does_not_trigger() {
        assert!(ctx("[[foo\nbar", 9).is_none());
    }

    #[test]
    fn lone_single_bracket_does_not_trigger() {
        assert!(ctx("[foo", 4).is_none());
    }

    // ---- Hashtag trigger (mid-line) ----

    #[test]
    fn hashtag_mid_line_opens_immediately() {
        let t = ctx("some note #", 11).unwrap();
        assert_eq!(t.kind, TriggerKind::Hashtag);
        assert_eq!(t.query, "");
        assert_eq!(t.replace_range, 11..11);
    }

    #[test]
    fn hashtag_with_typed_query() {
        let t = ctx("about #pro", 10).unwrap();
        assert_eq!(t.kind, TriggerKind::Hashtag);
        assert_eq!(t.query, "pro");
        assert_eq!(t.replace_range, 7..10);
        assert_eq!(t.anchor_col, 7);
    }

    #[test]
    fn a_note_has_no_saved_search_or_link_filter_trigger() {
        // Those are query-box triggers (`query_trigger`). In a note, a
        // leading `?` cannot shadow the hashtag/wikilink scan, and `<pro`
        // is prose.
        assert_eq!(ctx("?to", 3), None);
        for text in ["<pro", ">pro", "=pro", "-<dra"] {
            assert_eq!(ctx(text, text.len()), None, "{text}");
        }
    }

    #[test]
    fn hashtag_closes_when_word_char_boundary_passes() {
        // A space after `#proj` breaks the hashtag context.
        assert!(ctx("about #proj here", 16).is_none());
    }

    #[test]
    fn hash_mid_word_does_not_trigger() {
        // `hello#` — `#` immediately follows a letter, so it is not a label.
        assert!(ctx("hello#", 6).is_none());
    }

    #[test]
    fn hash_mid_word_with_query_does_not_trigger() {
        // `hello#tag` — still mid-word, popup must not open.
        assert!(ctx("hello#tag", 9).is_none());
    }

    #[test]
    fn hash_after_digit_does_not_trigger() {
        assert!(ctx("abc123#tag", 10).is_none());
    }

    #[test]
    fn hash_after_underscore_does_not_trigger() {
        assert!(ctx("foo_#tag", 8).is_none());
    }

    #[test]
    fn double_hash_does_not_trigger() {
        // `##tag` — second `#` immediately follows first `#`, not a label.
        assert!(ctx("##tag", 5).is_none());
    }

    #[test]
    fn triple_hash_does_not_trigger() {
        assert!(ctx("###tag", 6).is_none());
    }

    #[test]
    fn double_hash_mid_line_does_not_trigger() {
        assert!(ctx("hello ##tag", 11).is_none());
    }

    #[test]
    fn hash_between_double_hash_at_start_does_not_trigger() {
        // `##tag` with cursor between the two `#`s — the column-0 case the
        // earlier `if hash > 0` gate let through.
        assert!(ctx("##tag", 1).is_none());
    }

    #[test]
    fn adjacent_hash_at_cursor_does_not_trigger() {
        // `#tag#more` with cursor right after `g` — popup must not open
        // because the indexer will reject both `#tag` and `#more`.
        assert!(ctx("#tag#more", 4).is_none());
    }

    #[test]
    fn adjacent_hash_with_cursor_inside_tag_does_not_trigger() {
        // Cursor mid-tag (`#ta|g#more`) — the following `#` still
        // invalidates the tag region.
        assert!(ctx("#tag#more", 3).is_none());
    }

    #[test]
    fn trailing_hash_after_tag_does_not_trigger() {
        // `#draft#` cursor between `t` and trailing `#`.
        assert!(ctx("#draft#", 6).is_none());
    }

    #[test]
    fn hash_after_space_then_hash_triggers() {
        // `# #tag` — space breaks the `##` run, second `#` is a valid label start.
        let t = ctx("# #tag", 6).unwrap();
        assert_eq!(t.kind, TriggerKind::Hashtag);
        assert_eq!(t.query, "tag");
    }

    #[test]
    fn hash_after_punctuation_triggers() {
        // Punctuation is not a label char, so `#tag` after `,` is a valid hashtag.
        let t = ctx("hi,#tag", 7).unwrap();
        assert_eq!(t.kind, TriggerKind::Hashtag);
        assert_eq!(t.query, "tag");
    }

    // ---- Hashtag vs. header disambiguation at start of line ----

    #[test]
    fn hash_alone_at_start_of_line_does_not_trigger() {
        assert!(ctx("#", 1).is_none());
    }

    #[test]
    fn hash_then_space_at_start_of_line_is_header() {
        assert!(ctx("# ", 2).is_none());
    }

    #[test]
    fn hash_then_letter_at_start_of_line_opens_popup() {
        let t = ctx("#p", 2).unwrap();
        assert_eq!(t.kind, TriggerKind::Hashtag);
        assert_eq!(t.query, "p");
        assert_eq!(t.replace_range, 1..2);
    }

    #[test]
    fn hash_then_letter_after_newline_opens_popup() {
        let t = ctx("para\n#p", 7).unwrap();
        assert_eq!(t.kind, TriggerKind::Hashtag);
        assert_eq!(t.query, "p");
    }

    #[test]
    fn hash_then_space_after_newline_is_header() {
        assert!(ctx("para\n# ", 7).is_none());
    }

    // ---- Wikilink wins over hashtag when both present ----

    #[test]
    fn wikilink_outer_wins_over_inner_hash() {
        // User typed `[[#foo`; we are inside the wikilink, so the popup is
        // wikilink-flavoured with `#foo` as the query.
        let t = ctx("[[#foo", 6).unwrap();
        assert_eq!(t.kind, TriggerKind::Wikilink);
        assert_eq!(t.query, "#foo");
    }

    // ---- Exclusion zones (delegate to core) ----

    #[test]
    fn hash_inside_inline_code_does_not_trigger() {
        // `#tag` is inside the backticks — exclusion zone.
        assert!(ctx("here `#tag`", 9).is_none());
    }

    #[test]
    fn hash_inside_fenced_code_does_not_trigger() {
        let text = "para\n\n```\n#tag\n```\nafter";
        let cursor = text.find("#tag").unwrap() + 4;
        assert!(ctx(text, cursor).is_none());
    }

    #[test]
    fn hash_inside_frontmatter_does_not_trigger() {
        let text = "---\ntitle: Hi #tag\n---\nbody";
        let cursor = text.find("#tag").unwrap() + 4;
        assert!(ctx(text, cursor).is_none());
    }

    // ---- Cursor edge cases ----

    #[test]
    fn cursor_at_zero_never_triggers() {
        assert!(ctx("", 0).is_none());
        assert!(ctx("anything", 0).is_none());
    }

    #[test]
    fn cursor_past_end_returns_none() {
        assert!(ctx("short", 100).is_none());
    }

    #[test]
    fn cursor_not_on_char_boundary_returns_none() {
        // "é" is 2 bytes (0xc3 0xa9); cursor=1 is not a char boundary.
        assert!(ctx("é", 1).is_none());
    }

    // ---- Trigger preserved across cursor moves that stay in range ----

    #[test]
    fn trigger_active_at_every_cursor_position_inside_target() {
        let text = "see [[foo";
        // From just-after-`[[` through end of typed text, every position
        // yields a valid wikilink trigger with the appropriate query.
        for cursor in 6..=9 {
            let t = ctx(text, cursor).unwrap();
            assert_eq!(t.kind, TriggerKind::Wikilink);
            assert_eq!(t.query, &text[6..cursor]);
        }
    }

    #[test]
    fn trigger_cleared_when_cursor_moves_before_opener() {
        // Cursor at 5 sits on the first `[`; the user is now outside.
        assert!(ctx("see [[foo", 5).is_none());
    }

    // ---- CRLF handling ----

    #[test]
    fn crlf_line_treated_like_lf_for_column_0() {
        // `\r\n` before `#`: the line starts at the byte right after `\n`,
        // matching how `at_line_start` is computed.
        let text = "para\r\n#p";
        let cursor = text.len();
        let t = ctx(text, cursor).unwrap();
        assert_eq!(t.kind, TriggerKind::Hashtag);
        assert_eq!(t.query, "p");
    }

    #[test]
    fn crlf_just_after_hash_at_start_of_line_defers() {
        let text = "para\r\n#";
        assert!(ctx(text, text.len()).is_none());
    }

    // ---- Tag names with separators and any script (adr/0081) ----

    #[test]
    fn hashtag_popup_stays_open_through_separators() {
        assert_eq!(ctx("x #sub/", 7).unwrap().query, "sub/");
        assert_eq!(ctx("x #my-", 6).unwrap().query, "my-");
        assert_eq!(ctx("x #sub/ta", 9).unwrap().query, "sub/ta");
        assert_eq!(ctx("x #café", "x #café".len()).unwrap().query, "café");
    }

    #[test]
    fn hashtag_popup_closes_on_a_wildcard_or_a_doubled_separator() {
        assert!(ctx("x #sub*", 7).is_none());
        assert!(ctx("x #sub//", 8).is_none());
        assert!(ctx("x #a--", 6).is_none());
        assert!(ctx("x #-", 4).is_none());
    }

    #[test]
    fn hashtag_popup_takes_a_zero_width_joiner_like_a_separator() {
        // One joiner after a name keeps the popup open, as `-` does.
        let typed = "x #نیم\u{200C}";
        assert_eq!(ctx(typed, typed.len()).unwrap().query, "نیم\u{200C}");
        let word = "x #نیم\u{200C}فا";
        assert_eq!(ctx(word, word.len()).unwrap().query, "نیم\u{200C}فا");
        // Doubled, next to `-`, or right after `#`: closed.
        let doubled = "x #a\u{200C}\u{200C}";
        assert!(ctx(doubled, doubled.len()).is_none());
        let mixed = "x #a-\u{200D}";
        assert!(ctx(mixed, mixed.len()).is_none());
        let leading = "x #\u{200C}";
        assert!(ctx(leading, leading.len()).is_none());
    }

    #[test]
    fn no_hashtag_popup_where_the_walk_drops_tags() {
        let text = "[#re][r]\n\n[r]: http://x";
        assert!(ctx(text, "[#re".len()).is_none());
        let text = "<https://x.com/#au>";
        assert!(ctx(text, "<https://x.com/#au".len()).is_none());
    }

    #[test]
    fn escaped_hash_opens_no_popup() {
        assert!(ctx("a \\#ta", 6).is_none());
        assert_eq!(ctx("a \\\\#ta", 7).unwrap().query, "ta");
    }

    #[test]
    fn hashtag_guard_matches_the_core_guard() {
        assert!(ctx("é#tag", "é#tag".len()).is_none());
        assert!(ctx("&#tag", 5).is_none());
        assert!(ctx("x-#tag", 6).is_some());
    }

    #[test]
    fn an_open_hashtag_popup_names_a_tag_the_indexer_reads() {
        // For every input and every cursor where the trigger opens with a
        // non-empty query that does not end in a separator, the core scanner
        // reads a tag that starts at the same `#` and covers the query.
        for text in [
            "x #sub/tag-a y",
            "#café-x",
            "a #b//c",
            "é#x #y\u{301}z",
            "x #2024 #t-",
            "x #نیم\u{200C}فاصله #a\u{200D}\u{200D}b",
        ] {
            for cursor in boundaries(text) {
                let Some(c) = ctx(text, cursor) else { continue };
                if c.kind != TriggerKind::Hashtag
                    || c.query.is_empty()
                    || c.query
                        .ends_with(kimun_core::toolkit::scan::is_tag_name_separator)
                {
                    continue;
                }
                let hash = c.replace_range.start - 1;
                let m = kimun_core::toolkit::scan::label_matches(text)
                    .find(|m| m.byte_start == hash)
                    .unwrap_or_else(|| panic!("{text:?} at {cursor}: popup open but no tag"));
                assert!(m.name.starts_with(&c.query), "{text:?} at {cursor}");
            }
        }
    }

    #[test]
    fn wikilink_inside_fenced_code_does_not_trigger() {
        let text = "para\n\n```\n[[note\n```\nafter";
        let cursor = text.find("[[note").unwrap() + 6;
        assert!(ctx(text, cursor).is_none());
    }

    #[test]
    fn wikilink_inside_frontmatter_does_not_trigger() {
        let text = "---\ntitle: see [[me\n---\nbody";
        let cursor = text.find("[[me").unwrap() + 4;
        assert!(ctx(text, cursor).is_none());
    }

    #[test]
    fn wikilink_reopen_mid_existing_target_still_works() {
        // The carve-out: cursor inside an already-closed `[[foo]]`
        // STILL triggers (so the user can edit the target). The new
        // exclusion-zone check excludes only code/link/frontmatter,
        // NOT closed wikilinks.
        let text = "see [[foo]]";
        let t = ctx(text, 7).unwrap(); // cursor between `o` and `o`
        assert_eq!(t.kind, TriggerKind::Wikilink);
    }

    #[test]
    fn wikilink_and_hashtag_have_no_opener() {
        assert_eq!(ctx("[[foo", 5).unwrap().opener, None);
        assert_eq!(ctx("a #foo", 6).unwrap().opener, None);
    }
}
