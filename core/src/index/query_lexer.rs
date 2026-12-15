//! The query lexer: cuts a search query into query tokens (adr/0083).
//!
//! The grammar is the one the parser always had, quirks included:
//!
//! 1. Before a token, any Unicode whitespace is skipped.
//! 2. The token head: a field prefix (`-` optional, long form before the
//!    sigil), then an order directive (`-or:`, `or:`, `-^`, `^`), then a lone
//!    `-` (an excluded term). Anything else is a bare term.
//! 3. A property value or a sort value can carry a quote past a space
//!    (`%"due date"<x`, `^%"due date"`). Its value is the raw bytes after the
//!    prefix, quotes included, and it is not marked quoted.
//! 4. Any other value that starts with `"` or `'` is quoted. It ends at the
//!    next quote of the same kind, and the token ends there too, even with no
//!    space after it: `-""q` is the token `-""` and then the token `q`.
//! 5. An unquoted value ends at the next ASCII space only. A tab or a
//!    no-break space inside a token is part of it.
//! 6. A quote that never closes makes the token unterminated. It runs to the
//!    end of the query.
//!
//! Trailing whitespace of the query belongs to no token.

use std::ops::Range;

/// The sigil of an order directive (`^title`).
pub(crate) const ORDER_CHAR: &str = "^";
/// The long form of an order directive, without its `:` (`or:title`).
pub(crate) const ORDER_LETTER: &str = "or";
/// The characters a property operator is made of.
pub(crate) const OPERATOR_CHARS: [char; 4] = ['=', '!', '<', '>'];

/// What a query token filters on. The names follow the query builder rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueryField {
    /// A bare full-text term (`meeting`, `-cancelled`).
    Term,
    /// `@` / `in:`: a breadcrumb, any path segment.
    Heading,
    /// `=` / `name:`: the file name.
    Name,
    /// `/` / `pt:`: the full path.
    Path,
    /// `#` / `lb:`: a label.
    Label,
    /// `<` / `lk:`: notes that link to the target.
    LinksTo,
    /// `>` / `fwd:`: notes the target links to.
    LinkedFrom,
    /// `%` / `prop:`: a property filter.
    Property,
    /// `^` / `or:`: an order directive. Ascending is `!negated`.
    Order,
}

/// One query token. All ranges are byte ranges of the lexed query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryToken {
    /// The whole token, `-` and prefix included.
    pub span: Range<usize>,
    /// The token starts with a `-`: an exclusion, or a descending order.
    pub negated: bool,
    /// What the token filters on.
    pub field: QueryField,
    /// The prefix as written (`#`, `lb:`, `^`, `or:`), without the `-`.
    /// Empty for a bare term and for a lone `-`.
    pub prefix: Range<usize>,
    /// The value as the parser reads it: inside the quotes for a quoted
    /// value, the raw bytes after the prefix otherwise (rule 3 included).
    /// For an unterminated quoted value, from after the opening quote to the
    /// end of the query.
    pub value: Range<usize>,
    /// The value is a quoted value (rule 4). False for rule 3 values.
    pub quoted: bool,
    /// The value is a property or sort value that quoting carries past a
    /// space (rule 3). Its quotes are inside `value`.
    pub carried: bool,
    /// The token is an unclosed quote that runs to the end (rule 6).
    pub unterminated: bool,
}

/// The field prefixes as (long, short, field), in the order they are tried.
/// The `-` of an exclusion is read before the table, so the table holds only
/// the positive forms.
const FIELD_PREFIXES: [(&str, &str, QueryField); 7] = [
    ("name:", "=", QueryField::Name),
    ("lk:", "<", QueryField::LinksTo),
    ("fwd:", ">", QueryField::LinkedFrom),
    ("in:", "@", QueryField::Heading),
    ("pt:", "/", QueryField::Path),
    ("lb:", "#", QueryField::Label),
    ("prop:", "%", QueryField::Property),
];

/// The field prefix `s` starts with (positive form, no `-`) and its length.
/// An order directive is not a field prefix here.
pub(crate) fn field_prefix(s: &str) -> Option<(QueryField, usize)> {
    FIELD_PREFIXES.iter().find_map(|(long, short, field)| {
        if s.starts_with(long) {
            Some((*field, long.len()))
        } else if s.starts_with(short) {
            Some((*field, short.len()))
        } else {
            None
        }
    })
}

/// The length of the order directive `s` starts with (`^` or `or:`, no `-`).
pub(crate) fn order_directive_len(s: &str) -> Option<usize> {
    if s.starts_with(ORDER_CHAR) {
        Some(ORDER_CHAR.len())
    } else if s
        .strip_prefix(ORDER_LETTER)
        .is_some_and(|after| after.starts_with(':'))
    {
        Some(ORDER_LETTER.len() + 1)
    } else {
        None
    }
}

/// The head of the token at the start of `s` (rule 2): its field, its
/// negation, and the byte length of the `-` and of the prefix.
pub(crate) fn token_head(s: &str) -> (QueryField, bool, usize, usize) {
    let (negated, rest) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s),
    };
    let dash = usize::from(negated);
    if let Some((field, len)) = field_prefix(rest) {
        return (field, negated, dash, len);
    }
    if let Some(len) = order_directive_len(rest) {
        return (QueryField::Order, negated, dash, len);
    }
    (QueryField::Term, negated, dash, 0)
}

/// When `s` opens with a quote: `Some(Some(len))`, the byte length through
/// the matching closing quote, or `Some(None)` when it is never closed.
/// `None` when `s` does not start with a quote.
pub(crate) fn quoted_len(s: &str) -> Option<Option<usize>> {
    let quote = s.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    Some(s[1..].find(quote).map(|close| close + 2))
}

/// The byte length of a property term that quoting carries past a space: a
/// quoted key directly followed by an operator (`"due date"<2025-01-01`,
/// `"due date"="in progress"`), or a plain key whose value is quoted right
/// after the operator (`status="in progress"`). `Some(None)` when such a
/// quote is never closed; `None` when the term has neither shape, so the
/// ordinary token rules apply (that includes whole-term quoting,
/// `"status=in progress"`).
pub(crate) fn property_term_len(term: &str) -> Option<Option<usize>> {
    let op_len = |s: &str| s.chars().take_while(|c| OPERATOR_CHARS.contains(c)).count();
    if let Some(Some(key_len)) = quoted_len(term) {
        let rest = &term[key_len..];
        let ops = op_len(rest);
        if ops == 0 {
            return None;
        }
        let value = &rest[ops..];
        let value_len = match quoted_len(value) {
            Some(Some(n)) => n,
            Some(None) => return Some(None),
            None => value.find(' ').unwrap_or(value.len()),
        };
        return Some(Some(key_len + ops + value_len));
    }
    let token_end = term.find(' ').unwrap_or(term.len());
    let op_at = term[..token_end].find(OPERATOR_CHARS)?;
    let after_op = op_at + op_len(&term[op_at..]);
    quoted_len(&term[after_op..]).map(|len| len.map(|n| after_op + n))
}

/// The byte length of a sort term whose property key is quoted
/// (`%"due date"`, `prop:'due date'`); `Some(None)` when the quote is never
/// closed, `None` for any other sort term.
pub(crate) fn quoted_sort_key_len(term: &str) -> Option<Option<usize>> {
    let key = term
        .strip_prefix("prop:")
        .or_else(|| term.strip_prefix('%'))?;
    let prefix = term.len() - key.len();
    quoted_len(key).map(|len| len.map(|n| prefix + n))
}

/// The value length that quoting carries past a space for a token of
/// `field` (rule 3), if the value has that shape.
pub(crate) fn carried_len(field: QueryField, value: &str) -> Option<Option<usize>> {
    match field {
        QueryField::Property => property_term_len(value),
        QueryField::Order => quoted_sort_key_len(value),
        _ => None,
    }
}

/// Cuts `query` into query tokens, by the grammar in the module docs. The
/// lexer does not truncate: a caller that caps the query length does so
/// first.
pub fn lex_query(query: &str) -> Vec<QueryToken> {
    // Trailing whitespace belongs to no token, and an unquoted value or an
    // unterminated quote ends where the trimmed query ends.
    let src = query.trim_end();
    let end = src.len();
    let mut tokens = Vec::new();
    let mut pos = 0;
    while pos < end {
        let skip = src[pos..]
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(end - pos);
        pos += skip;
        if pos >= end {
            break;
        }
        let start = pos;
        let (field, negated, dash, prefix_len) = token_head(&src[start..]);
        let prefix = start + dash..start + dash + prefix_len;
        let value_start = prefix.end;
        let rest = &src[value_start..];
        let carried = carried_len(field, rest);
        let (value, quoted, unterminated, token_end) = match carried {
            Some(Some(len)) => (
                value_start..value_start + len,
                false,
                false,
                value_start + len,
            ),
            Some(None) => (value_start..end, false, true, end),
            None => match quoted_len(rest) {
                Some(Some(len)) => (
                    value_start + 1..value_start + len - 1,
                    true,
                    false,
                    value_start + len,
                ),
                Some(None) => (value_start + 1..end, true, true, end),
                None => {
                    let value_end = rest.find(' ').map_or(end, |i| value_start + i);
                    (value_start..value_end, false, false, value_end)
                }
            },
        };
        tokens.push(QueryToken {
            span: start..token_end,
            negated,
            field,
            prefix,
            value,
            quoted,
            carried: carried.is_some(),
            unterminated,
        });
        pos = token_end;
    }
    tokens
}

/// The query token whose value holds a cursor: what the query-box
/// completion needs. All ranges are byte ranges of the query.
#[cfg(any(test, feature = "toolkit"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryTokenAt {
    /// What the token filters on.
    pub field: QueryField,
    /// The token starts with a `-`.
    pub negated: bool,
    /// The value typed so far: from the value start to the cursor, without
    /// the opening quote.
    pub typed: String,
    /// Bytes of `typed` in the query: value start .. cursor.
    pub span: Range<usize>,
    /// The quote that opens the value, when it is quoted.
    pub quote: Option<char>,
    /// The quote is still open (the token is unterminated).
    pub open: bool,
}

/// The token whose value holds `cursor` (value start <= cursor <= value
/// end), or `None`. A cursor on the `-` or inside the prefix is in no value,
/// and so is a cursor in the whitespace between tokens. The value of an
/// unterminated quote runs to the end of the query, trailing spaces
/// included, because the user is still typing inside it.
#[cfg(any(test, feature = "toolkit"))]
pub fn query_token_at(query: &str, cursor: usize) -> Option<QueryTokenAt> {
    if cursor > query.len() || !query.is_char_boundary(cursor) {
        return None;
    }
    let token = lex_query(query).into_iter().find(|t| {
        let end = if t.unterminated && t.quoted {
            query.len()
        } else {
            t.value.end
        };
        t.value.start <= cursor && cursor <= end
    })?;
    let quote = if token.quoted {
        query[..token.value.start].chars().next_back()
    } else {
        None
    };
    Some(QueryTokenAt {
        field: token.field,
        negated: token.negated,
        typed: query[token.value.start..cursor].to_string(),
        span: token.value.start..cursor,
        quote,
        open: token.quoted && token.unterminated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_at_cursor_in_every_completion_form() {
        let at = |q: &str| {
            query_token_at(q, q.len()).map(|t| (t.field, t.negated, t.typed, t.quote, t.open))
        };
        assert_eq!(
            at("#fo"),
            Some((QueryField::Label, false, "fo".into(), None, false))
        );
        assert_eq!(
            at("-lb:fo"),
            Some((QueryField::Label, true, "fo".into(), None, false))
        );
        assert_eq!(
            at("x <\"my n"),
            Some((QueryField::LinksTo, false, "my n".into(), Some('"'), true))
        );
        assert_eq!(
            at("fwd:"),
            Some((QueryField::LinkedFrom, false, "".into(), None, false))
        );
        assert_eq!(
            at("(#fo"),
            Some((QueryField::Term, false, "(#fo".into(), None, false))
        );
        assert_eq!(at("x "), None);
    }

    #[test]
    fn token_at_cursor_inside_a_closed_quote() {
        let q = "#\"big pr\" x";
        let t = query_token_at(q, 7).unwrap();
        assert_eq!(
            (t.typed.as_str(), t.quote, t.open),
            ("big p", Some('"'), false)
        );
        assert_eq!(t.span, 2..7);
    }

    #[test]
    fn an_open_quote_takes_trailing_spaces() {
        // The lexer trims the query end, but a user typing inside an open
        // quote is still in the value.
        let q = "<\"my ";
        let t = query_token_at(q, q.len()).unwrap();
        assert_eq!((t.typed.as_str(), t.open), ("my ", true));
    }

    #[test]
    fn no_token_on_the_dash_or_the_prefix() {
        assert_eq!(query_token_at("-lb:x", 0), None);
        assert_eq!(query_token_at("-lb:x", 2), None);
        assert_eq!(
            query_token_at("-lb:x", 4).map(|t| t.typed),
            Some(String::new())
        );
        assert_eq!(query_token_at("#fo", 0), None);
    }

    #[test]
    fn a_cursor_off_a_char_boundary_or_past_the_end_is_in_no_token() {
        assert_eq!(query_token_at("#é", 2), None);
        assert_eq!(query_token_at("#a", 9), None);
    }

    fn spans(q: &str) -> Vec<&str> {
        lex_query(q).into_iter().map(|t| &q[t.span]).collect()
    }

    #[test]
    fn an_excluded_quoted_phrase_is_one_token() {
        let q = "-\"foo bar\" baz";
        let t = lex_query(q);
        assert_eq!(t.len(), 2);
        assert!(t[0].negated && t[0].quoted && t[0].field == QueryField::Term);
        assert_eq!(&q[t[0].value.clone()], "foo bar");
    }

    #[test]
    fn a_quoted_value_ends_its_token_at_the_closing_quote() {
        let q = "-\"\"q w\"";
        assert_eq!(spans(q), ["-\"\"", "q", "w\""]);
        // A quote opens a value only at the value start, so `w"` is a plain
        // term, as the parser reads it (the plan's draft said unterminated).
        let t = lex_query(q);
        assert!(!t[2].unterminated && !t[2].quoted);
    }

    #[test]
    fn only_an_ascii_space_ends_an_unquoted_value() {
        let q = "a\tb c\u{a0}d";
        assert_eq!(spans(q), ["a\tb", "c\u{a0}d"]);
    }

    #[test]
    fn property_and_sort_values_carry_their_quotes() {
        let q = "%\"due date\"<2025-01-01 ^%\"due date\"";
        let t = lex_query(q);
        assert_eq!(&q[t[0].value.clone()], "\"due date\"<2025-01-01");
        assert!(!t[0].quoted && t[0].carried);
        assert!(t[1].carried);
        assert_eq!(t[1].field, QueryField::Order);
        assert_eq!(&q[t[1].value.clone()], "%\"due date\"");
    }

    #[test]
    fn long_and_short_forms_and_negation() {
        for (q, field, negated) in [
            ("lb:x", QueryField::Label, false),
            ("-#x", QueryField::Label, true),
            ("-lk:x", QueryField::LinksTo, true),
            ("fwd:x", QueryField::LinkedFrom, false),
            ("-or:title", QueryField::Order, true),
            ("-", QueryField::Term, true),
        ] {
            let t = &lex_query(q)[0];
            assert_eq!((t.field, t.negated), (field, negated), "{q}");
        }
    }

    #[test]
    fn prefix_and_value_ranges() {
        let q = "-lb:x #'a b' -y";
        let t = lex_query(q);
        assert_eq!(
            (&q[t[0].prefix.clone()], &q[t[0].value.clone()]),
            ("lb:", "x")
        );
        assert_eq!(
            (&q[t[1].prefix.clone()], &q[t[1].value.clone()]),
            ("#", "a b")
        );
        assert!(t[1].quoted);
        assert_eq!(t[2].prefix, 14..14);
        assert_eq!(&q[t[2].value.clone()], "y");
    }

    #[test]
    fn an_unterminated_quote_runs_to_the_trimmed_end() {
        let q = "a <\"my n \t";
        let t = lex_query(q);
        assert_eq!(spans(q), ["a", "<\"my n"]);
        assert!(t[1].unterminated && t[1].quoted);
        assert_eq!(&q[t[1].value.clone()], "my n");
        // Rule 3: a quote after a property operator that never closes.
        let q = "%k=\"in prog";
        let t = lex_query(q);
        assert!(t[0].unterminated && !t[0].quoted);
        assert_eq!(&q[t[0].value.clone()], "k=\"in prog");
        // No operator after the key: the plain quote rule reads it.
        let t = lex_query("%\"due date");
        assert!(t[0].unterminated && t[0].quoted);
    }

    #[test]
    fn a_bare_prefix_has_an_empty_value() {
        let q = "< x -";
        let t = lex_query(q);
        assert_eq!(spans(q), ["<", "x", "-"]);
        assert!(t[0].value.is_empty() && t[2].value.is_empty());
        assert_eq!((t[2].field, t[2].negated), (QueryField::Term, true));
    }

    #[test]
    fn a_tab_before_a_space_stays_in_the_value() {
        // The parser ends an unquoted value at the ASCII space only.
        let q = "a\t b";
        assert_eq!(spans(q), ["a\t", "b"]);
    }
}
