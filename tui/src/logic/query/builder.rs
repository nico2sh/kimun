//! The query builder's model, toolkit-free: a query as a list of typed rows
//! (a tag, a folder, a property …) and a sort, that turns into a query string
//! and back. It is a view over [`SearchTerms`]: parsing and writing are core's
//! (`from_query_string`, `to_query_string`), so quoting and the operator
//! vocabulary live in one place. What this adds is the row shape a form can
//! edit, and that nothing is lost on the way through: whatever a row can't
//! express is a [`RowKind::Raw`] row, written back as it was.
//!
//! The sort is the query's own order directive, read and written with the
//! helpers of [`crate::logic::sort`] — the same ones the sort dialog uses.

use kimun_core::{
    Filter, FilterKind, LabelFilter, PropertyFilter, PropertyOp, PropertyTest, SearchTerms,
};

use crate::logic::sort::{SortField, SortOrder, directive_of_terms, query_with_sort};

/// What a row asks of a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// Full-text: the note contains the words.
    Text,
    /// The note's file name matches (`=`).
    Name,
    /// A section heading matches (`@`).
    Heading,
    /// The note's path matches, a folder or part of one (`/`).
    Folder,
    /// The note has the tag (`#`).
    Tag,
    /// The note links to the named one (`<`).
    LinksTo,
    /// The note is linked from the named one (`>`).
    LinkedFrom,
    /// A property test (`%`).
    Property,
    /// Query text no other row expresses, kept as written.
    Raw,
}

impl RowKind {
    /// Every kind, in the order a type picker lists them.
    pub const ALL: [RowKind; 9] = [
        RowKind::Text,
        RowKind::Name,
        RowKind::Heading,
        RowKind::Folder,
        RowKind::Tag,
        RowKind::LinksTo,
        RowKind::LinkedFrom,
        RowKind::Property,
        RowKind::Raw,
    ];

    /// The kind's name in a picker.
    pub fn label(self) -> &'static str {
        match self {
            RowKind::Text => "Text",
            RowKind::Name => "Note name",
            RowKind::Heading => "Heading",
            RowKind::Folder => "Folder",
            RowKind::Tag => "Tag",
            RowKind::LinksTo => "Links to",
            RowKind::LinkedFrom => "Linked from",
            RowKind::Property => "Property",
            RowKind::Raw => "Raw",
        }
    }

    /// What the row's value field asks for, said in the field itself: the
    /// rule a user would otherwise have to know (phrases need quotes, a tag
    /// has no `#`).
    pub fn hint(self) -> &'static str {
        match self {
            RowKind::Text => "words, or \"a phrase\"",
            RowKind::Name => "part of a note's name",
            RowKind::Heading => "heading text",
            RowKind::Folder => "folder path",
            RowKind::Tag => "tag name",
            RowKind::LinksTo => "note they link to",
            RowKind::LinkedFrom => "note that links to them",
            RowKind::Property => "value",
            RowKind::Raw => "as written in the query",
        }
    }

    /// Whether the row can be turned into "must not" (a raw row is as written).
    pub fn can_exclude(self) -> bool {
        self != RowKind::Raw
    }
}

/// One condition of the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuilderRow {
    pub kind: RowKind,
    /// "Must not": the note must *not* match (`-`). Ignored by a raw row,
    /// which is written as it is ([`RowKind::can_exclude`]).
    pub exclude: bool,
    /// What is matched: the text, name, folder, tag or note. A property's
    /// value. The whole text of a raw row.
    pub value: String,
    /// A property's key. Unused by the other kinds.
    pub key: String,
    /// A property's comparison; `None` is "has the property", with no value.
    pub op: Option<PropertyOp>,
}

impl BuilderRow {
    /// An empty row of `kind`.
    pub fn new(kind: RowKind) -> Self {
        Self {
            kind,
            exclude: false,
            value: String::new(),
            key: String::new(),
            op: (kind == RowKind::Property).then_some(PropertyOp::Eq),
        }
    }

    /// A row of `kind` holding `value`.
    pub fn with_value(kind: RowKind, value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            ..Self::new(kind)
        }
    }

    /// The row for the stored label `label`, picked from a list of the
    /// vault's tags: a Tag row, or a raw row when the label holds a `*`,
    /// which a Tag row would read as a wildcard. The row finds only that
    /// label.
    pub fn for_label(label: &str, exclude: bool) -> Self {
        label_row(&LabelFilter::exact(label), exclude)
    }

    /// Whether the user started the row and the query leaves it out: it is
    /// not complete, and not just untouched.
    pub fn is_left_out(&self) -> bool {
        !self.is_complete() && !self.is_blank()
    }

    /// Whether the user has typed nothing in the row (an untouched row).
    pub fn is_blank(&self) -> bool {
        self.key.trim().is_empty() && self.value.trim().is_empty()
    }

    /// Whether the row says enough to be part of the query: a value the syntax
    /// can write, and for a property a key (and a value, unless it only asks
    /// for the property).
    /// Incomplete rows stay on screen and are left out of the query.
    pub fn is_complete(&self) -> bool {
        match self.kind {
            // What core accepts as a filter, so a row never counts as
            // complete and then writes nothing (a multi-line key).
            RowKind::Property => self.property_filter().is_some() && can_be_written(&self.value),
            // As written by the user: the query's own tokens.
            RowKind::Raw => !self.value.trim().is_empty(),
            RowKind::Tag => {
                let name = tag_name(&self.value);
                !name.is_empty() && can_be_written(&name)
            }
            RowKind::Text => text_terms(&self.value).is_some_and(|words| {
                !words.is_empty() && words.iter().all(|(w, _)| can_be_written(w))
            }),
            _ => !self.value.trim().is_empty() && can_be_written(&self.value),
        }
    }

    /// The property filter a property row stands for.
    fn property_filter(&self) -> Option<PropertyFilter> {
        match self.op {
            None => PropertyFilter::exists(&self.key),
            Some(op) => PropertyFilter::compare(&self.key, op, &self.value),
        }
    }
}

/// The full-text terms a Text row's `value` says, read with the query's own
/// lexer (`lex_query`): a quoted bare term gives the phrase inside its
/// quotes, as written (an empty phrase gives nothing). Any other token gives
/// its whole text, because a Text row's prefixes are literal (`#draft` here
/// is text, not a tag). Each term comes with its quoted flag, because a
/// quoted trailing `*` is literal. `None` for a quote that never closes: the
/// parser would drop what follows.
fn text_terms(value: &str) -> Option<Vec<(String, bool)>> {
    let mut terms = Vec::new();
    for token in kimun_core::toolkit::lex_query(value) {
        if token.unterminated {
            return None;
        }
        if token.field == kimun_core::toolkit::QueryField::Term && !token.negated && token.quoted {
            if !token.value.is_empty() {
                terms.push((value[token.value].to_string(), true));
            }
        } else {
            terms.push((value[token.span].to_string(), false));
        }
    }
    Some(terms)
}

/// A Text filter as a Text row shows it: quoted when [`text_terms`] would
/// not read it back as itself, or when the filter is a literal trailing `*`
/// that only quotes keep literal. The first case is a phrase (it holds
/// whitespace), a term that starts with a quote of its own, and a term that
/// the lexer cuts in a different way, such as a prefix with an open quote
/// (`#"abc`) or a quoted value with text after it (`#"x"y`).
fn text_row_value(filter: &Filter) -> String {
    let term = filter.text().unwrap_or_default();
    let reads_back =
        text_terms(term).is_some_and(|terms| matches!(terms.as_slice(), [(t, _)] if t == term));
    if !reads_back || filter.needs_quotes_to_stay_literal() {
        let q = if term.contains('"') { '\'' } else { '"' };
        format!("{q}{term}{q}")
    } else {
        term.to_string()
    }
}

/// A Tag row's value as the tag it names: the writer adds the `#`, so one
/// typed (`#draft`) is dropped, and the parser reads a tag in lowercase.
fn tag_name(value: &str) -> String {
    value
        .trim()
        .trim_start_matches(|c: char| c == '#' || c.is_whitespace())
        .trim_end()
        .to_lowercase()
}

/// Whether the query syntax can write `value`: a quoted value ends at the
/// first quote of its own kind, so one that holds both `"` and `'` has no
/// spelling. The row is left out instead of writing a different query.
fn can_be_written(value: &str) -> bool {
    !(value.contains('"') && value.contains('\''))
}

/// The comparisons a property row offers, `None` (has the property) first.
pub const PROPERTY_OPS: [Option<PropertyOp>; 7] = [
    None,
    Some(PropertyOp::Eq),
    Some(PropertyOp::Ne),
    Some(PropertyOp::Lt),
    Some(PropertyOp::Le),
    Some(PropertyOp::Gt),
    Some(PropertyOp::Ge),
];

/// A comparison's name in a picker; `None` is "has the property".
pub fn property_op_label(op: Option<PropertyOp>) -> &'static str {
    match op {
        None => "exists",
        Some(PropertyOp::Eq) => "=",
        Some(PropertyOp::Ne) => "≠",
        Some(PropertyOp::Lt) => "<",
        Some(PropertyOp::Le) => "≤",
        Some(PropertyOp::Gt) => ">",
        Some(PropertyOp::Ge) => "≥",
    }
}

/// What a comparison says in words, for a tooltip: the symbols (`≠`, `≤`) are
/// quick to read for some and not for others.
pub fn property_op_name(op: Option<PropertyOp>) -> &'static str {
    match op {
        None => "the property exists",
        Some(PropertyOp::Eq) => "equals",
        Some(PropertyOp::Ne) => "does not equal",
        Some(PropertyOp::Lt) => "is less than",
        Some(PropertyOp::Le) => "is less than or equal to",
        Some(PropertyOp::Gt) => "is greater than",
        Some(PropertyOp::Ge) => "is greater than or equal to",
    }
}

/// A query as rows and a sort.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BuilderModel {
    pub rows: Vec<BuilderRow>,
    /// How the results are ordered; `None` leaves the default order.
    pub sort: Option<(SortField, SortOrder)>,
}

impl BuilderModel {
    /// The rows of `query`. Every part of it is kept: what has no row of its
    /// own (a token the parser can't use, a second sort, a property value or
    /// a label with a literal `*`) becomes a raw row.
    pub fn from_query(query: &str) -> Self {
        let terms = SearchTerms::from_query_string(query);
        let mut rows = Vec::new();
        // A literal `@"tas*"` has no Heading row: a form's `*` is a prefix.
        // It stays raw, as a label with a literal `*` does.
        let texts = |kind, negated| -> Vec<String> {
            terms
                .of_kind(kind, negated)
                .filter(|f| !f.needs_quotes_to_stay_literal())
                .filter_map(|f| f.text())
                .map(str::to_string)
                .collect()
        };
        {
            let shown = |negated| -> Vec<String> {
                terms
                    .of_kind(FilterKind::Text, negated)
                    .map(text_row_value)
                    .collect()
            };
            valued(&mut rows, RowKind::Text, &shown(false), &shown(true));
        }
        for (row_kind, kind) in [
            (RowKind::Name, FilterKind::Name),
            (RowKind::Heading, FilterKind::Heading),
            (RowKind::Folder, FilterKind::Path),
        ] {
            valued(&mut rows, row_kind, &texts(kind, false), &texts(kind, true));
        }
        for negated in [false, true] {
            rows.extend(
                terms
                    .of_kind(FilterKind::Heading, negated)
                    .filter(|f| f.needs_quotes_to_stay_literal())
                    .map(|f| raw_row(SearchTerms::new([f.clone()], vec![], vec![]))),
            );
        }
        for exclude in [false, true] {
            rows.extend(
                terms
                    .of_kind(FilterKind::Label, exclude)
                    .filter_map(|f| f.as_label())
                    .map(|label| label_row(label, exclude)),
            );
        }
        for (row_kind, kind) in [
            (RowKind::LinksTo, FilterKind::LinksTo),
            (RowKind::LinkedFrom, FilterKind::LinkedFrom),
        ] {
            valued(&mut rows, row_kind, &texts(kind, false), &texts(kind, true));
        }
        for exclude in [false, true] {
            rows.extend(
                terms
                    .of_kind(FilterKind::Property, exclude)
                    .filter_map(|f| f.as_property())
                    .map(|filter| property_row(filter, exclude)),
            );
        }
        // The first sort is the sort control's; any further one has no place
        // in a form, so it is kept as written.
        for extra in terms.order_by().iter().skip(1) {
            rows.push(raw_row(SearchTerms::new([], vec![extra.clone()], vec![])));
        }
        rows.extend(
            terms
                .unparsed()
                .iter()
                .map(|raw| BuilderRow::with_value(RowKind::Raw, raw.clone())),
        );
        Self {
            rows,
            sort: directive_of_terms(&terms),
        }
    }

    /// The terms the complete rows stand for, but for the raw rows.
    fn terms(&self) -> SearchTerms {
        let mut filters = Vec::new();
        for row in self.rows.iter().filter(|r| r.is_complete()) {
            let kind = match row.kind {
                RowKind::Property => {
                    filters.extend(
                        row.property_filter()
                            .map(|filter| Filter::property(filter, row.exclude)),
                    );
                    continue;
                }
                RowKind::Tag => {
                    let filter = LabelFilter::from_term(&tag_name(&row.value));
                    filters.push(Filter::label(filter, row.exclude));
                    continue;
                }
                RowKind::Text => FilterKind::Text,
                RowKind::Name => FilterKind::Name,
                RowKind::Heading => FilterKind::Heading,
                RowKind::Folder => FilterKind::Path,
                RowKind::LinksTo => FilterKind::LinksTo,
                RowKind::LinkedFrom => FilterKind::LinkedFrom,
                // Written after the sort, as they were (see `to_query`).
                RowKind::Raw => continue,
            };
            let values = if row.kind == RowKind::Text {
                text_terms(&row.value).unwrap_or_default()
            } else {
                vec![(row.value.trim().to_string(), false)]
            };
            filters.extend(
                values
                    .iter()
                    .filter_map(|(v, quoted)| Filter::parse(kind, row.exclude, v, *quoted)),
            );
        }
        SearchTerms::new(filters, vec![], vec![])
    }

    /// The query the complete rows and the sort say. The raw rows come last,
    /// as written: setting the sort strips every order directive from the
    /// text it is given, so a raw second sort must be added after it. A raw
    /// row with an unterminated quote goes last of all, since the quote runs
    /// to the end of the query and would swallow what follows it. A raw sort
    /// directive stays in effect (it is on screen, to edit or remove) even
    /// when the sort control is cleared.
    pub fn to_query(&self) -> String {
        let text = self.terms().to_query_string();
        let text = match &self.sort {
            Some((field, order)) => query_with_sort(&text, field, *order).unwrap_or(text),
            None => text,
        };
        let (open, closed): (Vec<&str>, Vec<&str>) = self
            .rows
            .iter()
            .filter(|r| r.kind == RowKind::Raw && r.is_complete())
            .map(|r| r.value.trim())
            .partition(|v| kimun_core::toolkit::query_has_unterminated_quote(v));
        std::iter::once(text.as_str())
            .chain(closed)
            .chain(open)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// How many rows are left out of the query for being incomplete.
    pub fn incomplete(&self) -> usize {
        self.rows.iter().filter(|r| !r.is_complete()).count()
    }

    /// How many rows are incomplete but not empty: a row the user started
    /// and left unfinished. An untouched empty row (the one a fresh builder
    /// offers) is not a warning.
    pub fn unfinished(&self) -> usize {
        self.rows.iter().filter(|r| r.is_left_out()).count()
    }
}

/// Pushes one row of `kind` for each value: the `include` ones, then the
/// `exclude` ones as excluded rows.
fn valued(rows: &mut Vec<BuilderRow>, kind: RowKind, include: &[String], exclude: &[String]) {
    for (values, exclude) in [(include, false), (exclude, true)] {
        rows.extend(values.iter().map(|v| BuilderRow {
            exclude,
            ..BuilderRow::with_value(kind, v.clone())
        }));
    }
}

/// A raw row holding `terms` as the query writes them.
fn raw_row(terms: SearchTerms) -> BuilderRow {
    BuilderRow::with_value(RowKind::Raw, terms.to_query_string())
}

/// The row for a label filter. A literal `*` in a label (a quoted one) is
/// not a form value — a form's `*` is a wildcard — so that filter stays raw.
fn label_row(filter: &LabelFilter, exclude: bool) -> BuilderRow {
    if filter.wildcard || !filter.name.contains('*') {
        return BuilderRow {
            exclude,
            ..BuilderRow::with_value(RowKind::Tag, filter.name.clone())
        };
    }
    raw_row(SearchTerms::new(
        [Filter::label(filter.clone(), exclude)],
        vec![],
        vec![],
    ))
}

/// The row for a property filter. A literal `*` in a value (a quoted one) is
/// not a form value — a form's `*` is a wildcard — so that filter stays raw.
fn property_row(filter: &PropertyFilter, exclude: bool) -> BuilderRow {
    match &filter.test {
        PropertyTest::Exists => BuilderRow {
            exclude,
            key: filter.key.clone(),
            op: None,
            ..BuilderRow::new(RowKind::Property)
        },
        PropertyTest::Compare {
            op,
            value,
            wildcard,
        } if *wildcard || !value.contains('*') => BuilderRow {
            exclude,
            key: filter.key.clone(),
            op: Some(*op),
            value: value.clone(),
            ..BuilderRow::new(RowKind::Property)
        },
        PropertyTest::Compare { .. } => raw_row(SearchTerms::new(
            [Filter::property(filter.clone(), exclude)],
            vec![],
            vec![],
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::sort::directive_of_query;

    #[test]
    fn a_literal_star_text_row_keeps_its_quotes() {
        assert_keeps_meaning("\"foo*\" foo*");
        assert_keeps_meaning("-\"foo*\" -foo*");
    }

    #[test]
    fn a_literal_star_heading_stays_raw() {
        // A form's `*` is a prefix, so a literal one has no Heading row.
        // Raw rows come after the form rows, so the literal comes second.
        assert_keeps_meaning("@tas* @\"tas*\"");
        let m = BuilderModel::from_query("@\"tas*\"");
        assert_eq!(kinds(&m), vec![(RowKind::Raw, false, "@\"tas*\"")]);
    }

    #[test]
    fn repeated_rows_write_as_the_parser_reads_them() {
        // Repeated labels and links collapse, as the parser drops them.
        // Repeated names stay, as the parser keeps them.
        let rows = [
            (RowKind::Tag, "x"),
            (RowKind::Tag, "x"),
            (RowKind::LinksTo, "a"),
            (RowKind::LinksTo, "a"),
            (RowKind::Name, "n"),
            (RowKind::Name, "n"),
        ];
        let model = BuilderModel {
            rows: rows
                .into_iter()
                .map(|(kind, v)| BuilderRow::with_value(kind, v.to_string()))
                .collect(),
            sort: None,
        };
        assert_eq!(model.to_query(), "=n =n #x <a");
    }

    #[test]
    fn a_text_row_reads_tokens_as_the_parser_does() {
        let terms =
            |v: &str| text_terms(v).map(|t| t.into_iter().map(|(w, _)| w).collect::<Vec<_>>());
        assert_eq!(
            terms("#\"a b\" c"),
            Some(vec!["#\"a b\"".to_string(), "c".to_string()])
        );
        assert_eq!(terms("\" a \""), Some(vec![" a ".to_string()]));
        // A prefix is literal in a Text row, so an excluded phrase stays
        // one term, as written.
        assert_eq!(terms("-\"a b\""), Some(vec!["-\"a b\"".to_string()]));
        assert_eq!(terms("\"open"), None);
        assert_eq!(terms("\"\" x"), Some(vec!["x".to_string()]));
        // The quoted flag: a quoted trailing `*` is literal.
        assert_eq!(
            text_terms("\"foo*\" foo*"),
            Some(vec![
                ("foo*".to_string(), true),
                ("foo*".to_string(), false)
            ])
        );
    }

    fn kinds(m: &BuilderModel) -> Vec<(RowKind, bool, &str)> {
        m.rows
            .iter()
            .map(|r| (r.kind, r.exclude, r.value.as_str()))
            .collect()
    }

    /// Rows → query → rows is stable, and the query means what it did.
    fn assert_keeps_meaning(query: &str) {
        let model = BuilderModel::from_query(query);
        let written = model.to_query();
        assert_eq!(
            SearchTerms::from_query_string(&written),
            SearchTerms::from_query_string(query),
            "{query:?} written as {written:?}"
        );
        assert_eq!(BuilderModel::from_query(&written), model, "{query:?}");
    }

    #[test]
    fn each_kind_of_term_gets_its_row() {
        let m = BuilderModel::from_query(
            "meeting -draft =tasks @plan /journal #urgent -#old <spec >index",
        );
        assert_eq!(
            kinds(&m),
            vec![
                (RowKind::Text, false, "meeting"),
                (RowKind::Text, true, "draft"),
                (RowKind::Name, false, "tasks"),
                (RowKind::Heading, false, "plan"),
                (RowKind::Folder, false, "journal"),
                (RowKind::Tag, false, "urgent"),
                (RowKind::Tag, true, "old"),
                (RowKind::LinksTo, false, "spec"),
                (RowKind::LinkedFrom, false, "index"),
            ]
        );
        assert_eq!(m.sort, None);
    }

    #[test]
    fn property_rows_carry_key_comparison_and_value() {
        let m = BuilderModel::from_query("%due %priority>=2 -%status=done");
        let p = |i: usize| {
            (
                m.rows[i].key.as_str(),
                m.rows[i].op,
                m.rows[i].value.as_str(),
            )
        };
        assert_eq!(p(0), ("due", None, ""));
        assert_eq!(p(1), ("priority", Some(PropertyOp::Ge), "2"));
        assert_eq!(p(2), ("status", Some(PropertyOp::Eq), "done"));
        assert!(m.rows[2].exclude);
        assert!(m.rows.iter().all(|r| r.kind == RowKind::Property));
    }

    #[test]
    fn the_sort_is_read_and_written_with_the_sort_helpers() {
        let m = BuilderModel::from_query("#a -^%\"due date\"");
        assert_eq!(
            m.sort,
            Some((
                SortField::Property("due date".into()),
                SortOrder::Descending
            ))
        );
        assert_eq!(m.rows.len(), 1);
        let q = m.to_query();
        assert_eq!(directive_of_query(&q), m.sort);
        assert!(q.starts_with("#a "), "{q}");
        // No sort, no directive.
        let m = BuilderModel::from_query("#a");
        assert_eq!(m.to_query(), "#a");
    }

    #[test]
    fn what_no_row_expresses_is_kept_as_raw() {
        // An unterminated quote, a bare prefix, a second sort, a literal `*`.
        let q = "a # \"open";
        let m = BuilderModel::from_query(q);
        let raw: Vec<&str> = m
            .rows
            .iter()
            .filter(|r| r.kind == RowKind::Raw)
            .map(|r| r.value.as_str())
            .collect();
        assert_eq!(raw, vec!["#", "\"open"]);
        assert_keeps_meaning(q);

        let m = BuilderModel::from_query("a ^title -^file");
        assert_eq!(m.sort, Some((SortField::Title, SortOrder::Ascending)));
        assert_eq!(m.rows.last().map(|r| r.kind), Some(RowKind::Raw));
        assert_keeps_meaning("a ^title -^file");

        // The wildcard one is a property row; the literal one stays raw, and
        // is written after the other filters (they are ANDed, so the order
        // between them means nothing).
        let q = "%name=a*b %name=\"a*b\"";
        let m = BuilderModel::from_query(q);
        assert_eq!(m.rows[0].kind, RowKind::Property, "the wildcard one");
        assert_eq!(m.rows[1].kind, RowKind::Raw, "the literal one");
        assert_keeps_meaning(q);
    }

    #[test]
    fn a_picked_label_with_a_star_finds_only_that_label() {
        let row = BuilderRow::for_label("a*b", true);
        assert_eq!((row.kind, row.exclude), (RowKind::Raw, false));
        let model = BuilderModel {
            rows: vec![row],
            sort: None,
        };
        let terms = SearchTerms::from_query_string(model.to_query());
        assert_eq!(
            terms.filters(),
            [Filter::label(LabelFilter::exact("a*b"), true)]
        );

        let row = BuilderRow::for_label("sub/tag", false);
        assert_eq!((row.kind, row.value.as_str()), (RowKind::Tag, "sub/tag"));
    }

    #[test]
    fn a_literal_star_label_stays_raw_and_a_wildcard_one_is_a_tag_row() {
        // The raw row is written after the other filters (they are ANDed, so
        // the order between them means nothing): the query puts it last too.
        let q = "#sub/* #\"a*b\"";
        let m = BuilderModel::from_query(q);
        assert_eq!(
            kinds(&m),
            vec![
                (RowKind::Tag, false, "sub/*"),
                (RowKind::Raw, false, "#\"a*b\"")
            ]
        );
        assert_keeps_meaning(q);
    }

    #[test]
    fn queries_keep_their_meaning_through_the_rows() {
        for q in [
            "",
            "meeting notes",
            "\"two words\" -\"not this\"",
            "=\"my note\" @\"a heading\" /journal/2024",
            "#finance -#draft",
            "<{note} >{note}",
            "%\"due date\"<2025-01-01 %tags=proj* -%done",
            "x ^title",
            "x -^%rank",
            "a # lk: ^bogus",
            "caf\u{e9} #T\u{e9}l\u{e9}",
        ] {
            assert_keeps_meaning(q);
        }
    }

    #[test]
    fn text_words_are_separate_terms_and_quotes_make_a_phrase() {
        let mut m = BuilderModel::from_query("");
        m.rows
            .push(BuilderRow::with_value(RowKind::Text, "budget meeting"));
        assert_eq!(
            m.to_query(),
            "budget meeting",
            "two terms, as typed in the field"
        );
        m.rows[0].value = "\"budget meeting\"".into();
        assert_eq!(m.to_query(), "\"budget meeting\"");
        // Phrases mixed with words, or several phrases, read as the field does.
        m.rows[0].value = "\"budget meeting\" notes \"a b\"".into();
        assert_eq!(m.to_query(), "\"budget meeting\" notes \"a b\"");
        // A quote that never closes writes nothing (the parser would drop the rest).
        m.rows[0].value = "\"budget".into();
        assert_eq!((m.incomplete(), m.to_query().as_str()), (1, ""));
        // A phrase read from a query keeps its quotes in the row.
        let back = BuilderModel::from_query("\"budget meeting\" -\"old plan\"");
        assert_eq!(back.rows[0].value, "\"budget meeting\"");
        assert_eq!(back.to_query(), "\"budget meeting\" -\"old plan\"");
    }

    #[test]
    fn a_term_with_a_prefix_and_a_quote_survives_the_builder() {
        // Unquoted in the row, these lexed as a filter with an open quote
        // (the row wrote nothing) or as two tokens (`#"x"` and `y`).
        for (query, row) in [
            ("'#\"abc'", "'#\"abc'"),
            ("'-\"abc'", "'-\"abc'"),
            ("\"-'cause\"", "\"-'cause\""),
            ("'%k=\"open'", "'%k=\"open'"),
            ("'#\"x\"y'", "'#\"x\"y'"),
        ] {
            let m = BuilderModel::from_query(query);
            assert_eq!(kinds(&m), vec![(RowKind::Text, false, row)], "{query}");
            assert_keeps_meaning(query);
        }
        // Excluded, the same.
        assert_keeps_meaning("-'#\"abc'");
        // A term that reads back as itself stays unquoted.
        let m = BuilderModel::from_query("'#\"a b\"' -'it\"s' don't");
        assert_eq!(
            kinds(&m),
            vec![
                (RowKind::Text, false, "#\"a b\""),
                (RowKind::Text, false, "don't"),
                (RowKind::Text, true, "it\"s"),
            ]
        );
        assert_keeps_meaning("'#\"a b\"' -'it\"s' don't");
    }

    #[test]
    fn a_hash_typed_in_a_tag_row_is_not_doubled() {
        let mut m = BuilderModel::from_query("");
        m.rows.push(BuilderRow::with_value(RowKind::Tag, "#Draft"));
        assert_eq!(m.to_query(), "#draft");
        m.rows[0].value = "#".into();
        assert_eq!(m.to_query(), "", "a bare # names no tag");
        assert!(m.rows[0].is_left_out());
    }

    #[test]
    fn every_comparison_has_a_name_in_words() {
        for op in PROPERTY_OPS {
            assert!(property_op_name(op).len() > property_op_label(op).len());
        }
    }

    #[test]
    fn a_tag_with_both_quote_kinds_is_left_out_and_hashes_after_spaces_go() {
        let mut m = BuilderModel::from_query("");
        m.rows.push(BuilderRow::with_value(RowKind::Tag, "a\"b'c"));
        assert!(m.rows[0].is_left_out());
        assert_eq!(m.to_query(), "");
        m.rows[0].value = "# #x".into();
        assert_eq!(m.to_query(), "#x", "no second # survives a space");
        m.rows[0].value = "# #".into();
        assert!(m.rows[0].is_left_out(), "only hashes name no tag");
    }

    #[test]
    fn every_kind_has_a_hint() {
        for kind in RowKind::ALL {
            assert!(!kind.hint().is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn a_term_that_is_itself_quoted_keeps_its_quotes_through_the_row() {
        // `'"x"'` is the literal term `"x"`: it must not come back as `x`.
        let m = BuilderModel::from_query("'\"x\"'");
        assert_eq!(m.rows[0].value, "'\"x\"'");
        assert_eq!(m.to_query(), "'\"x\"'");
    }

    #[test]
    fn a_value_with_both_quote_kinds_is_left_out() {
        let mut m = BuilderModel::from_query("#a");
        m.rows.push(BuilderRow::with_value(RowKind::Text, "a\"b'c"));
        assert_eq!((m.incomplete(), m.unfinished()), (1, 1));
        assert_eq!(m.to_query(), "#a", "nothing broken is written");
        // One kind of quote is fine.
        m.rows[1].value = "it's".into();
        assert_eq!(m.incomplete(), 0);
    }

    #[test]
    fn incomplete_rows_stay_but_are_not_written() {
        let mut m = BuilderModel::from_query("#a");
        m.rows.push(BuilderRow::new(RowKind::Tag));
        m.rows.push(BuilderRow::with_value(RowKind::Text, "   "));
        let mut p = BuilderRow::new(RowKind::Property);
        p.key = "due".into();
        p.op = Some(PropertyOp::Gt); // no value yet
        m.rows.push(p);
        assert_eq!(m.rows.len(), 4);
        assert_eq!(m.incomplete(), 3);
        // The empty Tag row is untouched; the blank-text row is empty too;
        // only the property with a key was started.
        assert_eq!(m.unfinished(), 1);
        assert_eq!(m.to_query(), "#a");
        // Once it says enough, it is part of the query.
        m.rows[3].value = "2025-01-01".into();
        assert_eq!(m.to_query(), "#a %due>2025-01-01");
        // A property with no comparison only needs its key.
        m.rows[3].op = None;
        m.rows[3].value.clear();
        assert_eq!(m.to_query(), "#a %due");
    }

    #[test]
    fn rows_built_by_hand_write_what_typing_would() {
        let mut m = BuilderModel::default();
        m.rows
            .push(BuilderRow::with_value(RowKind::Tag, " Urgent "));
        m.rows.push(BuilderRow {
            exclude: true,
            ..BuilderRow::with_value(RowKind::Name, "my note")
        });
        m.rows
            .push(BuilderRow::with_value(RowKind::LinksTo, "{note}"));
        m.rows.push(BuilderRow {
            key: "Due Date".into(),
            value: "2025-01-01".into(),
            op: Some(PropertyOp::Lt),
            ..BuilderRow::new(RowKind::Property)
        });
        m.sort = Some((SortField::Title, SortOrder::Ascending));
        let q = m.to_query();
        assert_eq!(
            SearchTerms::from_query_string(&q),
            SearchTerms::from_query_string(
                "#urgent -=\"my note\" <{note} %\"due date\"<2025-01-01 or:title"
            )
        );
        assert!(!RowKind::Raw.can_exclude() && RowKind::Tag.can_exclude());
    }

    #[test]
    fn a_blank_property_sort_is_left_out() {
        let mut m = BuilderModel::from_query("#a");
        m.sort = Some((SortField::Property(String::new()), SortOrder::Ascending));
        assert_eq!(m.to_query(), "#a");
    }

    #[test]
    fn a_property_row_is_complete_only_when_core_accepts_it() {
        let mut p = BuilderRow::new(RowKind::Property);
        p.key = "due\nbad".into();
        p.op = None;
        assert!(!p.is_complete(), "a multi-line key can't be a property");
        let mut m = BuilderModel::default();
        m.rows.push(p);
        assert_eq!((m.incomplete(), m.to_query().as_str()), (1, ""));
    }

    #[test]
    fn an_unterminated_quote_is_written_after_the_other_raw_rows() {
        let mut m = BuilderModel::from_query("a \"open");
        m.rows.push(BuilderRow::with_value(RowKind::Raw, "#"));
        assert_eq!(m.to_query(), "a # \"open");
        assert_keeps_meaning(&m.to_query());
    }

    #[test]
    fn a_raw_sort_stays_in_effect_when_the_sort_control_is_cleared() {
        let mut m = BuilderModel::from_query("a ^title -^file");
        m.sort = None;
        assert_eq!(m.to_query(), "a -^file");
    }
}
