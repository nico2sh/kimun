//! The query trigger: autocomplete in a search-query box. Core's query lexer
//! decides which token holds the cursor (`kimun_core::toolkit::query_token_at`), so
//! the popup opens exactly where the parser reads a label or a note name
//! (adr/0083). The note editor uses the note trigger in
//! [`super::trigger`], with the Markdown rules.

use kimun_core::toolkit::{QueryField, query_token_at};

use super::trigger::{TriggerContext, TriggerKind};

/// Inspect the query `text` at `cursor` (a byte offset) and decide whether
/// an autocomplete popup should be active.
///
/// - A leading `?` (only spaces or tabs before it) opens the saved-search
///   trigger. The name may hold spaces, so it runs from after `?` to the
///   cursor.
/// - A label value (`#`, `lb:`, with or without `-`) opens the hashtag
///   trigger, unless the unquoted typed value holds a `*`: a wildcard is a
///   search, not a tag name. In quotes, `*` is literal.
/// - A note-name value (`<`/`lk:`, `>`/`fwd:`, `=`/`name:`, with or
///   without `-`) opens the link-filter trigger. The opener is the short
///   form of the operator, for the popup's sigil.
/// - Both complete inside quotes, open or closed.
pub fn detect_query_trigger(text: &str, cursor: usize) -> Option<TriggerContext> {
    if cursor > text.len() || !text.is_char_boundary(cursor) {
        return None;
    }
    if let Some(q_pos) = text.find('?')
        && text[..q_pos].bytes().all(|b| b == b' ' || b == b'\t')
    {
        let inner_start = q_pos + 1;
        // The caret on or before the `?` has no prefix yet.
        if inner_start <= cursor {
            return Some(TriggerContext {
                kind: TriggerKind::SavedSearch,
                query: text[inner_start..cursor].to_string(),
                replace_range: inner_start..cursor,
                anchor_col: inner_start,
                opener: None,
                quote: None,
                quote_open: false,
            });
        }
    }
    let at = query_token_at(text, cursor)?;
    let (kind, opener) = match at.field {
        // Unquoted, a `*` makes the value a wildcard search, not a tag name.
        // In a quote it is literal (`#"a*b"`).
        QueryField::Label if at.quote.is_some() || !at.typed.contains('*') => {
            (TriggerKind::Hashtag, None)
        }
        QueryField::LinksTo => (TriggerKind::LinkFilter, Some('<')),
        QueryField::LinkedFrom => (TriggerKind::LinkFilter, Some('>')),
        QueryField::Name => (TriggerKind::LinkFilter, Some('=')),
        _ => return None,
    };
    Some(TriggerContext {
        kind,
        query: at.typed,
        anchor_col: at.span.start,
        replace_range: at.span,
        opener,
        quote: at.quote,
        quote_open: at.open,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(text: &str) -> Option<TriggerContext> {
        detect_query_trigger(text, text.len())
    }

    fn kind_query(text: &str) -> Option<(TriggerKind, String)> {
        q(text).map(|t| (t.kind, t.query))
    }

    // ---- The owner's cases (adr/0083) ----

    #[test]
    fn no_label_popup_after_a_non_space_char() {
        assert_eq!(q("(#fo"), None);
        assert_eq!(q("\"#fo"), None);
        assert_eq!(q("-\"#fo"), None);
        assert_eq!(q("`#abc"), None);
    }

    #[test]
    fn a_label_takes_separators_and_closes_on_a_wildcard() {
        assert_eq!(
            kind_query("#sub/"),
            Some((TriggerKind::Hashtag, "sub/".into()))
        );
        assert_eq!(
            kind_query("-#sub/"),
            Some((TriggerKind::Hashtag, "sub/".into()))
        );
        assert_eq!(q("#sub*"), None);
        assert_eq!(q("#sub/*"), None);
    }

    #[test]
    fn a_star_inside_quotes_keeps_the_label_popup() {
        // In a quote, `*` is literal: the label `a*b` is written `#"a*b"`.
        assert_eq!(
            kind_query("#\"a*"),
            Some((TriggerKind::Hashtag, "a*".into()))
        );
        assert_eq!(q("#a*"), None);
    }

    #[test]
    fn long_forms_complete() {
        let t = q("-lk:pro").unwrap();
        assert_eq!(
            (t.kind, t.opener, t.query.as_str()),
            (TriggerKind::LinkFilter, Some('<'), "pro")
        );
        for (text, opener) in [
            ("fwd:pro", '>'),
            ("-fwd:pro", '>'),
            ("name:pro", '='),
            ("-name:pro", '='),
            ("lk:pro", '<'),
        ] {
            let t = q(text).unwrap();
            assert_eq!(
                (t.kind, t.opener, t.query.as_str()),
                (TriggerKind::LinkFilter, Some(opener), "pro"),
                "{text}"
            );
        }
        assert_eq!(
            kind_query("lb:pro"),
            Some((TriggerKind::Hashtag, "pro".into()))
        );
        assert_eq!(
            kind_query("-lb:pro"),
            Some((TriggerKind::Hashtag, "pro".into()))
        );
    }

    #[test]
    fn a_quoted_value_completes_open_or_closed() {
        let t = q("<\"my n").unwrap();
        assert_eq!(
            (t.kind, t.query.as_str(), t.quote, t.quote_open),
            (TriggerKind::LinkFilter, "my n", Some('"'), true)
        );
        assert_eq!(t.replace_range, 2..6);
        let text = "#\"big p\" x";
        let t = detect_query_trigger(text, 7).unwrap();
        assert_eq!(
            (t.kind, t.query.as_str(), t.quote, t.quote_open),
            (TriggerKind::Hashtag, "big p", Some('"'), false)
        );
    }

    #[test]
    fn a_note_name_value_runs_to_the_next_space() {
        assert_eq!(
            kind_query("<a(b"),
            Some((TriggerKind::LinkFilter, "a(b".into()))
        );
        assert_eq!(q("<a b"), None);
    }

    #[test]
    fn saved_search_after_a_leading_question_mark() {
        let t = q("?mor").unwrap();
        assert_eq!(
            (t.kind, t.query.as_str()),
            (TriggerKind::SavedSearch, "mor")
        );
        assert_eq!(t.replace_range, 1..4);
        assert_eq!(t.anchor_col, 1);
        let t = q("?").unwrap();
        assert_eq!((t.kind, t.query.as_str()), (TriggerKind::SavedSearch, ""));
        let t = q(" \t?to").unwrap();
        assert_eq!(t.kind, TriggerKind::SavedSearch);
    }

    #[test]
    fn a_question_mark_later_in_the_query_is_no_saved_search() {
        assert_ne!(q("#a ?to").map(|t| t.kind), Some(TriggerKind::SavedSearch));
        assert_ne!(q("note ?x").map(|t| t.kind), Some(TriggerKind::SavedSearch));
    }

    #[test]
    fn other_fields_complete_nothing() {
        for text in [
            "@sec", "/dir", "%k", "^ti", "in:sec", "pt:dir", "prop:k", "or:ti",
        ] {
            assert_eq!(q(text), None, "{text}");
        }
        assert_eq!(q("plain"), None);
    }

    // ---- Moved from the trigger tests (query-box cases) ----

    #[test]
    fn a_hash_at_the_start_opens_at_once() {
        // A query has no Markdown headers.
        assert_eq!(kind_query("#"), Some((TriggerKind::Hashtag, "".into())));
        assert_eq!(
            kind_query("foo #pro"),
            Some((TriggerKind::Hashtag, "pro".into()))
        );
    }

    #[test]
    fn every_short_opener_and_its_excluded_form() {
        for (text, opener) in [
            ("<pro", '<'),
            (">pro", '>'),
            ("=pro", '='),
            ("-<dra", '<'),
            ("->dra", '>'),
            ("-=dra", '='),
        ] {
            let t = q(text).unwrap();
            assert_eq!(t.kind, TriggerKind::LinkFilter, "{text}");
            assert_eq!(t.opener, Some(opener), "{text}");
        }
    }

    #[test]
    fn an_opener_inside_a_word_opens_nothing() {
        assert_eq!(q("a>b"), None);
        assert_eq!(q("a<b"), None);
    }

    #[test]
    fn a_hash_typed_into_a_label_value() {
        // The parser reads `##tag` as the label `#tag`, so the cursor after
        // the first `#` is in that value.
        let t = detect_query_trigger("##tag", 1).unwrap();
        assert_eq!((t.kind, t.query.as_str()), (TriggerKind::Hashtag, ""));
    }

    #[test]
    fn a_cursor_off_a_char_boundary_or_past_the_end_opens_nothing() {
        assert_eq!(detect_query_trigger("#é", 2), None);
        assert_eq!(detect_query_trigger("#a", 9), None);
    }

    #[test]
    fn ranges_are_well_formed_at_every_cursor() {
        let texts = [
            "#a <\"b c\" -lk:'d ?x =e f",
            "?saved name",
            "-#\"x y\" >z \"open",
            "é #ü <ö\u{a0}x",
        ];
        for text in texts {
            for cursor in 0..=text.len() {
                if let Some(t) = detect_query_trigger(text, cursor) {
                    assert!(t.replace_range.start <= t.replace_range.end);
                    assert_eq!(t.replace_range.end, cursor, "{text:?} at {cursor}");
                    assert_eq!(t.anchor_col, t.replace_range.start);
                    assert_eq!(&text[t.replace_range.clone()], t.query.as_str());
                }
            }
        }
    }
}
