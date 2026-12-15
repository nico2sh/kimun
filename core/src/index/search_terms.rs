use std::vec;

#[cfg(any(test, feature = "toolkit"))]
use super::query_lexer::QueryToken;
use super::query_lexer::{
    lex_query, quoted_len, token_head, QueryField, OPERATOR_CHARS, ORDER_CHAR, ORDER_LETTER,
};
use super::search_filter::{Filter, FilterKind, FilterValue, SCORED_KINDS};
use crate::note::properties::{search_form, search_key};

/// `s` without one pair of matching surrounding quotes.
fn unquote(s: &str) -> &str {
    ['"', '\'']
        .into_iter()
        .find_map(|q| s.strip_prefix(q).and_then(|r| r.strip_suffix(q)))
        .unwrap_or(s)
}

/// A parsed `or:`/`^` order directive: the column to sort by together with
/// its direction. Produced by the query parser when it encounters an order
/// token; [`OrderField`] is the direction-free counterpart used by callers
/// that carry the asc/desc choice separately.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderBy {
    /// Sort by note title. `asc` is `true` for ascending, `false` for
    /// descending.
    Title {
        /// `true` to sort ascending, `false` to sort descending.
        asc: bool,
    },
    /// Sort by filename. `asc` is `true` for ascending, `false` for
    /// descending.
    FileName {
        /// `true` to sort ascending, `false` to sort descending.
        asc: bool,
    },
    /// Sort by a frontmatter property (`or:prop:key` / `or:%key`). Notes
    /// without it sort last in either direction.
    Property {
        /// Lowercased property key.
        key: String,
        /// `true` to sort ascending, `false` to sort descending.
        asc: bool,
    },
}

impl OrderBy {
    /// The column and direction (`true` for ascending).
    pub fn field(&self) -> (OrderField, bool) {
        match self {
            OrderBy::Title { asc } => (OrderField::Title, *asc),
            OrderBy::FileName { asc } => (OrderField::FileName, *asc),
            OrderBy::Property { key, asc } => (OrderField::Property(key.clone()), *asc),
        }
    }

    fn from_term(term: &str, asc: bool) -> Option<Self> {
        if let Some(key) = term
            .strip_prefix("prop:")
            .or_else(|| term.strip_prefix('%'))
        {
            return search_key(unquote(key)).map(|key| OrderBy::Property { key, asc });
        }
        match term {
            "f" => Some(OrderBy::FileName { asc }),
            "file" => Some(OrderBy::FileName { asc }),
            "filename" => Some(OrderBy::FileName { asc }),
            "t" => Some(OrderBy::Title { asc }),
            "title" => Some(OrderBy::Title { asc }),
            _ => None,
        }
    }
}

/// The field a query can be ordered by. The asc/desc choice is carried
/// separately by callers; this names only the column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderField {
    /// Order results by note title.
    Title,
    /// Order results by filename.
    FileName,
    /// Order results by a frontmatter property, the key as the user wrote
    /// it; [`with_order_directive`] quotes it when needed.
    Property(String),
}

/// Comparison operator of a `prop:key<op>value` filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PropertyOp {
    /// `=` — equal; on a list, "contains this item".
    Eq,
    /// `!=` — has the property but no value equal to this one.
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
}

impl PropertyOp {
    /// The SQL comparison operator.
    pub(crate) fn sql(self) -> &'static str {
        match self {
            PropertyOp::Eq => "=",
            PropertyOp::Ne => "!=",
            PropertyOp::Lt => "<",
            PropertyOp::Le => "<=",
            PropertyOp::Gt => ">",
            PropertyOp::Ge => ">=",
        }
    }
}

/// What a `prop:` filter asks of a property.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PropertyTest {
    /// A bare key (`%due`): the note has the property, whatever its value —
    /// including none (YAML `due:`) or an empty list.
    Exists,
    /// `key<op>value`: a value of the property compares true against `value`
    /// (in `search_form`, without surrounding quotes).
    Compare {
        /// The comparison.
        op: PropertyOp,
        /// The value compared against.
        value: String,
        /// Whether `*` in `value` is a wildcard (for `=` / `!=`): true for an
        /// unquoted value; a quoted one is matched literally (`"***"`).
        wildcard: bool,
    },
}

/// One `lb:` / `#` filter: a label name, matched exactly or, when
/// `wildcard` is set, with each `*` matching any run of characters
/// (`#sub/*`, `#*`). Labels are stored lowercased, so `name` is too.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LabelFilter {
    /// The label name, lowercased, without the `#`.
    pub name: String,
    /// Whether `*` in `name` is a wildcard: true when the term was written
    /// unquoted and holds a `*`. A quoted `*` is literal (`#"a*b"`).
    pub wildcard: bool,
}

impl LabelFilter {
    /// The filter that finds exactly the label `name`, a `*` in it
    /// included.
    pub fn exact(name: impl Into<String>) -> Self {
        Self {
            name: name.into().to_lowercase(),
            wildcard: false,
        }
    }

    /// The filter for an unquoted term typed by a person, as in a form:
    /// a `*` in it is a wildcard. A term with whitespace cannot be written
    /// as an unquoted label, so it stays exact (`big project*`).
    pub fn from_term(term: &str) -> Self {
        let term = term.trim();
        Self {
            name: term.to_lowercase(),
            wildcard: term.contains('*') && !term.contains(char::is_whitespace),
        }
    }

    /// The filter for a term as the query parser read it.
    pub(crate) fn parsed(term: &str, quoted: bool) -> Self {
        if quoted {
            Self::exact(term)
        } else {
            Self::from_term(term)
        }
    }
}

/// The query text that finds exactly the stored label `label`: `#label`,
/// with the name in quotes when it holds whitespace, starts with a quote,
/// or holds a `*` (which unquoted would be a wildcard).
///
/// ```
/// use kimun_core::label_query_term;
/// assert_eq!(label_query_term("sub/tag"), "#sub/tag");
/// assert_eq!(label_query_term("a*b"), "#\"a*b\"");
/// ```
pub fn label_query_term(label: &str) -> String {
    if value_needs_quotes(label) || label.contains('*') {
        format!("#{}", wrap_in_quotes(label))
    } else {
        format!("#{label}")
    }
}

/// One `prop:` / `%` filter: `key<op>value`, or a bare `key` (has the
/// property). Keys and values are in `search_form`: property matching
/// ignores case and accents.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PropertyFilter {
    /// The property key.
    pub key: String,
    /// What the filter asks of the property.
    pub test: PropertyTest,
}

impl PropertyFilter {
    /// The has-property filter for `key`, as typed in a form: `None` when the
    /// key can't be a property (blank, multi-line).
    pub fn exists(key: &str) -> Option<Self> {
        Some(Self {
            key: search_key(key)?,
            test: PropertyTest::Exists,
        })
    }

    /// The filter `key<op>value`, as typed in a form (not as written in a
    /// query, so nothing is quoted): the key and value are put in search form,
    /// and a `*` in the value is a wildcard, as in an unquoted query value.
    /// `None` when the key can't be a property or the value is blank.
    pub fn compare(key: &str, op: PropertyOp, value: &str) -> Option<Self> {
        Self::comparing(search_key(key)?, op, value.trim(), value.contains('*'))
    }

    /// `key<op>value`, the value in search form; `None` when it is blank.
    /// `wildcard` is whether the value was written unquoted with a `*` in it.
    /// The one place a comparison is built, for parsing and for forms.
    fn comparing(key: String, op: PropertyOp, value: &str, wildcard: bool) -> Option<Self> {
        let value = search_form(value);
        (!value.is_empty()).then_some(Self {
            key,
            test: PropertyTest::Compare {
                op,
                value,
                wildcard,
            },
        })
    }

    /// Parses `key<op>value`, or a bare `key` as a has-property filter. The
    /// key runs up to the first `= ! < >`; `None` when the key is empty, or an
    /// operator is present but malformed or has no value.
    pub fn parse(term: &str) -> Option<Self> {
        // A quoted key (`"due date"<x`) may hold any character; otherwise the
        // key runs up to the first operator character.
        let (key, rest) = match quoted_len(term) {
            Some(Some(n)) if term[n..].starts_with(OPERATOR_CHARS) => {
                (unquote(&term[..n]), &term[n..])
            }
            _ => match term.find(OPERATOR_CHARS) {
                Some(at) => (&term[..at], &term[at..]),
                None => {
                    return Some(Self {
                        key: search_key(unquote(term))?,
                        test: PropertyTest::Exists,
                    });
                }
            },
        };
        let key = search_key(key)?;
        let (op, len) = [
            ("!=", PropertyOp::Ne),
            ("<=", PropertyOp::Le),
            (">=", PropertyOp::Ge),
            ("=", PropertyOp::Eq),
            ("<", PropertyOp::Lt),
            (">", PropertyOp::Gt),
        ]
        .into_iter()
        .find_map(|(s, op)| rest.starts_with(s).then_some((op, s.len())))?;
        let raw = rest[len..].trim();
        // `k<>x`, `k==x`: an unquoted value can't start with another
        // operator character — that's a malformed operator, not a value.
        if raw.starts_with(OPERATOR_CHARS) {
            return None;
        }
        let unquoted = unquote(raw);
        let wildcard = unquoted.len() == raw.len() && unquoted.contains('*');
        Self::comparing(key, op, unquoted, wildcard)
    }
}

/// Wrap `term` in the search DSL's quote characters when it needs them, so a
/// multi-word value (e.g. a note name with spaces) is parsed as a single token
/// instead of being split across terms: when it contains whitespace or starts
/// with a quote of its own. Other values are returned unchanged. The quote
/// character is `"`, or `'` for a value containing `"`. Note names can never
/// contain `"` (invalid on Windows/macOS/Linux filesystems alike).
pub fn quote_query_term(term: &str) -> String {
    if value_needs_quotes(term) {
        wrap_in_quotes(term)
    } else {
        term.to_string()
    }
}

/// True if `token` is a bare note-targeting prefix: backlinks, forward
/// links or name match (`<`, `lk:`, `>`, `fwd:`, `=`, `name:`, and their `-`
/// forms) with an empty, unquoted value. Callers may expand it to a
/// current-note target.
#[cfg(any(test, feature = "toolkit"))]
fn is_bare_note_prefix(token: &QueryToken) -> bool {
    matches!(
        token.field,
        QueryField::LinksTo | QueryField::LinkedFrom | QueryField::Name
    ) && token.value.is_empty()
        && !token.quoted
}

/// Return `query` with every bare note-targeting prefix — `<` / `>` / `=`,
/// their long forms `lk:` / `fwd:` / `name:`, and the `-` exclusion variants —
/// expanded to `<prefix><target>`. A prefix is bare when the whole token is
/// exactly the prefix. The tokens are the query lexer's (`lex_query`), so a
/// `<` inside a quoted phrase (`-"x < y"`) is part of that phrase. Everything
/// else, including whitespace, is preserved verbatim, so the result is the
/// same query with only the bare prefixes rewritten.
///
/// This lives in core so the TUI's input-layer sugar (a bare `<` standing for
/// "backlinks of the current note") never re-implements the DSL's
/// tokenization.
#[cfg(any(test, feature = "toolkit"))]
pub fn expand_bare_note_prefixes(query: &str, target: &str) -> String {
    let mut out = String::with_capacity(query.len() + target.len());
    let mut copied = 0;
    for token in lex_query(query) {
        out.push_str(&query[copied..token.span.end]);
        copied = token.span.end;
        if is_bare_note_prefix(&token) {
            out.push_str(target);
        }
    }
    out.push_str(&query[copied..]);
    out
}

/// The tokens of `query` without its order directives, as written, joined
/// with one space. An unterminated token is kept whole. With `directive`,
/// the directive goes at the end, or before the last token when that token
/// is unterminated, so the parser still reads it.
fn without_order_directive(query: &str, directive: Option<&str>) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut open_last = false;
    for token in lex_query(query) {
        // An unterminated token stays whole, even one that opens a sort
        // key: the parser drops it, and the user's text is kept.
        if token.field != QueryField::Order || token.unterminated {
            kept.push(&query[token.span]);
            open_last = token.unterminated;
        }
    }
    if let Some(directive) = directive {
        let at = if open_last {
            kept.len() - 1
        } else {
            kept.len()
        };
        kept.insert(at, directive);
    }
    kept.join(" ")
}

/// Return `query` with any order directive (`or:`/`-or:`/`^`/`-^`, in any
/// position) removed. Other tokens keep their order and their text (a quoted
/// value keeps its inner spaces); the whitespace between tokens becomes a
/// single space. Tokens are the query lexer's, so a quoted sort key
/// (`^%"due date"`) is removed whole, and a `^` inside a quoted phrase
/// (`-"a ^title b"`) is not a directive. An unterminated token is kept whole. The
/// DSL knowledge lives here in core so the TUI never hardcodes the directive
/// syntax.
pub fn strip_order_directive(query: &str) -> String {
    without_order_directive(query, None)
}

/// Return `query` with its order directive replaced by `field`/`asc`.
///
/// Any existing order directive is stripped (see [`strip_order_directive`]),
/// then the canonical `or:<field>` (ascending) / `-or:<field>` (descending)
/// directive is added: at the end, or before an unterminated token that ends the
/// query, so the parser reads it.
pub fn with_order_directive(query: &str, field: OrderField, asc: bool) -> String {
    without_order_directive(query, Some(&order_directive(&field, asc, false)))
}

/// A search query string decomposed into typed [search filters](Filter),
/// sort directives and the tokens the parser could not use. The index turns
/// the filters into an FTS query. This is the boundary the TUI builds (often
/// via [`with_order_directive`] / [`quote_query_term`]) and the index
/// consumes, so the DSL syntax lives entirely in core.
///
/// Prefix vocabulary (long form, then short form), with the filter kind:
/// - `in:` / `@` — [`FilterKind::Heading`] (any path segment / heading)
/// - `name:` / `=` — [`FilterKind::Name`]
/// - `pt:` / `/` — [`FilterKind::Path`]
/// - `lb:` / `#` — [`FilterKind::Label`] (lowercased and deduplicated)
/// - `lk:` / `<` — [`FilterKind::LinksTo`] (notes linking *to* the target)
/// - `fwd:` / `>` — [`FilterKind::LinkedFrom`] (notes the target links *to*)
/// - `prop:` / `%` — [`FilterKind::Property`]: `key<op>value`
///   (`prop:status=done`, `%priority>2`) or a bare key for "has the
///   property" (`%due`)
/// - `or:` / `^` — order directive (`or:title`, `^file`, …)
///
/// A bare token is a [`FilterKind::Text`] filter. Any prefix may be negated
/// by a leading `-` (`-#draft`, `-lk:spec`). Values may be quoted with `"`
/// or `'` to include whitespace (e.g. `="my note"`); an unterminated quote
/// discards the token. Bare prefixes with no value are dropped.
///
/// The filters are kept in the writer's grouped order (see
/// [`SearchTerms::new`]), so the order of filters in the query does not
/// change the terms: `a #x` and `#x a` are equal.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct SearchTerms {
    /// The search filters, in the writer's grouped order.
    filters: Vec<Filter>,
    /// `or:` / `^` order directives, in the order they appeared.
    order_by: Vec<OrderBy>,
    /// Tokens the parser could not turn into a filter and so ignores when
    /// searching: an unterminated quote (which runs to the end of the query),
    /// a prefix with no value (`#`, `lk:`), a malformed property filter or
    /// an unknown sort key. Kept exactly as written so a query editor can
    /// show them and [`SearchTerms::to_query_string`] can write them back.
    /// The index never reads them.
    unparsed: Vec<String>,
}

/// Maximum byte length of a query string accepted by [`SearchTerms::from_query_string`].
/// 8 KB is more than enough for any real search query; larger inputs are truncated
/// on a char boundary to prevent unbounded memory allocation via duplicate labels.
pub const MAX_QUERY_LEN: usize = 8 * 1024;

/// The writer's group of a filter: positives by kind, then the same kinds
/// negated, then properties, then negated properties.
fn filter_group(f: &Filter) -> usize {
    let kind = match f.kind() {
        FilterKind::Text => 0,
        FilterKind::Heading => 1,
        FilterKind::Name => 2,
        FilterKind::Path => 3,
        FilterKind::Label => 4,
        FilterKind::LinksTo => 5,
        FilterKind::LinkedFrom => 6,
        FilterKind::Property => return 14 + usize::from(f.negated()),
    };
    kind + if f.negated() { 7 } else { 0 }
}

/// Whether a repeated filter of this kind is dropped. Text, names and paths
/// are kept as written.
fn deduplicated(kind: FilterKind) -> bool {
    matches!(
        kind,
        FilterKind::Label | FilterKind::LinksTo | FilterKind::LinkedFrom | FilterKind::Property
    )
}

/// The query field of each filter kind.
fn filter_kind(field: QueryField) -> Option<FilterKind> {
    Some(match field {
        QueryField::Term => FilterKind::Text,
        QueryField::Heading => FilterKind::Heading,
        QueryField::Name => FilterKind::Name,
        QueryField::Path => FilterKind::Path,
        QueryField::Label => FilterKind::Label,
        QueryField::LinksTo => FilterKind::LinksTo,
        QueryField::LinkedFrom => FilterKind::LinkedFrom,
        QueryField::Property => FilterKind::Property,
        QueryField::Order => return None,
    })
}

impl SearchTerms {
    /// Terms from `filters`, `order_by` and `unparsed`. Puts the filters in
    /// the writer's grouped order (stable inside a group), and drops repeated
    /// labels, links, forward links and properties inside a group, the first
    /// one kept.
    ///
    /// ```
    /// use kimun_core::{Filter, FilterKind, LabelFilter, SearchTerms};
    ///
    /// let st = SearchTerms::new(
    ///     [
    ///         Filter::label(LabelFilter::exact("x"), false),
    ///         Filter::parse(FilterKind::Text, false, "a", false).unwrap(),
    ///         Filter::label(LabelFilter::exact("x"), false),
    ///     ],
    ///     vec![],
    ///     vec![],
    /// );
    /// assert_eq!(st.to_query_string(), "a #x");
    /// ```
    pub fn new(
        filters: impl IntoIterator<Item = Filter>,
        order_by: Vec<OrderBy>,
        unparsed: Vec<String>,
    ) -> Self {
        let mut filters: Vec<Filter> = filters.into_iter().collect();
        filters.sort_by_key(filter_group);
        let mut seen = std::collections::HashSet::new();
        filters.retain(|f| !deduplicated(f.kind()) || seen.insert(f.clone()));
        Self {
            filters,
            order_by,
            unparsed,
        }
    }

    /// The search filters, in the writer's grouped order.
    pub fn filters(&self) -> &[Filter] {
        &self.filters
    }

    /// The filters of `kind` that are negated or not, in query order.
    pub fn of_kind(&self, kind: FilterKind, negated: bool) -> impl Iterator<Item = &Filter> {
        self.filters
            .iter()
            .filter(move |f| f.kind() == kind && f.negated() == negated)
    }

    /// The `or:` / `^` order directives, in the order they appeared.
    pub fn order_by(&self) -> &[OrderBy] {
        &self.order_by
    }

    /// The tokens the parser could not use, as written.
    pub fn unparsed(&self) -> &[String] {
        &self.unparsed
    }

    /// Whether the index orders the results by relevance: no order
    /// directive, and at least one positive filter of a kind that BM25
    /// scores (ADR 0070).
    ///
    /// ```
    /// use kimun_core::SearchTerms;
    ///
    /// assert!(SearchTerms::from_query_string("widget #work").is_ranked());
    /// assert!(!SearchTerms::from_query_string("widget ^title").is_ranked());
    /// assert!(!SearchTerms::from_query_string("#work -foo").is_ranked());
    /// ```
    pub fn is_ranked(&self) -> bool {
        self.order_by.is_empty()
            && SCORED_KINDS
                .iter()
                .any(|&(kind, _)| self.of_kind(kind, false).next().is_some())
    }

    /// Parse a raw query string into [`SearchTerms`].
    ///
    /// Tokens are consumed left to right: a recognised prefix (see the
    /// [`SearchTerms`] docs) gives a filter of its kind, an optional leading
    /// `-` negates it, and anything else becomes a full-text filter. Quoted
    /// values may span whitespace; empty values are dropped, and labels and
    /// link targets are deduplicated with order preserved. Inputs over
    /// `MAX_QUERY_LEN` are truncated on a char boundary.
    ///
    /// ```
    /// use kimun_core::{FilterKind, SearchTerms};
    ///
    /// let st = SearchTerms::from_query_string("meeting #urgent -#draft @work");
    /// let texts = |kind, negated| {
    ///     st.of_kind(kind, negated)
    ///         .filter_map(|f| f.text())
    ///         .collect::<Vec<_>>()
    /// };
    /// assert_eq!(texts(FilterKind::Text, false), ["meeting"]);
    /// assert_eq!(texts(FilterKind::Label, false), ["urgent"]);
    /// assert_eq!(texts(FilterKind::Label, true), ["draft"]);
    /// assert_eq!(texts(FilterKind::Heading, false), ["work"]);
    /// ```
    pub fn from_query_string<S: AsRef<str>>(query: S) -> Self {
        let query_ref = query.as_ref();
        let query_ref = if query_ref.len() > MAX_QUERY_LEN {
            let mut idx = MAX_QUERY_LEN;
            while !query_ref.is_char_boundary(idx) {
                idx -= 1;
            }
            &query_ref[..idx]
        } else {
            query_ref
        };
        let query = query_ref;
        let mut filters = vec![];
        let mut order_by = vec![];
        let mut unparsed = vec![];
        for token in lex_query(query) {
            let text = query[token.span.clone()].trim_end();
            // A usable token gives a filter or a sort directive; the others
            // are kept verbatim in `unparsed`. An unterminated quote is
            // never usable.
            let term = &query[token.value];
            let usable = !token.unterminated
                && match filter_kind(token.field) {
                    Some(kind) => Filter::parse(kind, token.negated, term, token.quoted)
                        .map(|f| filters.push(f))
                        .is_some(),
                    None => OrderBy::from_term(term, !token.negated)
                        .map(|o| order_by.push(o))
                        .is_some(),
                };
            if !usable && !text.is_empty() {
                unparsed.push(text.to_string());
            }
        }
        Self::new(filters, order_by, unparsed)
    }

    /// Write the terms back as a query string: the inverse of
    /// [`SearchTerms::from_query_string`]. Parsing the result gives back an
    /// equal `SearchTerms`, though not necessarily the same text: operators
    /// come out in their short form, grouped by kind, and values are quoted
    /// only when they need it. The one exception is a property key or value
    /// that itself begins with a quote character, which the syntax can't
    /// always express. Order does not matter between filters (they
    /// are ANDed); sort directives keep their order. `unparsed` tokens come
    /// last and verbatim, since an unterminated quote runs to the end.
    ///
    /// ```
    /// use kimun_core::SearchTerms;
    ///
    /// let st = SearchTerms::from_query_string("lb:urgent -name:\"my note\" meeting");
    /// assert_eq!(st.to_query_string(), "meeting #urgent -=\"my note\"");
    /// ```
    pub fn to_query_string(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        out.extend(self.filters.iter().map(filter_token));
        out.extend(self.order_by.iter().map(|o| {
            let (field, asc) = o.field();
            order_directive(&field, asc, true)
        }));
        out.extend(self.unparsed.iter().cloned());
        out.join(" ")
    }
}

/// One filter as the writer writes it.
fn filter_token(f: &Filter) -> String {
    let dash = if f.negated() { "-" } else { "" };
    match f.value() {
        FilterValue::Label(label) => format!("{dash}{}", label_token(label)),
        FilterValue::Property(property) => format!("{dash}%{}", property_token(property)),
        // A literal `foo*` keeps its quotes, or it reads back as a prefix.
        FilterValue::Pattern { text, .. } if f.needs_quotes_to_stay_literal() => {
            let prefix = if f.kind() == FilterKind::Heading {
                "@"
            } else {
                ""
            };
            format!("{dash}{prefix}{}", wrap_in_quotes(text))
        }
        FilterValue::Pattern { text, .. } => {
            let prefix = match f.kind() {
                FilterKind::Text => return bare_term_token(dash, text),
                FilterKind::Heading => "@",
                FilterKind::Name => "=",
                FilterKind::Path => "/",
                FilterKind::LinksTo => "<",
                FilterKind::LinkedFrom => ">",
                FilterKind::Label | FilterKind::Property => {
                    unreachable!("labels and properties are not patterns")
                }
            };
            format!("{dash}{prefix}{}", quote_query_term(text))
        }
    }
}

/// `value` in quotes, with whichever quote character it does not contain
/// (`"` unless it holds one). A value holding both can't be written; the
/// parser would end it at the first inner `'`.
fn wrap_in_quotes(value: &str) -> String {
    let q = if value.contains('"') { '\'' } else { '"' };
    format!("{q}{value}{q}")
}

/// Whether a value written right after a prefix must be quoted to read back
/// as written: it holds whitespace, or starts with a quote of its own.
fn value_needs_quotes(value: &str) -> bool {
    value.chars().any(char::is_whitespace) || value.starts_with(['"', '\''])
}

/// A full-text term, written after `lead` (empty, or `-` for an excluded
/// one). Besides the quoting every value gets, a term that would read as a
/// prefix, an order directive or an exclusion once `lead` is in front of it
/// is quoted too (`"#draft"`, `-"#draft"`).
fn bare_term_token(lead: &str, term: &str) -> String {
    let written = format!("{lead}{term}");
    let reads_as_syntax =
        (lead.is_empty() && term.starts_with('-')) || token_head(&written).0 != QueryField::Term;
    let token = if reads_as_syntax || value_needs_quotes(term) {
        wrap_in_quotes(term)
    } else {
        term.to_string()
    };
    format!("{lead}{token}")
}

/// A label filter as a `#` token: a wildcard one bare (`#sub/*`), since a
/// quoted `*` is literal; an exact one as [`label_query_term`] writes it.
fn label_token(filter: &LabelFilter) -> String {
    if filter.wildcard {
        format!("#{}", filter.name)
    } else {
        label_query_term(&filter.name)
    }
}

/// A property filter after its `%` / `-%`: `key`, or `key<op>value`. The key
/// is quoted when it holds whitespace, quotes or an operator character. A
/// value is quoted when whitespace, a leading quote or operator character, or
/// (for a literal value) a `*` would otherwise change its meaning. A wildcard
/// value holding whitespace can only be written by quoting the whole filter.
fn property_token(filter: &PropertyFilter) -> String {
    let key = if filter
        .key
        .chars()
        .any(|c| c.is_whitespace() || OPERATOR_CHARS.contains(&c))
        || filter.key.starts_with(['"', '\''])
    {
        wrap_in_quotes(&filter.key)
    } else {
        filter.key.clone()
    };
    let PropertyTest::Compare {
        op,
        value,
        wildcard,
    } = &filter.test
    else {
        return key;
    };
    if *wildcard {
        let body = format!("{key}{}{value}", op.sql());
        return if value.chars().any(char::is_whitespace) {
            wrap_in_quotes(&body)
        } else {
            body
        };
    }
    let literal_needs_quotes =
        value_needs_quotes(value) || value.starts_with(OPERATOR_CHARS) || value.contains('*');
    let value = if literal_needs_quotes {
        wrap_in_quotes(value)
    } else {
        value.clone()
    };
    format!("{key}{}{value}", op.sql())
}

/// An order directive, the one writer for both [`with_order_directive`]
/// (`or:title`, `-or:prop:key`) and [`SearchTerms::to_query_string`]
/// (`short`: `^title`, `-^%key`).
fn order_directive(field: &OrderField, asc: bool, short: bool) -> String {
    let (directive, property) = if short {
        (ORDER_CHAR.to_string(), "%")
    } else {
        (format!("{ORDER_LETTER}:"), "prop:")
    };
    let field = match field {
        OrderField::Title => "title".to_string(),
        OrderField::FileName => "file".to_string(),
        OrderField::Property(key) => format!("{property}{}", quote_query_term(key)),
    };
    format!("{}{directive}{field}", if asc { "" } else { "-" })
}

// ---------------------------------------------------------------------------
// Query highlight — token spans for presentation (syntax highlighting)
// ---------------------------------------------------------------------------

/// Token class of a span in a query string, for syntax highlighting. The
/// spans come from the query lexer (`lex_query`), so they follow the
/// parser's tokens.
#[cfg(any(test, feature = "toolkit"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryTokenClass {
    /// A leading `-` (exclusion).
    Negation,
    /// A field prefix: a sigil (`<` `>` `=` `@` `/` `#` `%` `^`) or its long form
    /// (`lk:` `fwd:` `name:` `in:` `pt:` `lb:` `prop:` `or:`).
    FieldKey,
    /// A note-targeting value (after `<` / `>` / `=` and long forms).
    LinkValue,
    /// A label value (after `#` / `lb:`).
    TagValue,
    /// A quoted value (any field), quotes included.
    Quoted,
    /// A bare `YYYY-MM-DD` date term.
    Date,
    /// A bare numeric term.
    Number,
    /// A plain search term or unclassified value.
    Term,
    /// An opening quote with no closing quote: the parser drops everything
    /// from here on. The one real "parse error" the lenient grammar has.
    Unterminated,
}

/// One classified span of a query string. `range` indexes the original
/// string (byte offsets), so spans can be styled in place.
#[cfg(any(test, feature = "toolkit"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryTokenSpan {
    /// Byte range of the span in the query string.
    pub range: std::ops::Range<usize>,
    /// What the span is.
    pub class: QueryTokenClass,
}

/// True if `term` looks like a `YYYY-MM-DD` date.
#[cfg(any(test, feature = "toolkit"))]
fn is_date_like(term: &str) -> bool {
    let b = term.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 4 | 7) || c.is_ascii_digit())
}

/// Value class for the span after a field prefix (or a bare term).
#[cfg(any(test, feature = "toolkit"))]
fn value_class(field: QueryField, term: &str) -> QueryTokenClass {
    match field {
        QueryField::Label => QueryTokenClass::TagValue,
        QueryField::LinksTo | QueryField::LinkedFrom | QueryField::Name => {
            QueryTokenClass::LinkValue
        }
        QueryField::Term => {
            if is_date_like(term) {
                QueryTokenClass::Date
            } else if !term.is_empty() && term.chars().all(|c| c.is_ascii_digit()) {
                QueryTokenClass::Number
            } else {
                QueryTokenClass::Term
            }
        }
        _ => QueryTokenClass::Term,
    }
}

/// Classified spans of `query` for syntax highlighting, from the query
/// tokens (`lex_query`). Whitespace is not covered by any span. Each token
/// gives a span for its `-`, one for its prefix, and one for its value with
/// its quotes. An unterminated token runs to the end of the query and is
/// classified [`QueryTokenClass::Unterminated`]. An empty unquoted value
/// (a bare prefix) gets no span; an empty quoted value (`""`) is `Quoted`.
#[cfg(any(test, feature = "toolkit"))]
pub fn query_token_spans(query: &str) -> Vec<QueryTokenSpan> {
    let mut spans = Vec::new();
    for token in lex_query(query) {
        let start = token.span.start;
        if token.negated {
            spans.push(QueryTokenSpan {
                range: start..start + 1,
                class: QueryTokenClass::Negation,
            });
        }
        if !token.prefix.is_empty() {
            spans.push(QueryTokenSpan {
                range: token.prefix.clone(),
                class: QueryTokenClass::FieldKey,
            });
        }
        // A quoted value, or one that quoting carries past a space (rule 3),
        // is one span from the value start to the token end, quotes included.
        let class = if token.unterminated {
            Some(QueryTokenClass::Unterminated)
        } else if token.quoted || token.carried {
            Some(QueryTokenClass::Quoted)
        } else {
            None
        };
        match class {
            Some(class) => spans.push(QueryTokenSpan {
                range: token.prefix.end..token.span.end,
                class,
            }),
            None if !token.value.is_empty() => spans.push(QueryTokenSpan {
                class: value_class(token.field, &query[token.value.clone()]),
                range: token.value,
            }),
            None => {}
        }
    }
    spans
}

/// True if `query` ends in an unterminated quoted value — the only real
/// parse error the lenient grammar produces (the parser silently drops the
/// rest of the string).
#[cfg(any(test, feature = "toolkit"))]
pub fn query_has_unterminated_quote(query: &str) -> bool {
    lex_query(query).last().is_some_and(|t| t.unterminated)
}

#[cfg(test)]
mod highlight_tests {
    use super::*;

    fn classes(q: &str) -> Vec<(QueryTokenClass, String)> {
        query_token_spans(q)
            .into_iter()
            .map(|s| (s.class, q[s.range].to_string()))
            .collect()
    }

    #[test]
    fn highlights_property_prefixes() {
        use QueryTokenClass as C;
        assert_eq!(
            classes("prop:status=done -%n>2"),
            vec![
                (C::FieldKey, "prop:".into()),
                (C::Term, "status=done".into()),
                (C::Negation, "-".into()),
                (C::FieldKey, "%".into()),
                (C::Term, "n>2".into()),
            ]
        );
    }

    #[test]
    fn highlights_quoted_keys_as_one_span() {
        use QueryTokenClass as C;
        assert_eq!(
            classes("%\"due date\"<x y ^%\"due date\""),
            vec![
                (C::FieldKey, "%".into()),
                (C::Quoted, "\"due date\"<x".into()),
                (C::Term, "y".into()),
                (C::FieldKey, "^".into()),
                (C::Quoted, "%\"due date\"".into()),
            ]
        );
    }

    #[test]
    fn highlights_quoted_property_value_as_one_span() {
        use QueryTokenClass as C;
        assert_eq!(
            classes("%status=\"in progress\" x"),
            vec![
                (C::FieldKey, "%".into()),
                (C::Quoted, "status=\"in progress\"".into()),
                (C::Term, "x".into()),
            ]
        );
        assert!(query_has_unterminated_quote("x %status=\"in progress"));
    }

    #[test]
    fn highlights_field_prefixes_and_values() {
        use QueryTokenClass as C;
        assert_eq!(
            classes("#meeting <maria fwd:plan"),
            vec![
                (C::FieldKey, "#".into()),
                (C::TagValue, "meeting".into()),
                (C::FieldKey, "<".into()),
                (C::LinkValue, "maria".into()),
                (C::FieldKey, "fwd:".into()),
                (C::LinkValue, "plan".into()),
            ]
        );
    }

    #[test]
    fn highlights_negation_quotes_dates_numbers() {
        use QueryTokenClass as C;
        assert_eq!(
            classes(r#"-#wip "refresh token" 2026-04-01 42"#),
            vec![
                (C::Negation, "-".into()),
                (C::FieldKey, "#".into()),
                (C::TagValue, "wip".into()),
                (C::Quoted, "\"refresh token\"".into()),
                (C::Date, "2026-04-01".into()),
                (C::Number, "42".into()),
            ]
        );
    }

    #[test]
    fn highlights_order_directive_and_bare_negated_term() {
        use QueryTokenClass as C;
        assert_eq!(
            classes("or:title -^file -draft"),
            vec![
                (C::FieldKey, "or:".into()),
                (C::Term, "title".into()),
                (C::Negation, "-".into()),
                (C::FieldKey, "^".into()),
                (C::Term, "file".into()),
                (C::Negation, "-".into()),
                (C::Term, "draft".into()),
            ]
        );
    }

    /// The parser trims each extraction round, so whitespace other than a
    /// space before a token must not hide its field prefix (regression:
    /// `a \t#x` is a label filter, not a plain term).
    #[test]
    fn whitespace_before_a_token_does_not_hide_its_prefix() {
        use QueryTokenClass as C;
        assert_eq!(
            classes("a \t#x"),
            vec![
                (C::Term, "a".into()),
                (C::FieldKey, "#".into()),
                (C::TagValue, "x".into()),
            ]
        );
        // A tab INSIDE an unquoted token stays part of it (parser doc).
        assert_eq!(classes("a\tb"), vec![(C::Term, "a\tb".into())]);
    }

    #[test]
    fn unterminated_quote_marks_the_tail() {
        use QueryTokenClass as C;
        let got = classes(r#"plan #"half open"#);
        assert_eq!(got.last().unwrap().0, C::Unterminated);
        assert!(query_has_unterminated_quote(r#"plan #"half open"#));
        assert!(!query_has_unterminated_quote(r#"plan #"closed""#));
    }

    /// The highlight and the parser must agree on tokenization: every value
    /// the parser extracts appears verbatim as a value span (not a
    /// key/negation).
    #[test]
    fn highlight_agrees_with_parser_on_values() {
        let q = r#"alpha -#wip <maria "two words" pt:proj/sub or:title"#;
        let terms = SearchTerms::from_query_string(q);
        let spans = query_token_spans(q);
        let values: Vec<&str> = spans
            .iter()
            .filter(|s| {
                !matches!(
                    s.class,
                    QueryTokenClass::FieldKey | QueryTokenClass::Negation
                )
            })
            .map(|s| q[s.range.clone()].trim_matches('"'))
            .collect();
        let kinds = [
            (FilterKind::Text, false),
            (FilterKind::Label, false),
            (FilterKind::Label, true),
            (FilterKind::LinksTo, false),
            (FilterKind::Path, false),
        ];
        for term in kinds
            .into_iter()
            .flat_map(|(kind, negated)| terms.of_kind(kind, negated))
            .filter_map(|f| f.text())
        {
            assert!(
                values.iter().any(|v| v.eq_ignore_ascii_case(term)),
                "parser term {term:?} missing from lexer values {values:?}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::expand_bare_note_prefixes;
    use super::SearchTerms;
    use super::{label_query_term, LabelFilter};
    use super::{OrderBy, PropertyFilter, PropertyOp, PropertyTest};
    use crate::index::search_filter::{Filter, FilterKind};

    /// The texts of the filters of `kind` in `st`, negated or not.
    fn texts(st: &SearchTerms, kind: FilterKind, negated: bool) -> Vec<String> {
        st.of_kind(kind, negated)
            .filter_map(|f| f.text())
            .map(str::to_string)
            .collect()
    }

    /// The label filters of `st`, negated or not.
    fn labels(st: &SearchTerms, negated: bool) -> Vec<LabelFilter> {
        st.of_kind(FilterKind::Label, negated)
            .filter_map(|f| f.as_label().cloned())
            .collect()
    }

    /// The property filters of `st`, negated or not.
    fn props(st: &SearchTerms, negated: bool) -> Vec<PropertyFilter> {
        st.of_kind(FilterKind::Property, negated)
            .filter_map(|f| f.as_property().cloned())
            .collect()
    }

    #[test]
    fn a_literal_star_term_round_trips() {
        let st = SearchTerms::from_query_string("\"foo*\" -\"bar*\" @\"tas*\"");
        let written = st.to_query_string();
        assert_eq!(written, "\"foo*\" @\"tas*\" -\"bar*\"");
        assert_eq!(SearchTerms::from_query_string(&written), st);
    }

    #[test]
    fn a_lone_star_stays_literal() {
        for q in ["*", "\"*\""] {
            let st = SearchTerms::from_query_string(q);
            let modes: Vec<_> = st.filters().iter().map(|f| f.mode()).collect();
            assert_eq!(modes, [Some(crate::MatchMode::Literal)], "{q}");
        }
    }

    #[test]
    fn filter_order_in_the_query_does_not_change_the_terms() {
        assert_eq!(
            SearchTerms::from_query_string("a #x"),
            SearchTerms::from_query_string("#x a")
        );
    }

    #[test]
    fn repeated_labels_collapse_and_repeated_text_stays() {
        let st = SearchTerms::from_query_string("#x a #x a");
        assert_eq!(st.of_kind(FilterKind::Label, false).count(), 1);
        assert_eq!(st.of_kind(FilterKind::Text, false).count(), 2);
    }

    #[test]
    fn label_terms_carry_their_wildcard() {
        let st = SearchTerms::from_query_string("#sub/* #Sub lb:a*b -#x/* #\"q*\"");
        assert_eq!(
            labels(&st, false),
            vec![
                LabelFilter {
                    name: "sub/*".into(),
                    wildcard: true
                },
                LabelFilter::exact("sub"),
                LabelFilter {
                    name: "a*b".into(),
                    wildcard: true
                },
                LabelFilter::exact("q*"),
            ]
        );
        assert_eq!(
            labels(&st, true),
            vec![LabelFilter {
                name: "x/*".into(),
                wildcard: true
            }]
        );
    }

    #[test]
    fn a_hyphen_inside_a_label_term_is_part_of_the_name() {
        let st = SearchTerms::from_query_string("#foo-bar -#baz-qux");
        assert_eq!(labels(&st, false), vec![LabelFilter::exact("foo-bar")]);
        assert_eq!(labels(&st, true), vec![LabelFilter::exact("baz-qux")]);
    }

    #[test]
    fn label_wildcards_and_literals_survive_a_round_trip() {
        for q in ["#sub/*", "#\"a*b\"", "-#*", "#\"big project\"", "#café"] {
            let st = SearchTerms::from_query_string(q);
            assert_eq!(
                SearchTerms::from_query_string(st.to_query_string()),
                st,
                "{q}"
            );
        }
    }

    #[test]
    fn a_form_label_with_whitespace_stays_exact() {
        assert_eq!(
            LabelFilter::from_term(" big project* "),
            LabelFilter::exact("big project*")
        );
        let st = SearchTerms::new(
            [Filter::label(LabelFilter::from_term("big project*"), false)],
            vec![],
            vec![],
        );
        assert_eq!(SearchTerms::from_query_string(st.to_query_string()), st);
    }

    #[test]
    fn label_query_term_finds_only_that_label() {
        assert_eq!(label_query_term("sub/tag"), "#sub/tag");
        assert_eq!(label_query_term("a*b"), "#\"a*b\"");
        assert_eq!(label_query_term("big project"), "#\"big project\"");
        let st = SearchTerms::from_query_string(label_query_term("a*b"));
        assert_eq!(labels(&st, false), vec![LabelFilter::exact("a*b")]);
    }

    fn pf(key: &str, op: PropertyOp, value: &str) -> PropertyFilter {
        PropertyFilter {
            key: key.into(),
            test: PropertyTest::Compare {
                op,
                value: value.into(),
                wildcard: value.contains('*'),
            },
        }
    }

    fn has(key: &str) -> PropertyFilter {
        PropertyFilter {
            key: key.into(),
            test: PropertyTest::Exists,
        }
    }

    #[test]
    fn property_filter_operators() {
        for (term, op, value) in [
            ("k=v", PropertyOp::Eq, "v"),
            ("k!=v", PropertyOp::Ne, "v"),
            ("k<5", PropertyOp::Lt, "5"),
            ("k<=5", PropertyOp::Le, "5"),
            ("k>2024-01-01", PropertyOp::Gt, "2024-01-01"),
            ("k>=5", PropertyOp::Ge, "5"),
        ] {
            assert_eq!(
                PropertyFilter::parse(term),
                Some(pf("k", op, value)),
                "{term}"
            );
        }
    }

    #[test]
    fn property_filter_normalizes_and_rejects() {
        assert_eq!(
            PropertyFilter::parse("Status=Done"),
            Some(pf("status", PropertyOp::Eq, "done"))
        );
        assert_eq!(
            PropertyFilter::parse("due date=x y"),
            Some(pf("due date", PropertyOp::Eq, "x y"))
        );
        assert_eq!(
            PropertyFilter::parse("k=\"v\""),
            Some(pf("k", PropertyOp::Eq, "v"))
        );
        assert_eq!(PropertyFilter::parse(" K "), Some(has("k")));
        assert_eq!(PropertyFilter::parse("  "), None);
        assert_eq!(PropertyFilter::parse("=v"), None);
        assert_eq!(PropertyFilter::parse("k="), None);
        assert_eq!(PropertyFilter::parse("k!v"), None);
    }

    #[test]
    fn prop_prefixes_long_short_and_excluded() {
        let st =
            SearchTerms::from_query_string("prop:status=done %priority>2 -prop:a=b -%c!=d meeting");
        assert_eq!(
            props(&st, false),
            vec![
                pf("status", PropertyOp::Eq, "done"),
                pf("priority", PropertyOp::Gt, "2"),
            ]
        );
        assert_eq!(
            props(&st, true),
            vec![pf("a", PropertyOp::Eq, "b"), pf("c", PropertyOp::Ne, "d"),]
        );
        assert_eq!(texts(&st, FilterKind::Text, false), vec!["meeting"]);
    }

    // Whole-term quoting carries spaces in the value.
    #[test]
    fn quoted_property_term_keeps_spaces() {
        let st =
            SearchTerms::from_query_string("prop:\"status=in progress\" %'due date<2025-01-01'");
        assert_eq!(
            props(&st, false),
            vec![
                pf("status", PropertyOp::Eq, "in progress"),
                pf("due date", PropertyOp::Lt, "2025-01-01"),
            ]
        );
        assert!(texts(&st, FilterKind::Text, false).is_empty());
    }

    // A quote right after the operator carries spaces in the value too.
    #[test]
    fn quoted_property_value_keeps_spaces() {
        let st = SearchTerms::from_query_string(
            "%status=\"in progress\" meeting -prop:title<='b c' %n>=2",
        );
        assert_eq!(
            props(&st, false),
            vec![
                pf("status", PropertyOp::Eq, "in progress"),
                pf("n", PropertyOp::Ge, "2"),
            ]
        );
        assert_eq!(props(&st, true), vec![pf("title", PropertyOp::Le, "b c")]);
        assert_eq!(texts(&st, FilterKind::Text, false), vec!["meeting"]);
    }

    #[test]
    fn unterminated_quoted_property_value_drops_the_rest() {
        let st = SearchTerms::from_query_string("meeting %status=\"in progress");
        assert!(props(&st, false).is_empty());
        assert_eq!(texts(&st, FilterKind::Text, false), vec!["meeting"]);
    }

    #[test]
    fn malformed_property_terms_are_dropped() {
        let st = SearchTerms::from_query_string("%=x %k!v prop:k=");
        assert!(props(&st, false).is_empty());
        assert!(texts(&st, FilterKind::Text, false).is_empty());
    }

    #[test]
    fn a_quoted_key_takes_an_operator_and_value() {
        let st = SearchTerms::from_query_string(
            "%\"due date\"<2025-01-01 x -prop:'due date'=\"in progress\" %\"Due Date\">=5",
        );
        assert_eq!(
            props(&st, false),
            vec![
                pf("due date", PropertyOp::Lt, "2025-01-01"),
                pf("due date", PropertyOp::Ge, "5"),
            ]
        );
        assert_eq!(
            props(&st, true),
            vec![pf("due date", PropertyOp::Eq, "in progress")]
        );
        assert_eq!(texts(&st, FilterKind::Text, false), vec!["x"]);
        assert!(
            texts(&st, FilterKind::LinksTo, false).is_empty()
                && texts(&st, FilterKind::LinkedFrom, false).is_empty()
                && texts(&st, FilterKind::Name, false).is_empty()
        );
        let has_only = SearchTerms::from_query_string("%\"due date\"");
        assert_eq!(props(&has_only, false), vec![has("due date")]);
    }

    #[test]
    fn a_quoted_sort_key_sorts_by_that_property() {
        let st = SearchTerms::from_query_string("^%\"due date\" -or:prop:'Due Date' x");
        assert!(
            matches!(&st.order_by()[0], OrderBy::Property { key, asc: true } if key == "due date")
        );
        assert!(
            matches!(&st.order_by()[1], OrderBy::Property { key, asc: false } if key == "due date")
        );
        assert_eq!(
            texts(&st, FilterKind::Text, false),
            vec!["x"],
            "no stray term"
        );
    }

    #[test]
    fn an_operator_run_is_not_a_value() {
        for term in ["k<>x", "k==x", "k<>\"x\"", "k=<5", "k!=!x"] {
            assert_eq!(PropertyFilter::parse(term), None, "{term}");
        }
        assert_eq!(
            PropertyFilter::parse("k=\"<3\""),
            Some(pf("k", PropertyOp::Eq, "<3")),
            "a quoted value may start with an operator character"
        );
    }

    #[test]
    fn repeated_property_filters_are_kept_once() {
        let st = SearchTerms::from_query_string("%a=1 %a=1 %A=1 %b -%c=2 -%c=2");
        assert_eq!(
            props(&st, false),
            vec![pf("a", PropertyOp::Eq, "1"), has("b")]
        );
        assert_eq!(props(&st, true), vec![pf("c", PropertyOp::Eq, "2")]);
    }

    #[test]
    fn bare_property_key_is_a_has_property_filter() {
        let st = SearchTerms::from_query_string("%Status prop:'due date' -%archived meeting");
        assert_eq!(props(&st, false), vec![has("status"), has("due date"),]);
        assert_eq!(props(&st, true), vec![has("archived")]);
        assert_eq!(texts(&st, FilterKind::Text, false), vec!["meeting"]);
    }

    #[test]
    fn order_by_property() {
        let st = SearchTerms::from_query_string("or:prop:Due -or:%priority ^title");
        assert!(matches!(&st.order_by()[0], OrderBy::Property { key, asc: true } if key == "due"));
        assert!(
            matches!(&st.order_by()[1], OrderBy::Property { key, asc: false } if key == "priority")
        );
        assert!(matches!(st.order_by()[2], OrderBy::Title { asc: true }));
    }

    #[test]
    fn expand_bare_short_note_prefixes() {
        assert_eq!(expand_bare_note_prefixes("<", "{note}"), "<{note}");
        assert_eq!(expand_bare_note_prefixes(">", "{note}"), ">{note}");
        assert_eq!(expand_bare_note_prefixes("=", "{note}"), "={note}");
        assert_eq!(
            expand_bare_note_prefixes("#todo <", "{note}"),
            "#todo <{note}"
        );
        assert_eq!(
            expand_bare_note_prefixes("< #todo", "{note}"),
            "<{note} #todo"
        );
    }

    #[test]
    fn expand_bare_long_note_prefixes() {
        assert_eq!(expand_bare_note_prefixes("lk:", "{note}"), "lk:{note}");
        assert_eq!(expand_bare_note_prefixes("fwd:", "{note}"), "fwd:{note}");
        assert_eq!(expand_bare_note_prefixes("name:", "{note}"), "name:{note}");
    }

    #[test]
    fn expand_bare_excluded_note_prefixes() {
        assert_eq!(expand_bare_note_prefixes("-<", "{note}"), "-<{note}");
        assert_eq!(expand_bare_note_prefixes("->", "{note}"), "->{note}");
        assert_eq!(expand_bare_note_prefixes("-=", "{note}"), "-={note}");
        assert_eq!(expand_bare_note_prefixes("-lk:", "{note}"), "-lk:{note}");
    }

    #[test]
    fn expand_leaves_prefixes_with_targets_untouched() {
        assert_eq!(
            expand_bare_note_prefixes("<projects", "{note}"),
            "<projects"
        );
        assert_eq!(
            expand_bare_note_prefixes(">projects", "{note}"),
            ">projects"
        );
        assert_eq!(
            expand_bare_note_prefixes("=projects", "{note}"),
            "=projects"
        );
        assert_eq!(
            expand_bare_note_prefixes("lk:projects", "{note}"),
            "lk:projects"
        );
        assert_eq!(
            expand_bare_note_prefixes("<\"my note\"", "{note}"),
            "<\"my note\""
        );
    }

    #[test]
    fn expand_leaves_non_note_prefixes_untouched() {
        assert_eq!(expand_bare_note_prefixes("@", "{note}"), "@");
        assert_eq!(expand_bare_note_prefixes("#", "{note}"), "#");
        assert_eq!(expand_bare_note_prefixes("/", "{note}"), "/");
        assert_eq!(expand_bare_note_prefixes("in:", "{note}"), "in:");
        assert_eq!(expand_bare_note_prefixes("term", "{note}"), "term");
    }

    #[test]
    fn changing_the_sort_after_an_unclosed_quote_replaces_it() {
        use super::{with_order_directive, OrderField};
        let once = with_order_directive("x\"y '", OrderField::Title, true);
        let twice = with_order_directive(&once, OrderField::Title, false);
        // The directive goes before the unclosed quote, so the parser reads
        // it (design/plans/2026-12-11-query-lexer-plan.md, Task 4).
        assert_eq!(twice, "x\"y -or:title '");
        assert_eq!(
            SearchTerms::from_query_string(&twice).order_by(),
            vec![super::OrderBy::Title { asc: false }]
        );
    }

    #[test]
    fn sort_directives_with_quoted_keys_are_whole_tokens() {
        use super::{strip_order_directive, with_order_directive, OrderField};
        assert_eq!(strip_order_directive("x ^%\"due date\" y"), "x y");
        assert_eq!(strip_order_directive("-or:prop:'due date' x"), "x");
        assert_eq!(
            with_order_directive("x ^%\"due date\"", OrderField::Title, true),
            "x or:title"
        );
        assert_eq!(
            strip_order_directive("%k=\"a  b\" or:title"),
            "%k=\"a  b\"",
            "a quoted value keeps its inner spaces"
        );
        assert_eq!(
            expand_bare_note_prefixes("^%\"a < b\" <", "{note}"),
            "^%\"a < b\" <{note}",
            "operators inside a quoted sort key are not expanded"
        );
    }

    #[test]
    fn expand_ignores_operators_inside_quoted_property_values() {
        for query in [
            "%flow=\"draft -> review\"",
            "%k='x < y' #a",
            "%\"due date\"=\"a = b\"",
            "-prop:k=\"> spec\"",
        ] {
            assert_eq!(expand_bare_note_prefixes(query, "{note}"), query, "{query}");
        }
        assert_eq!(
            expand_bare_note_prefixes("%\"due date\"<2025-01-01 <", "{note}"),
            "%\"due date\"<2025-01-01 <{note}",
            "a real bare prefix after a quoted property term is still expanded"
        );
    }

    #[test]
    fn expand_ignores_operators_inside_quoted_terms() {
        assert_eq!(
            expand_bare_note_prefixes("\"a < b\"", "{note}"),
            "\"a < b\""
        );
        assert_eq!(expand_bare_note_prefixes("'a = b'", "{note}"), "'a = b'");
    }

    #[test]
    fn expand_treats_mid_token_quotes_as_literal() {
        // An apostrophe inside a plain term is not a quote opener (matching the
        // parser, which only honors quotes at a value start), so a bare
        // operator after a contraction still expands.
        assert_eq!(
            expand_bare_note_prefixes("= don't <", "{note}"),
            "={note} don't <{note}"
        );
    }

    #[test]
    fn expand_preserves_whitespace_verbatim() {
        assert_eq!(
            expand_bare_note_prefixes("  #todo   <  ", "{note}"),
            "  #todo   <{note}  "
        );
    }

    #[test]
    fn expand_matches_parser_ascii_space_tokenization() {
        // The parser splits unquoted values on the ASCII space only — a NBSP
        // or tab is part of the token — so the expander must not treat one as
        // a token boundary and clobber a user-supplied target.
        assert_eq!(
            expand_bare_note_prefixes("<\u{a0}foo", "{note}"),
            "<\u{a0}foo"
        );
        assert_eq!(expand_bare_note_prefixes("a\t<", "{note}"), "a\t<");
    }

    #[test]
    fn expand_with_unterminated_quote() {
        // The first bare `<` expands; the unterminated quoted token swallows
        // the rest of the string (matching the parser) and stays untouched.
        assert_eq!(
            expand_bare_note_prefixes("< \"my no", "{note}"),
            "<{note} \"my no"
        );
    }

    #[test]
    fn search_terms() {
        let query = "some text more terms";
        let search_terms = SearchTerms::from_query_string(query);
        println!("{:?}", search_terms);

        let breadcrumb = texts(&search_terms, FilterKind::Heading, false);
        let filename = texts(&search_terms, FilterKind::Name, false);
        let path = texts(&search_terms, FilterKind::Path, false);
        let terms = texts(&search_terms, FilterKind::Text, false);

        assert!(breadcrumb.is_empty());
        assert!(filename.is_empty());
        assert!(path.is_empty());
        assert!(!terms.is_empty());
        assert_eq!(4, terms.len());
        assert!(terms.contains(&"some".to_string()));
        assert!(terms.contains(&"text".to_string()));
        assert!(terms.contains(&"more".to_string()));
        assert!(terms.contains(&"terms".to_string()));
    }

    #[test]
    fn search_in() {
        let query = "@title in:othertitle";
        let search_terms = SearchTerms::from_query_string(query);
        println!("{:?}", search_terms);

        let breadcrumb = texts(&search_terms, FilterKind::Heading, false);
        let filename = texts(&search_terms, FilterKind::Name, false);
        let terms = texts(&search_terms, FilterKind::Text, false);

        assert!(!breadcrumb.is_empty());
        assert!(filename.is_empty());
        assert!(terms.is_empty());
        assert_eq!(2, breadcrumb.len());
        assert!(breadcrumb.contains(&"title".to_string()));
        assert!(breadcrumb.contains(&"othertitle".to_string()));
    }

    #[test]
    fn search_at() {
        let query = "=file name:directory";
        let search_terms = SearchTerms::from_query_string(query);
        println!("{:?}", search_terms);

        let breadcrumb = texts(&search_terms, FilterKind::Heading, false);
        let filename = texts(&search_terms, FilterKind::Name, false);
        let terms = texts(&search_terms, FilterKind::Text, false);

        assert!(breadcrumb.is_empty());
        assert!(!filename.is_empty());
        assert!(terms.is_empty());
        assert_eq!(2, filename.len());
        assert!(filename.contains(&"file".to_string()));
        assert!(filename.contains(&"directory".to_string()));
    }

    #[test]
    fn search_at_quoted() {
        let query = "='file name' name:\"directory path\"";
        let search_terms = SearchTerms::from_query_string(query);
        println!("{:?}", search_terms);

        let breadcrumb = texts(&search_terms, FilterKind::Heading, false);
        let filename = texts(&search_terms, FilterKind::Name, false);
        let terms = texts(&search_terms, FilterKind::Text, false);

        assert!(breadcrumb.is_empty());
        assert!(!filename.is_empty());
        assert!(terms.is_empty());
        assert_eq!(2, filename.len());
        assert!(filename.contains(&"file name".to_string()));
        assert!(filename.contains(&"directory path".to_string()));
    }

    #[test]
    fn search_at_quoted_not_closed() {
        let query = "='file name' name:\"directory path";
        let search_terms = SearchTerms::from_query_string(query);
        println!("{:?}", search_terms);

        let breadcrumb = texts(&search_terms, FilterKind::Heading, false);
        let filename = texts(&search_terms, FilterKind::Name, false);
        let path = texts(&search_terms, FilterKind::Path, false);
        let terms = texts(&search_terms, FilterKind::Text, false);

        assert!(breadcrumb.is_empty());
        assert!(!filename.is_empty());
        assert!(terms.is_empty());
        assert!(path.is_empty());
        assert_eq!(1, filename.len());
        assert!(filename.contains(&"file name".to_string()));
    }

    #[test]
    fn search_combined() {
        let query = "searchterm    =file otherterm name:directory in:title @text      \"some text\" /basedirectory";
        let search_terms = SearchTerms::from_query_string(query);
        println!("{:?}", search_terms);

        let breadcrumb = texts(&search_terms, FilterKind::Heading, false);
        let filename = texts(&search_terms, FilterKind::Name, false);
        let terms = texts(&search_terms, FilterKind::Text, false);
        let path = texts(&search_terms, FilterKind::Path, false);

        assert!(!breadcrumb.is_empty());
        assert!(!filename.is_empty());
        assert!(!terms.is_empty());
        assert!(!path.is_empty());
        assert_eq!(3, terms.len());
        assert!(terms.contains(&"searchterm".to_string()));
        assert!(terms.contains(&"otherterm".to_string()));
        assert!(terms.contains(&"some text".to_string()));
        assert_eq!(2, breadcrumb.len());
        assert!(breadcrumb.contains(&"title".to_string()));
        assert!(breadcrumb.contains(&"text".to_string()));
        assert_eq!(2, filename.len());
        assert!(filename.contains(&"file".to_string()));
        assert!(filename.contains(&"directory".to_string()));
        assert_eq!(1, path.len());
        assert!(path.contains(&"basedirectory".to_string()));
    }

    #[test]
    fn test_basic_exclusion_parsing() {
        // Test parsing basic exclusion syntax
        let search_terms = SearchTerms::from_query_string("meeting -cancelled");
        assert_eq!(
            texts(&search_terms, FilterKind::Text, false),
            vec!["meeting"]
        );
        assert_eq!(
            texts(&search_terms, FilterKind::Text, true),
            vec!["cancelled"]
        );
        assert!(texts(&search_terms, FilterKind::Heading, false).is_empty());
    }

    #[test]
    fn test_compound_exclusion_prefixes() {
        let search_terms = SearchTerms::from_query_string("-@draft -in:private -=temp -/secret");
        assert!(texts(&search_terms, FilterKind::Text, false).is_empty());
        assert!(texts(&search_terms, FilterKind::Heading, false).is_empty());
        assert_eq!(
            texts(&search_terms, FilterKind::Heading, true),
            vec!["draft", "private"]
        );
        assert_eq!(texts(&search_terms, FilterKind::Name, true), vec!["temp"]);
        assert_eq!(texts(&search_terms, FilterKind::Path, true), vec!["secret"]);
    }

    #[test]
    fn search_links_short() {
        // `<` / `lk:` → backlinks (notes linking *to* target).
        let s = SearchTerms::from_query_string("<projects");
        assert_eq!(
            texts(&s, FilterKind::LinksTo, false),
            vec!["projects".to_string()]
        );
        assert!(texts(&s, FilterKind::Text, false).is_empty());
    }

    #[test]
    fn search_links_long() {
        let s = SearchTerms::from_query_string("lk:projects");
        assert_eq!(
            texts(&s, FilterKind::LinksTo, false),
            vec!["projects".to_string()]
        );
    }

    #[test]
    fn search_links_with_extension_and_path() {
        let s = SearchTerms::from_query_string("<work/projects.md");
        assert_eq!(
            texts(&s, FilterKind::LinksTo, false),
            vec!["work/projects.md".to_string()]
        );
    }

    #[test]
    fn search_links_excluded_short() {
        let s = SearchTerms::from_query_string("-<draft");
        assert_eq!(
            texts(&s, FilterKind::LinksTo, true),
            vec!["draft".to_string()]
        );
    }

    #[test]
    fn search_links_excluded_long() {
        let s = SearchTerms::from_query_string("-lk:draft");
        assert_eq!(
            texts(&s, FilterKind::LinksTo, true),
            vec!["draft".to_string()]
        );
    }

    #[test]
    fn search_links_mixed_with_term() {
        let s = SearchTerms::from_query_string("report <spec");
        assert_eq!(
            texts(&s, FilterKind::Text, false),
            vec!["report".to_string()]
        );
        assert_eq!(
            texts(&s, FilterKind::LinksTo, false),
            vec!["spec".to_string()]
        );
    }

    #[test]
    fn search_links_quoted() {
        let s = SearchTerms::from_query_string("<\"my note\"");
        assert_eq!(
            texts(&s, FilterKind::LinksTo, false),
            vec!["my note".to_string()]
        );
    }

    #[test]
    fn search_forward_links_short() {
        // `>` / `fwd:` → forward links (notes target links *to*).
        let s = SearchTerms::from_query_string(">spec");
        assert_eq!(
            texts(&s, FilterKind::LinkedFrom, false),
            vec!["spec".to_string()]
        );
        assert!(texts(&s, FilterKind::Text, false).is_empty());
        assert!(texts(&s, FilterKind::LinksTo, false).is_empty());
    }

    #[test]
    fn search_forward_links_long() {
        let s = SearchTerms::from_query_string("fwd:spec");
        assert_eq!(
            texts(&s, FilterKind::LinkedFrom, false),
            vec!["spec".to_string()]
        );
    }

    #[test]
    fn search_forward_links_excluded_short() {
        let s = SearchTerms::from_query_string("->draft");
        assert_eq!(
            texts(&s, FilterKind::LinkedFrom, true),
            vec!["draft".to_string()]
        );
        assert!(texts(&s, FilterKind::LinksTo, true).is_empty());
    }

    #[test]
    fn search_forward_links_excluded_long() {
        let s = SearchTerms::from_query_string("-fwd:draft");
        assert_eq!(
            texts(&s, FilterKind::LinkedFrom, true),
            vec!["draft".to_string()]
        );
    }

    #[test]
    fn search_backlinks_filename_section_chars() {
        // Confirm the remapped chars land in the right fields.
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("<spec"),
                FilterKind::LinksTo,
                false
            ),
            vec!["spec".to_string()]
        );
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("=file"),
                FilterKind::Name,
                false
            ),
            vec!["file".to_string()]
        );
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("@title"),
                FilterKind::Heading,
                false
            ),
            vec!["title".to_string()]
        );
    }

    #[test]
    fn search_label_short() {
        let s = SearchTerms::from_query_string("#important");
        assert_eq!(labels(&s, false), vec![LabelFilter::exact("important")]);
        assert!(texts(&s, FilterKind::Text, false).is_empty());
    }

    #[test]
    fn search_label_long() {
        let s = SearchTerms::from_query_string("lb:important");
        assert_eq!(labels(&s, false), vec![LabelFilter::exact("important")]);
    }

    #[test]
    fn search_label_case_normalized() {
        let s = SearchTerms::from_query_string("#Important");
        assert_eq!(labels(&s, false), vec![LabelFilter::exact("important")]);
    }

    #[test]
    fn search_label_excluded_short() {
        // Canonical excluded forms are `-#draft` and `-lb:draft`.
        let s2 = SearchTerms::from_query_string("-#draft");
        assert_eq!(labels(&s2, true), vec![LabelFilter::exact("draft")]);
        let s3 = SearchTerms::from_query_string("-lb:draft");
        assert_eq!(labels(&s3, true), vec![LabelFilter::exact("draft")]);
    }

    #[test]
    fn search_multiple_labels() {
        let s = SearchTerms::from_query_string("#a #b lb:c");
        let mut names: Vec<String> = labels(&s, false).into_iter().map(|l| l.name).collect();
        names.sort();
        assert_eq!(names, vec!["a", "b", "c"]);
    }

    #[test]
    fn search_label_mixed_with_term() {
        let s = SearchTerms::from_query_string("meeting #important");
        assert_eq!(labels(&s, false), vec![LabelFilter::exact("important")]);
        assert_eq!(
            texts(&s, FilterKind::Text, false),
            vec!["meeting".to_string()]
        );
    }

    #[test]
    fn search_bare_hash_is_dropped() {
        let s = SearchTerms::from_query_string("#");
        assert!(labels(&s, false).is_empty());
        assert!(texts(&s, FilterKind::Text, false).is_empty());
    }

    #[test]
    fn search_labels_are_deduped() {
        let s = SearchTerms::from_query_string("#foo #foo lb:foo #bar");
        assert_eq!(
            labels(&s, false),
            vec![LabelFilter::exact("foo"), LabelFilter::exact("bar")]
        );
    }

    #[test]
    fn excluded_labels_are_deduped() {
        let s = SearchTerms::from_query_string("-#draft -lb:draft -#old");
        assert_eq!(
            labels(&s, true),
            vec![LabelFilter::exact("draft"), LabelFilter::exact("old")]
        );
    }

    #[test]
    fn exclusion_short_forms_parse_to_excluded_fields() {
        // Locks the lexer's head rule (`token_head` in `query_lexer`): a `-`
        // before a field prefix negates that field, so each excluded short
        // form must land in its own field.
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("-=foo"),
                FilterKind::Name,
                true
            ),
            vec!["foo"]
        );
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("-<foo"),
                FilterKind::LinksTo,
                true
            ),
            vec!["foo"]
        );
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("->foo"),
                FilterKind::LinkedFrom,
                true
            ),
            vec!["foo"]
        );
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("-@foo"),
                FilterKind::Heading,
                true
            ),
            vec!["foo"]
        );
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("-/foo"),
                FilterKind::Path,
                true
            ),
            vec!["foo"]
        );
        assert_eq!(
            labels(&SearchTerms::from_query_string("-#foo"), true),
            vec![LabelFilter::exact("foo")]
        );
    }

    #[test]
    fn positive_short_forms_parse_to_fields() {
        // The positive counterparts of the exclusion short forms.
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("=foo"),
                FilterKind::Name,
                false
            ),
            vec!["foo"]
        );
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("<foo"),
                FilterKind::LinksTo,
                false
            ),
            vec!["foo"]
        );
        assert_eq!(
            texts(
                &SearchTerms::from_query_string(">foo"),
                FilterKind::LinkedFrom,
                false
            ),
            vec!["foo"]
        );
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("@foo"),
                FilterKind::Heading,
                false
            ),
            vec!["foo"]
        );
        assert_eq!(
            texts(
                &SearchTerms::from_query_string("/foo"),
                FilterKind::Path,
                false
            ),
            vec!["foo"]
        );
        assert_eq!(
            labels(&SearchTerms::from_query_string("#foo"), false),
            vec![LabelFilter::exact("foo")]
        );
    }

    #[test]
    fn from_query_string_caps_input_length() {
        let huge = "#a ".repeat(20_000); // 60 KB
        let s = SearchTerms::from_query_string(huge);
        // The cap is 8 KB; after dedup, labels has at most 1 entry.
        assert!(labels(&s, false).len() <= 1);
    }

    #[test]
    fn with_order_inserts_into_plain_query() {
        use super::{with_order_directive, OrderField};
        assert_eq!(
            with_order_directive("hello world", OrderField::Title, true),
            "hello world or:title"
        );
        assert_eq!(
            with_order_directive("hello", OrderField::FileName, false),
            "hello -or:file"
        );
    }

    #[test]
    fn with_order_replaces_existing_directive() {
        use super::{with_order_directive, OrderField};
        assert_eq!(
            with_order_directive("foo or:title bar", OrderField::FileName, true),
            "foo bar or:file"
        );
        assert_eq!(
            with_order_directive("-or:file foo", OrderField::Title, true),
            "foo or:title"
        );
        assert_eq!(
            with_order_directive("foo ^title", OrderField::Title, false),
            "foo -or:title"
        );
        assert_eq!(
            with_order_directive("-^file foo", OrderField::FileName, true),
            "foo or:file"
        );
    }

    #[test]
    fn quote_query_term_wraps_only_when_whitespace() {
        use super::quote_query_term;
        assert_eq!(quote_query_term("spec"), "spec");
        assert_eq!(quote_query_term("my note"), "\"my note\"");
        // Round-trips through the parser as a single link target.
        let s = SearchTerms::from_query_string(format!("<{}", quote_query_term("my note")));
        assert_eq!(
            texts(&s, FilterKind::LinksTo, false),
            vec!["my note".to_string()]
        );
    }

    #[test]
    fn strip_order_removes_directive_keeps_rest() {
        use super::strip_order_directive;
        assert_eq!(strip_order_directive("foo or:title bar"), "foo bar");
        assert_eq!(strip_order_directive("-^file <{note}"), "<{note}");
        assert_eq!(strip_order_directive("<{note}"), "<{note}");
        assert_eq!(strip_order_directive("or:title"), "");
    }

    #[test]
    fn with_order_empty_query_yields_bare_directive() {
        use super::{with_order_directive, OrderField};
        assert_eq!(
            with_order_directive("", OrderField::Title, true),
            "or:title"
        );
    }

    #[test]
    fn with_order_roundtrips_through_parser() {
        use super::{with_order_directive, OrderBy, OrderField, SearchTerms};
        let q = with_order_directive("note text", OrderField::Title, false);
        let st = SearchTerms::from_query_string(&q);
        assert!(matches!(
            st.order_by().first(),
            Some(OrderBy::Title { asc: false })
        ));
        assert!(texts(&st, FilterKind::Text, false)
            .iter()
            .any(|t| t == "note"));
    }

    #[test]
    fn with_order_strips_all_existing_directives() {
        use super::{with_order_directive, OrderField};
        assert_eq!(
            with_order_directive("or:title foo -or:file", OrderField::FileName, true),
            "foo or:file"
        );
    }

    #[test]
    fn bare_prefix_terms_are_dropped() {
        // None of these bare prefixes should produce a term.
        for q in &[
            "=", "<", ">", "@", "/", "#", "-", "-=", "-<", "->", "-@", "-/", "-#", "name:", "lk:",
            "fwd:", "in:", "pt:", "lb:", "-name:", "-lk:", "-fwd:", "-in:", "-pt:", "-lb:",
        ] {
            let s = SearchTerms::from_query_string(*q);
            assert!(s.filters().is_empty(), "{q:?} produced {:?}", s.filters());
        }
    }

    #[test]
    fn property_order_round_trips_quoted_key() {
        use super::{with_order_directive, OrderField};
        let q = with_order_directive("#work", OrderField::Property("due date".into()), false);
        assert_eq!(q, "#work -or:prop:\"due date\"");
        let st = SearchTerms::from_query_string(&q);
        match st.order_by() {
            [OrderBy::Property { key, asc }] => {
                assert_eq!(key, "due date");
                assert!(!asc);
            }
            other => panic!("expected one property order, got {other:?}"),
        }
    }

    #[test]
    fn property_order_is_replaced_not_piled() {
        use super::{with_order_directive, OrderField};
        let q = with_order_directive("x", OrderField::Property("due".into()), true);
        assert_eq!(q, "x or:prop:due");
        let q = with_order_directive(&q, OrderField::FileName, true);
        assert_eq!(q, "x or:file");
        let q = with_order_directive("x ^%due", OrderField::Property("prio".into()), true);
        assert_eq!(q, "x or:prop:prio");
    }
    // ---- to_query_string / unparsed ----

    /// `parse(to_query_string(parse(q))) == parse(q)`, and a second pass is
    /// stable text.
    fn assert_round_trips(q: &str) {
        let parsed = SearchTerms::from_query_string(q);
        let written = parsed.to_query_string();
        let reparsed = SearchTerms::from_query_string(&written);
        assert_eq!(reparsed, parsed, "query {q:?} written as {written:?}");
        assert_eq!(reparsed.to_query_string(), written, "unstable for {q:?}");
    }

    const ROUND_TRIP_CORPUS: &[&str] = &[
        "",
        "meeting",
        "meeting notes",
        "\"two words\" other",
        "'it has \"quotes\"' x",
        "-cancelled",
        "-\"two words\"",
        "\"-dash first\"",
        "\"#notatag\" -\"#nottag\"",
        "\"name:literal\"",
        "\"or:literal\"",
        "kimu*",
        "@meeting -@temp",
        "in:meeting",
        "=tasks -=drafts",
        "name:\"my note\"",
        "/journal/2024 -/archive",
        "pt:\"my folder/sub\"",
        "#finance #Finance -#draft",
        "lb:\"my tag\"",
        "<projects >projects <work/projects",
        "lk:spec -lk:old fwd:index -fwd:gone",
        "<\"my note\" ->\"my note\"",
        "<{note} >{note} ={note}",
        "%due",
        "-%due",
        "%priority>=2 %priority<9 %status!=done %rank>1 %rank<=7",
        "%status=\"in progress\"",
        "%\"due date\"<2025-01-01",
        "%\"due date\"=\"end of year\"",
        "%\"due date\"",
        "%tags=proj*",
        "%tags=\"proj*\"",
        "%title=\"=x\"",
        "prop:status=done -prop:status=wip",
        "x ^title",
        "x -^title",
        "x ^file",
        "x ^%due",
        "x -^%due",
        "x ^%\"due date\"",
        "x or:title -or:prop:rank",
        "meeting #urgent -#draft @work =tasks /journal <a >b %p>1 ^file",
        "caf\u{e9} #T\u{e9}l\u{e9}",
    ];

    #[test]
    fn round_trip_corpus() {
        for q in ROUND_TRIP_CORPUS {
            assert_round_trips(q);
        }
    }

    #[test]
    fn to_query_string_uses_short_forms_and_groups() {
        let st =
            SearchTerms::from_query_string("lb:urgent -name:\"my note\" meeting prop:due ^title");
        assert_eq!(
            st.to_query_string(),
            "meeting #urgent -=\"my note\" %due ^title"
        );
        assert_eq!(SearchTerms::default().to_query_string(), "");
    }

    #[test]
    fn terms_that_look_like_syntax_are_quoted() {
        let text = |v: &str, negated| Filter::parse(FilterKind::Text, negated, v, false).unwrap();
        let st = SearchTerms::new(
            [
                text("#x", false),
                text("-y", false),
                text("name:z", false),
                text("or:t", false),
                text("#x", true),
                text("plain", true),
            ],
            vec![],
            vec![],
        );
        let written = st.to_query_string();
        assert_eq!(SearchTerms::from_query_string(&written), st, "{written}");
    }

    #[test]
    fn values_holding_both_quote_kinds_do_not_panic() {
        let st = SearchTerms::new(
            [Filter::parse(FilterKind::Text, false, "a \"b\" 'c'", false).unwrap()],
            vec![],
            vec![],
        );
        let _ = st.to_query_string();
    }

    #[test]
    fn unparsed_keeps_discarded_tokens_verbatim() {
        let st = SearchTerms::from_query_string("a # lk: %status=");
        assert_eq!(texts(&st, FilterKind::Text, false), vec!["a"]);
        assert_eq!(st.unparsed(), vec!["#", "lk:", "%status="]);
        assert!(
            labels(&st, false).is_empty()
                && texts(&st, FilterKind::LinksTo, false).is_empty()
                && props(&st, false).is_empty()
        );

        // An unknown sort key and a malformed operator.
        let st = SearchTerms::from_query_string("^bogus %k<>x");
        assert_eq!(st.unparsed(), vec!["^bogus", "%k<>x"]);
        assert!(st.order_by().is_empty() && props(&st, false).is_empty());

        // Empty quotes.
        let st = SearchTerms::from_query_string("\"\" b");
        assert_eq!(texts(&st, FilterKind::Text, false), vec!["b"]);
        assert_eq!(st.unparsed(), vec!["\"\""]);
    }

    #[test]
    fn unterminated_quote_runs_to_the_end_and_is_kept() {
        let st = SearchTerms::from_query_string("a #t \"open quote #x");
        assert_eq!(texts(&st, FilterKind::Text, false), vec!["a"]);
        assert_eq!(labels(&st, false), vec![LabelFilter::exact("t")]);
        assert_eq!(st.unparsed(), vec!["\"open quote #x"]);
        assert_eq!(st.to_query_string(), "a #t \"open quote #x");
        assert_round_trips("a #t \"open quote #x");
    }

    #[test]
    fn clean_queries_have_no_unparsed_tokens() {
        let st = SearchTerms::from_query_string("a #b <c %d=e ^title -x");
        assert!(st.unparsed().is_empty());
    }

    #[test]
    fn unparsed_does_not_change_what_the_query_matches() {
        // Everything else is identical with or without the dead tokens.
        let clean = SearchTerms::from_query_string("a #b");
        let with_junk = SearchTerms::from_query_string("a # #b lk:");
        assert_eq!(clean.filters(), with_junk.filters());
        assert_eq!(clean.order_by(), with_junk.order_by());
    }

    #[test]
    fn round_trip_keeps_unparsed_tokens() {
        for q in ["# lk:", "a ^bogus b", "%k<>x #t", "x \"\" y"] {
            assert_round_trips(q);
        }
    }

    #[test]
    fn oversized_queries_are_still_truncated() {
        let long = "a ".repeat(super::MAX_QUERY_LEN);
        let st = SearchTerms::from_query_string(&long);
        assert!(st.to_query_string().len() <= super::MAX_QUERY_LEN);
    }

    #[test]
    fn round_trip_when_a_token_is_only_partly_consumed() {
        // Found by fuzzing: an empty quote pair after a prefix ends the token
        // early, and the rest is a token of its own.
        for q in ["-\"\"q w\"", "-''<", "-''=<=", "#\"\"x", "%\"\"a b"] {
            assert_round_trips(q);
        }
    }

    /// A seeded fuzz over glued-together fragments of the syntax: whatever the
    /// parser makes of them, writing the result back and parsing again gives
    /// the same terms. Property filters (`%`) are left out: a key or value
    /// that itself starts with a quote can't always be written back.
    #[test]
    fn round_trip_holds_for_random_fragments() {
        const PIECES: [&str; 20] = [
            "a", "b c", "#", "-", "<", ">", "=", "lk:", "name:", "\"", "'", "^", "title", "x*",
            "@", "/", " ", "or:", "-^", "\"\"",
        ];
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..30_000 {
            let len = 1 + (next() % 7) as usize;
            let q: String = (0..len)
                .map(|_| PIECES[(next() % PIECES.len() as u64) as usize])
                .collect();
            assert_round_trips(&q);
        }
    }

    #[test]
    fn property_filters_built_from_fields_match_what_parsing_gives() {
        let built = PropertyFilter::compare("Due Date", PropertyOp::Ge, " 2025-01-01 ").unwrap();
        let parsed = PropertyFilter::parse("\"Due Date\">=2025-01-01").unwrap();
        assert_eq!(built, parsed);
        let built = PropertyFilter::compare("Status", PropertyOp::Eq, "Do*").unwrap();
        assert_eq!(built, PropertyFilter::parse("status=do*").unwrap());
        assert_eq!(
            PropertyFilter::exists("R\u{e9}sum\u{e9}").unwrap(),
            PropertyFilter::parse("resume").unwrap()
        );
        assert_eq!(PropertyFilter::compare("k", PropertyOp::Eq, "  "), None);
        assert_eq!(PropertyFilter::compare("", PropertyOp::Eq, "v"), None);
        assert_eq!(PropertyFilter::exists("  "), None);
    }

    // ---- query lexer agreement (design/plans/2026-12-11-query-lexer-plan.md) ----

    const AGREEMENT_INPUTS: &[&str] = &[
        "-\"foo bar\" baz",
        "-\"x < y\"",
        "-\"a ^title b\"",
        "a #t \"open quote #x",
        "%\"due date\"<2025-01-01 ^%\"due date\" %k=\"in progress\"",
        "-\"\"q w\"",
        "a\tb c\u{a0}d",
        "#\"big project\" -lb:'x y' <\"my note\" name:z",
    ];

    /// The token spans the parser reads: those of the query lexer, which
    /// `from_query_string` loops over. `the_parser_spans_of_the_agreement_inputs`
    /// pins them to what the old parser loop consumed.
    fn parser_token_spans(query: &str) -> Vec<std::ops::Range<usize>> {
        super::lex_query(query)
            .into_iter()
            .map(|t| t.span)
            .collect()
    }

    /// Scanner C: the spans of `query_token_spans`, grouped into tokens. A
    /// token is `-`, prefix and value spans in a row. A new token starts
    /// after whitespace, and after a value span, because C ends a token at
    /// its value (a closing quote ends it with no space after it: `-""q`).
    fn scanner_c_spans(query: &str) -> Vec<std::ops::Range<usize>> {
        use super::QueryTokenClass as C;
        let mut tokens: Vec<std::ops::Range<usize>> = Vec::new();
        let mut open = false;
        for span in super::query_token_spans(query) {
            match tokens.last_mut() {
                Some(last) if open && last.end == span.range.start => last.end = span.range.end,
                _ => tokens.push(span.range.clone()),
            }
            open = matches!(span.class, C::Negation | C::FieldKey);
        }
        tokens
    }

    #[test]
    fn strip_keeps_the_parser_tokens() {
        // The lexed tokens of the stripped query are the parser's tokens of
        // the query, without the order directives: strip never glues two
        // tokens together or splits one.
        for q in AGREEMENT_INPUTS.iter().chain(ROUND_TRIP_CORPUS) {
            let kept: Vec<&str> = super::lex_query(q)
                .into_iter()
                .filter(|t| t.field != super::QueryField::Order || t.unterminated)
                .map(|t| &q[t.span])
                .collect();
            let stripped = super::strip_order_directive(q);
            let got: Vec<&str> = parser_token_spans(&stripped)
                .into_iter()
                .map(|r| &stripped[r])
                .collect();
            assert_eq!(got, kept, "{q:?}");
        }
    }

    #[test]
    fn rewriters_keep_an_excluded_phrase_whole() {
        use super::{strip_order_directive, with_order_directive, OrderField};
        assert_eq!(expand_bare_note_prefixes("-\"x < y\"", "T"), "-\"x < y\"");
        assert_eq!(
            with_order_directive("-\"a ^title b\"", OrderField::FileName, true),
            "-\"a ^title b\" or:file"
        );
        assert_eq!(
            strip_order_directive("-\"foo bar\" baz"),
            "-\"foo bar\" baz"
        );
    }

    #[test]
    fn a_sort_set_after_an_open_quote_takes_effect() {
        use super::{with_order_directive, OrderField};
        let q = with_order_directive("foo \"bar", OrderField::Title, true);
        assert_eq!(q, "foo or:title \"bar");
        assert_eq!(SearchTerms::from_query_string(&q).order_by().len(), 1);
    }

    #[test]
    fn a_sort_set_replaces_the_directive_before_an_open_quote() {
        use super::{with_order_directive, OrderField};
        let q = with_order_directive("foo or:title \"bar", OrderField::FileName, false);
        assert_eq!(q, "foo -or:file \"bar");
    }

    #[test]
    fn strip_keeps_an_unterminated_token_as_written() {
        // The old strip split the words of an open quote, dropped the ones
        // that looked like a sort, and joined the rest with single spaces.
        assert_eq!(
            super::strip_order_directive("foo \"bar ^title"),
            "foo \"bar ^title"
        );
        assert_eq!(super::strip_order_directive("\"open  two"), "\"open  two");
    }

    #[test]
    fn strip_keeps_an_unterminated_sort_key_whole() {
        // The parser drops the unterminated token; strip keeps the user's
        // text. The old strip turned `-^"b c` into `c`.
        assert_eq!(super::strip_order_directive("x -^\"b c"), "x -^\"b c");
        let q = super::with_order_directive("x -^\"b c", super::OrderField::Title, true);
        assert_eq!(q, "x or:title -^\"b c");
    }

    #[test]
    fn strip_removes_a_sort_glued_after_an_excluded_phrase() {
        // The parser reads `or:file` after `-"a b"` as a sort of its own.
        // The old strip kept it, so a sort set afterwards lost to it.
        use super::{strip_order_directive, with_order_directive, OrderField};
        assert_eq!(strip_order_directive("-\"a b\"or:file x"), "-\"a b\" x");
        assert_eq!(
            with_order_directive("-\"a b\"or:file x", OrderField::Title, true),
            "-\"a b\" x or:title"
        );
        assert_eq!(strip_order_directive("-\"\"^file"), "-\"\"");
        // A pin, no change: the old strip removed this one too.
        assert_eq!(strip_order_directive("\"a b\"or:file x"), "\"a b\" x");
    }

    #[test]
    fn a_bare_prefix_before_trailing_whitespace_expands() {
        // Trailing whitespace belongs to no token, so `<` is bare, as the
        // parser reads it.
        assert_eq!(expand_bare_note_prefixes("<\t", "T"), "<T\t");
        assert_eq!(expand_bare_note_prefixes("x =\u{a0}", "T"), "x =T\u{a0}");
    }

    #[test]
    fn highlight_spans_follow_the_lexer() {
        for q in AGREEMENT_INPUTS.iter().chain(ROUND_TRIP_CORPUS) {
            assert_eq!(scanner_c_spans(q), parser_token_spans(q), "{q:?}");
        }
    }

    #[test]
    fn agreement_inputs_round_trip() {
        for q in AGREEMENT_INPUTS {
            assert_round_trips(q);
        }
    }

    #[test]
    fn the_parser_spans_of_the_agreement_inputs() {
        // What the old parser loop (`extract_and_consume`) consumed for each
        // input, recorded before the loop moved onto the lexer.
        let want: [&[&str]; 8] = [
            &["-\"foo bar\"", "baz"],
            &["-\"x < y\""],
            &["-\"a ^title b\""],
            &["a", "#t", "\"open quote #x"],
            &[
                "%\"due date\"<2025-01-01",
                "^%\"due date\"",
                "%k=\"in progress\"",
            ],
            &["-\"\"", "q", "w\""],
            &["a\tb", "c\u{a0}d"],
            &["#\"big project\"", "-lb:'x y'", "<\"my note\"", "name:z"],
        ];
        for (q, want) in AGREEMENT_INPUTS.iter().zip(want) {
            let got: Vec<&str> = parser_token_spans(q).into_iter().map(|r| &q[r]).collect();
            assert_eq!(got, want, "{q:?}");
        }
    }
}
