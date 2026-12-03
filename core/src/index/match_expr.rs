//! The FTS5 `MATCH` expressions of a search: the result-set branches for
//! plain and `@` terms, and the scoring expression ranked by `bm25()`.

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
        positive_match(&s.terms, TERMS_TARGET, true, synonyms),
        &s.excluded_terms,
        EXCLUDED_TERMS_TARGET,
        var_num,
        params,
        queries,
    );
    add_fts_field_query(
        positive_match(&s.breadcrumb, BREADCRUMB_TARGET, false, synonyms),
        &s.excluded_breadcrumb,
        BREADCRUMB_TARGET,
        var_num,
        params,
        queries,
    );
}

/// The positive `MATCH` expression of one FTS branch: all terms space-joined
/// (an implicit AND) under a column filter. `None` without positive terms.
fn positive_match(
    positives: &[String],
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
                .map(|t| fts5_quote(t))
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
            .map(|t| {
                let mut group = format!("{} : {}", match_target, fts5_quote(t));
                if !t.ends_with('*') {
                    let mut stems: Vec<String> = Vec::new();
                    let mut add_stems = |word: &str| {
                        for stem in stem_term(word) {
                            if !stem.is_empty() && !stems.contains(&stem) {
                                stems.push(stem);
                            }
                        }
                    };
                    add_stems(t);
                    for synonym in synonyms.expand(t).iter().skip(1) {
                        group.push_str(&format!(" OR {} : {}", match_target, fts5_quote(synonym)));
                        if synonym.split_whitespace().nth(1).is_none() {
                            add_stems(synonym);
                        }
                    }
                    for stem in stems {
                        group.push_str(&format!(" OR stemmed : {}", fts5_quote(&stem)));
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

/// The scoring expression: the positive expressions of the plain-term and
/// `@` branches, built by the same [`positive_match`] as the result set.
pub(super) fn scoring_match_expression(s: &SearchTerms, synonyms: &Synonyms) -> Option<String> {
    let groups: Vec<String> = [
        positive_match(&s.terms, TERMS_TARGET, true, synonyms),
        positive_match(&s.breadcrumb, BREADCRUMB_TARGET, false, synonyms),
    ]
    .into_iter()
    .flatten()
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
    excludeds: &[String],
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
        params.push(format!("{} : ({})", match_target, fts5_quote(term)));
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
/// SQLite to reject the query at runtime. A single trailing `*` is the
/// exception: it passes through as the FTS5 prefix operator (`"foo"*`).
fn fts5_quote(term: &str) -> String {
    // FTS5 prefix syntax is `"foo"*`; a `*` inside the quotes is a literal.
    let (body, prefix) = match term.strip_suffix('*') {
        Some(b) if !b.is_empty() => (b, "*"),
        _ => (term, ""),
    };
    let escaped = body.replace('"', "\"\"");
    format!("\"{}\"{}", escaped, prefix)
}
