//! The `[[wikilinks]]` inside a property value: what a properties dialog
//! offers as links to follow.

use std::ops::Range;

use super::content_extractor::{wikilink_matches, wikilink_parts};
use super::PropertyValue;

/// Each `[[wikilink]]` in `text`, in order: its byte range (the whole
/// `[[…]]`, so `&text[range]` is the raw link) and its target.
///
/// The target follows the rules of `wikilink_targets`: the alias after
/// `|` is dropped, a `#heading` is kept, the target is trimmed, and an
/// empty link is skipped. A repeated target appears once per occurrence.
///
/// ```
/// # #[cfg(feature = "toolkit")] {
/// use kimun_core::toolkit::wikilink_target_spans;
/// let spans = wikilink_target_spans("é [[a|text]]");
/// assert_eq!(spans, [(3..13, "a".to_string())]);
/// # }
/// ```
pub fn wikilink_target_spans(text: &str) -> Vec<(Range<usize>, String)> {
    wikilink_matches(text)
        .filter_map(|range| {
            // The match is `[[inner]]`.
            let inner = &text[range.start + 2..range.end - 2];
            let target = wikilink_parts(inner).0.trim();
            (!target.is_empty()).then(|| (range, target.to_string()))
        })
        .collect()
}

/// The targets of the `[[wikilinks]]` in `text`, in order, each once.
///
/// A target is as [`NoteTarget::from_wikilink`](super::NoteTarget::from_wikilink)
/// expects it: the alias after `|` is dropped, a `#heading` is kept. An
/// empty link gives nothing.
///
/// ```
/// use kimun_core::note::wikilink_targets;
/// assert_eq!(wikilink_targets("[[a|text]] and [[b#Part]]"), ["a", "b#Part"]);
/// ```
#[cfg(test)]
pub(crate) fn wikilink_targets(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, target) in wikilink_target_spans(text) {
        if !out.contains(&target) {
            out.push(target);
        }
    }
    out
}

/// The link targets in a property value: those of a `Text` and of each
/// item of a `List`, in order, each once. Any other type gives none.
///
/// ```
/// use kimun_core::note::{property_link_targets, PropertyValue};
/// let v = PropertyValue::List(vec!["[[a]]".into(), "[[a]] [[b]]".into()]);
/// assert_eq!(property_link_targets(&v), ["a", "b"]);
/// ```
pub fn property_link_targets(value: &PropertyValue) -> Vec<String> {
    let texts: &[String] = match value {
        PropertyValue::Text(t) => std::slice::from_ref(t),
        PropertyValue::List(items) => items,
        _ => return Vec::new(),
    };
    let mut out: Vec<String> = Vec::new();
    for text in texts {
        for (_, target) in wikilink_target_spans(text) {
            if !out.contains(&target) {
                out.push(target);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nfs::VaultPath;
    use crate::note::NoteTarget;

    #[test]
    fn a_text_with_two_links_gives_two_targets_in_order() {
        assert_eq!(wikilink_targets("see [[b]] then [[a]]"), ["b", "a"]);
    }

    #[test]
    fn spans_slice_back_to_the_raw_link_in_ascii_and_multibyte_text() {
        for text in ["see [[b]] then [[a|x]]", "é👋 [[b#H]] ñ [[ a ]]"] {
            let spans = wikilink_target_spans(text);
            assert_eq!(spans.len(), 2, "{text}");
            for (range, _) in &spans {
                let raw = &text[range.clone()];
                assert!(raw.starts_with("[[") && raw.ends_with("]]"), "{raw}");
            }
        }
        let spans = wikilink_target_spans("é👋 [[b#H]] ñ [[ a|t ]]");
        assert_eq!(spans[0].1, "b#H");
        assert_eq!(spans[1].1, "a");
        assert_eq!(&"é👋 [[b#H]] ñ [[ a|t ]]"[spans[1].0.clone()], "[[ a|t ]]");
    }

    #[test]
    fn spans_skip_an_empty_link_and_keep_repeats() {
        let spans = wikilink_target_spans("[[]] [[a]] [[ ]] [[a]]");
        let targets: Vec<&str> = spans.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(targets, ["a", "a"]);
    }

    #[test]
    fn a_repeated_link_is_listed_once() {
        assert_eq!(wikilink_targets("[[a]] [[b]] [[a]]"), ["a", "b"]);
    }

    #[test]
    fn an_alias_is_dropped_and_a_heading_is_kept() {
        assert_eq!(wikilink_targets("[[a|text]]"), ["a"]);
        assert_eq!(wikilink_targets("[[a#Part]]"), ["a#Part"]);
        let at = VaultPath::new("/n.md");
        assert!(NoteTarget::from_wikilink("a#Part", &at).is_some());
    }

    #[test]
    fn an_empty_link_gives_nothing() {
        assert!(wikilink_targets("[[]] and [[ ]]").is_empty());
    }

    #[test]
    fn a_markdown_link_and_a_bare_path_are_not_links() {
        assert!(wikilink_targets("[a](b.md) and /notes/c.md and c").is_empty());
    }

    #[test]
    fn a_list_value_gives_the_links_of_its_items() {
        let v = PropertyValue::List(vec!["[[a]]".into(), "plain".into(), "[[b]] [[a]]".into()]);
        assert_eq!(property_link_targets(&v), ["a", "b"]);
        assert_eq!(
            property_link_targets(&PropertyValue::Text("x [[t]]".into())),
            ["t"]
        );
    }

    #[test]
    fn a_number_a_bool_and_a_date_give_nothing() {
        use chrono::NaiveDate;
        assert!(property_link_targets(&PropertyValue::Number(1.0)).is_empty());
        assert!(property_link_targets(&PropertyValue::Bool(true)).is_empty());
        let d = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
        assert!(property_link_targets(&PropertyValue::Date(d)).is_empty());
    }

    #[test]
    fn a_quoted_wikilink_in_a_list_item_is_a_link() {
        let v = PropertyValue::List(vec!["[[name]]".into()]);
        assert_eq!(property_link_targets(&v), ["name"]);
    }
}
