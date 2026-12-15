//! What a query implies for presentation, without styling it: the needles a
//! result's content matched on, and the query's parse problem.

/// The lowercase emphasis needles a query implies: its plain text terms,
/// labels in their in-body `#tag` form, and link targets — what a result's
/// content actually matched on. Shared by the telescope preview and the
/// editor's arrive-from-query emphasis.
pub fn emphasis_needles(query: &str) -> Vec<String> {
    use kimun_core::FilterKind;
    let terms = kimun_core::SearchTerms::from_query_string(query);
    let lowered = |kind| {
        terms
            .of_kind(kind, false)
            .filter_map(|f| f.text())
            .map(str::to_lowercase)
    };
    let mut needles: Vec<String> = lowered(FilterKind::Text)
        .chain(
            // A wildcard label names no text to find, so it gives no needle.
            terms
                .of_kind(FilterKind::Label, false)
                .filter_map(|f| f.as_label())
                .filter(|l| !l.wildcard)
                .map(|l| format!("#{}", l.name)),
        )
        .chain(lowered(FilterKind::LinksTo))
        .chain(lowered(FilterKind::LinkedFrom))
        .filter(|t| !t.is_empty() && !t.contains('{'))
        .collect();
    needles.sort_unstable();
    needles.dedup();
    needles
}

/// The one-line reason for the query's parse problem, if any — surfaced in
/// the FIND header. The lenient grammar's only real error is an unterminated
/// quote.
pub fn error_reason(query: &str) -> Option<&'static str> {
    kimun_core::toolkit::query_has_unterminated_quote(query).then_some("open quote")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_reason_only_for_unterminated() {
        assert_eq!(error_reason(r#"a "open"#), Some("open quote"));
        assert_eq!(error_reason(r#"a "closed""#), None);
    }

    #[test]
    fn only_an_exact_label_gives_a_needle() {
        assert_eq!(
            emphasis_needles(r#"#Sub #sub/* #"a*b""#),
            vec!["#a*b", "#sub"]
        );
    }
}
