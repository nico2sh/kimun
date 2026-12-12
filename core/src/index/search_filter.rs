//! A search filter: one condition of a search, as the parser reads it from a
//! query token (ADR 0084). The parser decides its match mode once, here, by
//! the rule each kind had before.

use crate::index::search_terms::{LabelFilter, PropertyFilter};
use crate::nfs::PATH_SEPARATOR;

/// What a search filter tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterKind {
    /// A bare full-text term.
    Text,
    /// `@` / `in:`: a heading or a path segment.
    Heading,
    /// `=` / `name:`: the note name.
    Name,
    /// `/` / `pt:`: the note path.
    Path,
    /// `<` / `lk:`: notes that link to the named note.
    LinksTo,
    /// `>` / `fwd:`: notes that the named note links to.
    LinkedFrom,
    /// `#` / `lb:`: a label.
    Label,
    /// `%` / `prop:`: a frontmatter property.
    Property,
}

/// The filter kinds that BM25 scores, each with whether its terms also match
/// through their stems. Positive filters only (ADR 0070). The scoring
/// expression and [`SearchTerms::is_ranked`](crate::SearchTerms::is_ranked)
/// both read this list, so they cannot disagree. The FTS column of each kind
/// stays with the SQL builder.
pub(crate) const SCORED_KINDS: [(FilterKind, bool); 2] =
    [(FilterKind::Text, true), (FilterKind::Heading, false)];

/// How a pattern value matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatchMode {
    /// The value as it is.
    Literal,
    /// The value starts the match: a text term with a trailing `*`, or a
    /// path with no `*` and no trailing separator.
    Prefix,
    /// The value is anywhere in the match: a note name with no `*`.
    Substring,
    /// The folder itself: a path with a trailing separator and no `*`.
    Directory,
    /// A `*` anywhere is a wildcard: names, paths and links.
    Wildcard,
}

/// The value of a search filter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FilterValue {
    /// Text as written, `*` and separators included. The index reads `mode`
    /// and strips what the mode names.
    Pattern { text: String, mode: MatchMode },
    /// A label, with its own wildcard rule (ADR 0081, decision 4).
    Label(LabelFilter),
    /// A property test.
    Property(PropertyFilter),
}

/// One condition of a search: a kind, whether it is negated, and a value
/// with its match mode.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Filter {
    kind: FilterKind,
    negated: bool,
    value: FilterValue,
}

impl Filter {
    /// The filter a query value gives, with its match mode. `None` for an
    /// empty value, and for a property value that `PropertyFilter::parse`
    /// rejects. `raw` is the value as the lexer gives it, without its
    /// quotes. `quoted` says whether it was quoted.
    pub fn parse(kind: FilterKind, negated: bool, raw: &str, quoted: bool) -> Option<Filter> {
        if raw.is_empty() {
            return None;
        }
        let value = match kind {
            FilterKind::Label => FilterValue::Label(LabelFilter::parsed(raw, quoted)),
            FilterKind::Property => FilterValue::Property(PropertyFilter::parse(raw)?),
            _ => FilterValue::Pattern {
                text: raw.to_string(),
                mode: pattern_mode(kind, raw, quoted),
            },
        };
        Some(Filter {
            kind,
            negated,
            value,
        })
    }

    /// A label filter.
    pub fn label(label: LabelFilter, negated: bool) -> Filter {
        Filter {
            kind: FilterKind::Label,
            negated,
            value: FilterValue::Label(label),
        }
    }

    /// A property filter.
    pub fn property(property: PropertyFilter, negated: bool) -> Filter {
        Filter {
            kind: FilterKind::Property,
            negated,
            value: FilterValue::Property(property),
        }
    }

    pub fn kind(&self) -> FilterKind {
        self.kind
    }

    pub fn negated(&self) -> bool {
        self.negated
    }

    pub fn value(&self) -> &FilterValue {
        &self.value
    }

    /// The pattern text, or the label name. `None` for a property.
    pub fn text(&self) -> Option<&str> {
        match &self.value {
            FilterValue::Pattern { text, .. } => Some(text),
            FilterValue::Label(label) => Some(&label.name),
            FilterValue::Property(_) => None,
        }
    }

    /// The label of a label filter.
    pub fn as_label(&self) -> Option<&LabelFilter> {
        match &self.value {
            FilterValue::Label(label) => Some(label),
            _ => None,
        }
    }

    /// The property test of a property filter.
    pub fn as_property(&self) -> Option<&PropertyFilter> {
        match &self.value {
            FilterValue::Property(property) => Some(property),
            _ => None,
        }
    }

    /// True for a literal text or `@` value that reads as a prefix without
    /// quotes (`"foo*"`). A writer must quote it to keep it literal.
    pub fn needs_quotes_to_stay_literal(&self) -> bool {
        match (&self.value, self.kind) {
            (
                FilterValue::Pattern {
                    text,
                    mode: MatchMode::Literal,
                },
                FilterKind::Text | FilterKind::Heading,
            ) => pattern_mode(self.kind, text, false) == MatchMode::Prefix,
            _ => false,
        }
    }

    /// The pattern mode. `None` for a label and a property.
    pub fn mode(&self) -> Option<MatchMode> {
        match &self.value {
            FilterValue::Pattern { mode, .. } => Some(*mode),
            _ => None,
        }
    }
}

/// The match mode of a pattern kind, by the rule each kind had before the
/// filter list, but for a quoted text or `@` value. Labels and properties
/// have their own value types.
fn pattern_mode(kind: FilterKind, raw: &str, quoted: bool) -> MatchMode {
    let star = raw.contains('*');
    match kind {
        // In quotes, a trailing `*` is literal, as for labels and
        // properties (ADR 0084, decision 6).
        FilterKind::Text | FilterKind::Heading => {
            if !quoted && raw.len() > 1 && raw.ends_with('*') {
                MatchMode::Prefix
            } else {
                MatchMode::Literal
            }
        }
        FilterKind::Name if star => MatchMode::Wildcard,
        FilterKind::Name => MatchMode::Substring,
        FilterKind::Path if star => MatchMode::Wildcard,
        FilterKind::Path if raw.ends_with(PATH_SEPARATOR) => MatchMode::Directory,
        FilterKind::Path => MatchMode::Prefix,
        FilterKind::LinksTo | FilterKind::LinkedFrom if star => MatchMode::Wildcard,
        FilterKind::LinksTo | FilterKind::LinkedFrom => MatchMode::Literal,
        FilterKind::Label | FilterKind::Property => {
            unreachable!("labels and properties are not patterns")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(kind: FilterKind, raw: &str) -> Option<MatchMode> {
        Filter::parse(kind, false, raw, false).and_then(|f| f.mode())
    }

    #[test]
    fn text_mode_follows_todays_rule() {
        for kind in [FilterKind::Text, FilterKind::Heading] {
            assert_eq!(mode(kind, "foo*"), Some(MatchMode::Prefix));
            assert_eq!(mode(kind, "foo"), Some(MatchMode::Literal));
            assert_eq!(mode(kind, "f*o"), Some(MatchMode::Literal));
            // A lone `*` has no text before it.
            assert_eq!(mode(kind, "*"), Some(MatchMode::Literal));
        }
    }

    #[test]
    fn name_mode_follows_todays_rule() {
        assert_eq!(mode(FilterKind::Name, "pl*"), Some(MatchMode::Wildcard));
        assert_eq!(mode(FilterKind::Name, "p*n"), Some(MatchMode::Wildcard));
        assert_eq!(mode(FilterKind::Name, "plan"), Some(MatchMode::Substring));
    }

    #[test]
    fn path_mode_follows_todays_rule() {
        assert_eq!(mode(FilterKind::Path, "wo*"), Some(MatchMode::Wildcard));
        assert_eq!(mode(FilterKind::Path, "work*/"), Some(MatchMode::Wildcard));
        assert_eq!(mode(FilterKind::Path, "work/"), Some(MatchMode::Directory));
        assert_eq!(mode(FilterKind::Path, "work"), Some(MatchMode::Prefix));
    }

    #[test]
    fn link_mode_follows_todays_rule() {
        for kind in [FilterKind::LinksTo, FilterKind::LinkedFrom] {
            assert_eq!(mode(kind, "sp*"), Some(MatchMode::Wildcard));
            assert_eq!(mode(kind, "work/spec"), Some(MatchMode::Literal));
        }
    }

    #[test]
    fn label_mode_follows_todays_rule() {
        let f = Filter::parse(FilterKind::Label, true, "Sub/*", false).unwrap();
        assert_eq!(
            f.value(),
            &FilterValue::Label(LabelFilter::from_term("Sub/*"))
        );
        assert!(f.negated());
        assert_eq!(f.text(), Some("sub/*"));
        assert_eq!(f.mode(), None);
        let f = Filter::parse(FilterKind::Label, false, "a*b", true).unwrap();
        assert_eq!(f.value(), &FilterValue::Label(LabelFilter::exact("a*b")));
    }

    #[test]
    fn property_mode_follows_todays_rule() {
        let f = Filter::parse(FilterKind::Property, false, "status=done", false).unwrap();
        assert_eq!(
            f.value(),
            &FilterValue::Property(PropertyFilter::parse("status=done").unwrap())
        );
        assert_eq!(f.text(), None);
        assert_eq!(f.mode(), None);
        // A value `PropertyFilter::parse` rejects gives no filter.
        assert_eq!(
            Filter::parse(FilterKind::Property, false, "=x", false),
            None
        );
    }

    #[test]
    fn the_pattern_text_stays_as_written() {
        let f = Filter::parse(FilterKind::Path, true, "Work/", false).unwrap();
        assert_eq!(f.kind(), FilterKind::Path);
        assert!(f.negated());
        assert_eq!(f.text(), Some("Work/"));
        assert_eq!(
            f.value(),
            &FilterValue::Pattern {
                text: "Work/".into(),
                mode: MatchMode::Directory
            }
        );
    }

    #[test]
    fn the_label_and_property_constructors_match_the_parse() {
        assert_eq!(
            Filter::label(LabelFilter::exact("x"), true),
            Filter::parse(FilterKind::Label, true, "x", false).unwrap()
        );
        assert_eq!(
            Filter::property(PropertyFilter::parse("k").unwrap(), false),
            Filter::parse(FilterKind::Property, false, "k", false).unwrap()
        );
    }

    #[test]
    fn an_empty_value_gives_no_filter() {
        for kind in [
            FilterKind::Text,
            FilterKind::Heading,
            FilterKind::Name,
            FilterKind::Path,
            FilterKind::LinksTo,
            FilterKind::LinkedFrom,
            FilterKind::Label,
            FilterKind::Property,
        ] {
            assert_eq!(Filter::parse(kind, false, "", false), None);
        }
    }

    #[test]
    fn a_quoted_trailing_star_is_literal() {
        for kind in [FilterKind::Text, FilterKind::Heading] {
            assert_eq!(
                Filter::parse(kind, false, "foo*", true).unwrap().mode(),
                Some(MatchMode::Literal)
            );
            assert_eq!(
                Filter::parse(kind, false, "foo*", false).unwrap().mode(),
                Some(MatchMode::Prefix)
            );
        }
    }
}
