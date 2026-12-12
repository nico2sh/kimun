//! The FTS5 `MATCH` expressions of a search: the result-set branches for
//! plain and `@` terms, and the scoring expression ranked by `bm25()`.

use super::search_filter::{Filter, FilterKind, MatchMode, SCORED_KINDS};
use super::search_terms::SearchTerms;
use super::{search_base_sql, RowKind};
use crate::nfs::synonyms::Synonyms;
use crate::note::stemming::stem_term;

/// Free-text + breadcrumb FTS branches. Content (the `{path breadcrumb text keywords}`
/// column set) and breadcrumb (heading-path column) are *separate* INTERSECT
/// branches, each a column-filtered `MATCH` on the FTS5 table. Within each
/// branch, the positive `MATCH` is ANDed with `NOT IN` subqueries for that
/// field's exclusions (a subquery is used uniformly rather than inline `NOT`).
pub(super) fn add_fts_query(
    s: &SearchTerms,
    synonyms: &Synonyms,
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
) {
    add_fts_field_query(
        positive_match(
            &filters_of(s, FilterKind::Text, false),
            TERMS_TARGET,
            true,
            synonyms,
        ),
        &filters_of(s, FilterKind::Text, true),
        EXCLUDED_TERMS_TARGET,
        var_num,
        params,
        queries,
    );
    add_fts_field_query(
        positive_match(
            &filters_of(s, FilterKind::Heading, false),
            BREADCRUMB_TARGET,
            false,
            synonyms,
        ),
        &filters_of(s, FilterKind::Heading, true),
        BREADCRUMB_TARGET,
        var_num,
        params,
        queries,
    );
}

/// The positive `MATCH` expression of one FTS branch: all terms space-joined
/// (an implicit AND) under a column filter. `None` without positive terms.
fn positive_match(
    positives: &[&Filter],
    match_target: &str,
    stems: bool,
    synonyms: &Synonyms,
) -> Option<String> {
    if positives.is_empty() {
        return None;
    }
    if !stems {
        return Some(format!(
            "{} : ({})",
            match_target,
            positives
                .iter()
                .map(|f| fts5_filter(f))
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    // Each term also matches through its English and Spanish stems. A prefix
    // term (`thrott*`) is a prefix of the written word, not of a stem, so it
    // keeps only its exact form and gets no synonyms. Every synonym of a term
    // adds its alternatives to the same group, so the term stays one AND
    // clause. A multi-word synonym is a phrase on the exact columns only.
    Some(
        positives
            .iter()
            .map(|f| {
                let t = f.text().unwrap_or_default();
                let mut group = format!("{} : {}", match_target, fts5_filter(f));
                // A lone `*` is `Literal`, but it never had stems either.
                if f.mode() != Some(MatchMode::Prefix) && t != "*" {
                    let mut stems: Vec<String> = Vec::new();
                    let mut add_stems = |word: &str| {
                        for stem in stem_term(word) {
                            if !stem.is_empty() && !stems.contains(&stem) {
                                stems.push(stem);
                            }
                        }
                    };
                    // A literal `"foo*"` searches the word `foo` (the tokenizer
                    // drops the `*`), so its stems and synonyms are those of
                    // `foo`.
                    let word = t.trim_end_matches('*');
                    add_stems(word);
                    for synonym in synonyms.expand(word).iter().skip(1) {
                        group.push_str(&format!(
                            " OR {} : {}",
                            match_target,
                            fts5_quote(synonym, false)
                        ));
                        if synonym.split_whitespace().nth(1).is_none() {
                            add_stems(synonym);
                        }
                    }
                    for stem in stems {
                        group.push_str(&format!(" OR stemmed : {}", fts5_quote(&stem, false)));
                    }
                }
                format!("({group})")
            })
            .collect::<Vec<_>>()
            .join(" AND "),
    )
}

/// Column filter of the plain-term branch.
const TERMS_TARGET: &str = "{path breadcrumb text keywords}";
/// Column filter of an excluded plain term (`-word`): the note's own words,
/// never the card words in `keywords`. The exclusion also reads section rows
/// only (see [`add_fts_field_query`]).
const EXCLUDED_TERMS_TARGET: &str = "{path breadcrumb text}";
/// Column filter of the `@` branch.
const BREADCRUMB_TARGET: &str = "breadcrumb";

/// The FTS column filter of a scored filter kind (see [`SCORED_KINDS`]).
fn scored_target(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::Text => TERMS_TARGET,
        FilterKind::Heading => BREADCRUMB_TARGET,
        _ => unreachable!("{kind:?} is not a scored kind"),
    }
}

/// The scoring expression: the positive expressions of the plain-term and
/// `@` branches, built by the same [`positive_match`] as the result set.
pub(super) fn scoring_match_expression(s: &SearchTerms, synonyms: &Synonyms) -> Option<String> {
    let groups: Vec<String> = SCORED_KINDS
        .iter()
        .filter_map(|&(kind, stems)| {
            positive_match(
                &filters_of(s, kind, false),
                scored_target(kind),
                stems,
                synonyms,
            )
        })
        .map(|g| format!("({g})"))
        .collect();
    if groups.is_empty() {
        None
    } else {
        Some(groups.join(" OR "))
    }
}

/// Emits one FTS branch: a positive `MATCH` (all positive terms
/// space-joined into one column-filtered query) ANDed with one `NOT IN`
/// subquery per excluded term. `match_target` is the column filter of the
/// excluded terms: `{path breadcrumb text}` for plain terms, `breadcrumb`
/// for headings. An excluded term reads section rows only, so a word that
/// is only in the note's card never excludes the note. Pure-exclusion (no
/// positives) drops the leading `MATCH`.
fn add_fts_field_query(
    positive: Option<String>,
    excludeds: &[&Filter],
    match_target: &str,
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
) {
    if positive.is_none() && excludeds.is_empty() {
        return;
    }

    let mut conditions: Vec<String> = vec![];

    if let Some(expr) = positive {
        conditions.push(format!("notesContent MATCH ?{}", var_num));
        params.push(expr);
        *var_num += 1;
    }

    for term in excludeds {
        conditions.push(format!(
            "notes.path NOT IN (SELECT DISTINCT notesContent.path FROM notesContent WHERE notesContent MATCH ?{} AND notesContent.kind = '{section}')",
            var_num,
            section = RowKind::Section.as_str(),
        ));
        params.push(format!("{} : ({})", match_target, fts5_filter(term)));
        *var_num += 1;
    }

    queries.push(format!(
        "{} WHERE {}",
        search_base_sql(),
        conditions.join(" AND ")
    ));
}

/// Wraps a user-supplied FTS5 term in double quotes so SQLite treats it
/// as a literal phrase, neutralising any FTS5 metacharacters the user
/// may have typed (`(`, `)`, `"`, `:`, etc.) that would otherwise cause
/// SQLite to reject the query at runtime. A `*` inside the quotes is
/// literal. Only a prefix term (`prefix`, from [`MatchMode::Prefix`])
/// passes its one trailing `*` through as the FTS5 prefix operator
/// (`"foo"*`).
fn fts5_quote(term: &str, prefix: bool) -> String {
    let (body, star) = match term.strip_suffix('*') {
        Some(b) if prefix => (b, "*"),
        _ => (term, ""),
    };
    let escaped = body.replace('"', "\"\"");
    format!("\"{}\"{}", escaped, star)
}

/// A full-text or `@` filter as an FTS5 term: its text, a prefix only in
/// [`MatchMode::Prefix`].
fn fts5_filter(f: &Filter) -> String {
    fts5_quote(
        f.text().unwrap_or_default(),
        f.mode() == Some(MatchMode::Prefix),
    )
}

/// The full-text or `@` filters of `s` that are negated or not.
fn filters_of(s: &SearchTerms, kind: FilterKind, negated: bool) -> Vec<&Filter> {
    s.of_kind(kind, negated).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_ranked_agrees_with_the_scoring_expression() {
        for q in [
            "widget",
            "#work widget",
            "@heading",
            "#work",
            "<plan %due",
            "widget or:title",
            "-foo",
            "-@x",
            "a \"open",
            "\"foo*\"",
            "^title",
            "=plan /work",
            "",
            "%k=v widget",
        ] {
            let st = SearchTerms::from_query_string(q);
            let scored = scoring_match_expression(&st, &Synonyms::default()).is_some();
            assert_eq!(st.is_ranked(), st.order_by().is_empty() && scored, "{q:?}");
        }
    }

    #[test]
    fn only_positive_text_and_heading_filters_are_ranked() {
        assert!(!SearchTerms::from_query_string("-foo").is_ranked());
        assert!(SearchTerms::from_query_string("a \"open").is_ranked());
    }
}
