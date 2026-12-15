//! The link and property filters of a search (`<`, `>`, `prop:`) and the
//! property sort.
//!
//! It also holds two pieces the write path in `mod.rs` uses: the `links.form`
//! vocabulary ([`LINK_FORM_PATH`], [`link_form`] and [`link_points_at_sql`]),
//! which the filters and the stored link rows must agree on, and
//! [`instant_seconds`], the number date and date-time property values are
//! stored, compared and sorted by.

use std::collections::HashMap;

use rusqlite::Connection;

use super::search_filter::{Filter, FilterKind, MatchMode};
use super::search_terms::{PropertyFilter, PropertyOp, PropertyTest, SearchTerms};
use super::{add_membership_query, like_pattern, query_rows};
use crate::error::DBError;
use crate::nfs::{with_note_extension, PATH_SEPARATOR};
use crate::note::properties::date_in_text;
use crate::note::{NoteTarget, PropertyValue};

/// `links.form` of a link by name ([`NoteTarget::Name`]).
const LINK_FORM_NAME: &str = "name";
/// `links.form` of a link by exact path ([`NoteTarget::Path`]).
pub(super) const LINK_FORM_PATH: &str = "path";

/// The `links.form` value a link target is stored with.
pub(super) fn link_form(target: &NoteTarget) -> &'static str {
    match target {
        NoteTarget::Name(_) => LINK_FORM_NAME,
        NoteTarget::Path(_) => LINK_FORM_PATH,
    }
}

/// The SQL twin of [`NoteTarget::matches`]: whether the link row `l` (a
/// `links` alias) points at the note whose canonical path is the SQL
/// expression `p`. A path row when its destination is `p`; a name row when
/// `p`'s components end with the destination's — compared on a separator
/// boundary (`SEP || destination` is `p`'s tail), never as a bare string
/// suffix, so `work/dup.md` matches `/a/work/dup.md` but not
/// `/notwork/dup.md`. Callers pre-filter `l.dest_name` on `p`'s name so the
/// index serves the lookup. Kept in step with `NoteTarget::matches` by
/// `index::tests::link_predicate_agrees_with_note_target`.
pub(super) fn link_points_at_sql(l: &str, p: &str) -> String {
    let sep = PATH_SEPARATOR;
    format!(
        "(({l}.form = '{LINK_FORM_PATH}' AND {l}.destination = {p}) \
          OR ({l}.form = '{LINK_FORM_NAME}' \
              AND ({p} = ('{sep}' || {l}.destination) \
                   OR substr({p}, -length({l}.destination) - 1) = ('{sep}' || {l}.destination))))"
    )
}

/// Normalized pieces of a link-filter target, shared by [`link_subquery`]
/// (backlinks) and [`forward_link_subquery`] (forward links). The target
/// reads as a wikilink typed at the vault root: a bare name, a relative
/// path (a suffix), or a path with a leading separator (exact).
struct LinkTarget {
    /// Lowercased, extension-applied note name/path without a leading
    /// separator, used as the bound param.
    name: String,
    /// `true` when the target contains a path separator after its leading
    /// one (a suffix, or an exact path when [`Self::is_absolute`]).
    is_path_qualified: bool,
    /// `true` when the target starts with a separator (exact vault path).
    is_absolute: bool,
    /// `true` when the target contains a `*` wildcard (use `LIKE`).
    has_wildcard: bool,
}

impl LinkTarget {
    /// The note name the target ends with (its last component), for the
    /// indexed `dest_name` / `noteName` pre-filter.
    fn last_name(&self) -> &str {
        self.name
            .rsplit(PATH_SEPARATOR)
            .next()
            .unwrap_or(&self.name)
    }

    /// The exact vault path of an absolute target.
    fn absolute_path(&self) -> String {
        format!("{PATH_SEPARATOR}{}", self.name)
    }
}

/// Normalize a link-filter target: trim/lowercase, note and strip a leading
/// separator, detect path-qualified, and apply the note extension. Whether
/// `*` is a wildcard comes from the filter's match mode. Returns `None` for
/// an empty target.
fn normalize_link_target(filter: &Filter) -> Option<LinkTarget> {
    let target = filter.text()?;
    let lowered = target.trim().to_lowercase();
    let is_absolute = lowered.starts_with(PATH_SEPARATOR);
    let stripped = lowered.strip_prefix(PATH_SEPARATOR).unwrap_or(&lowered);
    if stripped.is_empty() {
        return None;
    }
    let is_path_qualified = stripped.contains(PATH_SEPARATOR);
    let has_wildcard = filter.mode() == Some(MatchMode::Wildcard);
    let name = with_note_extension(stripped);
    Some(LinkTarget {
        name,
        is_path_qualified,
        is_absolute,
        has_wildcard,
    })
}

/// Builds the `SELECT source FROM links WHERE …` subquery for one link-filter
/// target (`<` / `lk:`): the notes with a link that can point at the same
/// note as the target `X`, read as a wikilink typed at the root. Textual —
/// it compares written link rows, so a dangling link still matches.
///
/// - Bare `X` (`dup`): every row named `dup.md` (`dest_name`, indexed) — a
///   name link with any suffix, a path link to any `*/dup.md`.
/// - Relative path `X` (`work/dup`, a suffix): a name row when one suffix
///   ends the other (`[[dup]]`, `[[work/dup]]`, `[[a/work/dup]]`); a path
///   row whose path ends with `X`. Pre-filtered on `dest_name`.
/// - Absolute `X` (`/work/dup`): the rows that point at exactly that note
///   ([`link_points_at_sql`]).
/// - Wildcards fall back to `LIKE`: bare on `dest_name` (prefix-anchored, so
///   `proj*` can use the index); a relative path as a suffix of the row's
///   destination (`[[work/proj]]` or any path ending in it; one direction
///   only — a shorter `[[proj]]` does not match `work/p*`); an absolute
///   path as a path row's destination or a name row written from the root.
///
/// The `(form, destination)` invariant shared with [`link_points_at_sql`]:
/// destinations are lowercased and carry the note extension; name rows are
/// relative suffixes, path rows canonical (vault-absolute) paths. Returns
/// `None` for an empty target.
fn link_subquery(target: &Filter, var_num: &mut usize, params: &mut Vec<String>) -> Option<String> {
    let target = normalize_link_target(target)?;
    let sep = PATH_SEPARATOR;
    let n = *var_num;
    let body = if target.has_wildcard {
        let pattern = like_pattern(&target.name);
        params.push(pattern);
        *var_num += 1;
        if target.is_absolute {
            format!(
                "(form = '{LINK_FORM_PATH}' AND destination LIKE ('{sep}' || ?{n}) ESCAPE '\\') \
                 OR (form = '{LINK_FORM_NAME}' AND ('{sep}' || destination) LIKE ('{sep}' || ?{n}) ESCAPE '\\')"
            )
        } else if target.is_path_qualified {
            format!(
                "destination LIKE ?{n} ESCAPE '\\' \
                 OR destination LIKE ('%{sep}' || ?{n}) ESCAPE '\\'"
            )
        } else {
            format!("dest_name LIKE ?{n} ESCAPE '\\'")
        }
    } else if target.is_absolute {
        params.push(target.last_name().to_string());
        params.push(target.absolute_path());
        *var_num += 2;
        format!(
            "dest_name = ?{n} AND {}",
            link_points_at_sql("links", &format!("?{}", n + 1))
        )
    } else if target.is_path_qualified {
        params.push(target.last_name().to_string());
        params.push(target.name.clone());
        *var_num += 2;
        let s = n + 1;
        format!(
            "dest_name = ?{n} AND (\
               (form = '{LINK_FORM_NAME}' \
                AND (destination = ?{s} \
                     OR substr(?{s}, -length(destination) - 1) = ('{sep}' || destination) \
                     OR substr(destination, -length(?{s}) - 1) = ('{sep}' || ?{s}))) \
               OR (form = '{LINK_FORM_PATH}' \
                AND substr(destination, -length(?{s}) - 1) = ('{sep}' || ?{s})))"
        )
    } else {
        params.push(target.name);
        *var_num += 1;
        format!("dest_name = ?{n}")
    };
    Some(format!("SELECT source FROM links WHERE {body}"))
}

/// Backlinks filter (`<` / `lk:`). Each positive target is its own INTERSECT
/// branch (AND semantics, like labels); exclusions are bundled into a single
/// notes-only SELECT chaining `NOT IN`.
pub(super) fn add_links_query(
    s: &SearchTerms,
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
) {
    add_membership_query(
        &s.of_kind(FilterKind::LinksTo, false).collect::<Vec<_>>(),
        &s.of_kind(FilterKind::LinksTo, true).collect::<Vec<_>>(),
        var_num,
        params,
        queries,
        |t: &&Filter, v: &mut usize, p: &mut Vec<String>| link_subquery(t, v, p),
    );
}

/// Builds the subquery of NOTE PATHS that are link *destinations* of the
/// note(s) matching `target` — i.e. the forward-links of `target` (`>` /
/// `fwd:`).
///
/// The *source* note is matched with the same reading as [`link_subquery`]:
/// bare name → indexed equality on `src.noteName` (the lowercased basename,
/// `.md`-suffixed); relative path → a note whose path ends with it
/// (slice-wise, pre-filtered on `noteName`); absolute path → that exact
/// path; wildcards → `LIKE` (a relative path as a suffix, an absolute one
/// from the root). Each of its links is resolved to the notes it points at
/// with [`link_points_at_sql`] (an ambiguous name link yields every
/// candidate), pre-filtered on `n2.noteName = l.dest_name` so the join is
/// index-served. Returns `None` for an empty target.
fn forward_link_subquery(
    target: &Filter,
    var_num: &mut usize,
    params: &mut Vec<String>,
) -> Option<String> {
    let target = normalize_link_target(target)?;
    let sep = PATH_SEPARATOR;
    let n = *var_num;
    let src_match = if target.has_wildcard {
        params.push(like_pattern(&target.name));
        *var_num += 1;
        if target.is_absolute {
            format!("src.path LIKE ('{sep}' || ?{n}) ESCAPE '\\'")
        } else if target.is_path_qualified {
            format!("src.path LIKE ('%{sep}' || ?{n}) ESCAPE '\\'")
        } else {
            format!("src.noteName LIKE ?{n} ESCAPE '\\'")
        }
    } else if target.is_absolute {
        params.push(target.absolute_path());
        *var_num += 1;
        format!("src.path = ?{n}")
    } else if target.is_path_qualified {
        params.push(target.last_name().to_string());
        params.push(target.name.clone());
        *var_num += 2;
        let s = n + 1;
        format!(
            "src.noteName = ?{n} \
             AND substr(src.path, -length(?{s}) - 1) = ('{sep}' || ?{s})"
        )
    } else {
        params.push(target.name);
        *var_num += 1;
        format!("src.noteName = ?{n}")
    };

    Some(format!(
        "SELECT n2.path FROM notes src \
         JOIN links l ON l.source = src.path \
         JOIN notes n2 ON n2.noteName = l.dest_name AND {points_at} \
         WHERE {src_match}",
        points_at = link_points_at_sql("l", "n2.path"),
    ))
}

/// Forward-links filter (`>` / `fwd:`). Mirrors [`add_links_query`] but over
/// the [`FilterKind::LinkedFrom`] filters with [`forward_link_subquery`], so
/// forward-link branches INTERSECT/compose like every other membership filter.
pub(super) fn add_forward_links_query(
    s: &SearchTerms,
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
) {
    add_membership_query(
        &s.of_kind(FilterKind::LinkedFrom, false).collect::<Vec<_>>(),
        &s.of_kind(FilterKind::LinkedFrom, true).collect::<Vec<_>>(),
        var_num,
        params,
        queries,
        |t: &&Filter, v: &mut usize, p: &mut Vec<String>| forward_link_subquery(t, v, p),
    );
}

pub(super) fn add_properties_query(
    s: &SearchTerms,
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
) {
    add_membership_query(
        &properties(s, false),
        &properties(s, true),
        var_num,
        params,
        queries,
        |f, var_num, params| Some(property_subquery(f, var_num, params)),
    );
}

/// The property filters of `s` that are negated or not.
fn properties(s: &SearchTerms, negated: bool) -> Vec<&PropertyFilter> {
    s.of_kind(FilterKind::Property, negated)
        .filter_map(Filter::as_property)
        .collect()
}

/// `SELECT path FROM …` for one `prop:` filter: a has-property test against
/// `property_keys`, or a value comparison (see [`property_comparison`]).
fn property_subquery(f: &PropertyFilter, var_num: &mut usize, params: &mut Vec<String>) -> String {
    let k = *var_num;
    params.push(f.key.clone());
    *var_num += 1;
    match &f.test {
        PropertyTest::Exists => format!("SELECT path FROM property_keys WHERE key = ?{k}"),
        PropertyTest::Compare {
            op,
            value,
            wildcard,
        } => property_comparison(k, *op, value, *wildcard, var_num, params),
    }
}

/// `SELECT path FROM …` comparing key `?{k}`'s values with `value`. The
/// query value's own kind decides which stored values it can meet:
/// - a finite number meets `number` values (and, for `=`/`!=`, any value
///   whose text is exactly it, so `version=10` still finds the text "10");
/// - an exact `YYYY-MM-DD` date or a date-time meets `date` and `datetime`
///   values as instants (a local time read as UTC) — and, for `=`/`!=`, any
///   value whose text is exactly it; a partial date (`2024-02`, or a year
///   `2024`, which also meets numbers) compares as the start of its period;
/// - anything else meets text (lexicographically).
///
/// With `wildcard` (an unquoted value containing `*`), `=` / `!=` match any
/// value whose stored text fits the pattern — list items and dates too; a
/// date-time by its canonical UTC text.
///
/// A value of another kind is simply no match. `!=` means "has the key, and
/// no value equal to this" — so on a list: does not contain, and a key with
/// no value (YAML `key:`, an empty list) matches.
fn property_comparison(
    k: usize,
    op: PropertyOp,
    value: &str,
    wildcard: bool,
    var_num: &mut usize,
    params: &mut Vec<String>,
) -> String {
    let mut bind = |param: String| {
        params.push(param);
        *var_num += 1;
        *var_num - 1
    };
    let v = bind(value.to_string());
    let num = |op: &str, var: usize| format!("value_num {op} CAST(?{var} AS REAL)");
    // Each kind the query value can meet, as a condition for an operator
    // (`Eq` stands for both `=` and `!=`, which negates it as a whole).
    let mut meets: Vec<Box<dyn Fn(PropertyOp) -> String>> = Vec::new();
    if value.parse::<f64>().is_ok_and(f64::is_finite) {
        meets.push(Box::new(move |op| {
            format!("(value_type = 'number' AND {})", num(op.sql(), v))
        }));
    }
    // A date, a date-time, or a partial date — `2024` meets numbers and dates.
    if let Some(temporal) = temporal_form(value) {
        let start = bind(temporal.start.to_string());
        let end = temporal.end.map(|end| bind(end.to_string()));
        meets.push(Box::new(move |op| {
            let test = match (op, end) {
                (_, None) | (PropertyOp::Lt | PropertyOp::Ge, Some(_)) => num(op.sql(), start),
                // A period: `=` anywhere in it, `>` after it, `<=` up to its end.
                (PropertyOp::Eq | PropertyOp::Ne, Some(end)) => {
                    format!("{} AND {}", num(">=", start), num("<", end))
                }
                (PropertyOp::Gt, Some(end)) => num(">=", end),
                (PropertyOp::Le, Some(end)) => num("<", end),
            };
            format!("(value_type IN ('date', 'datetime') AND {test})")
        }));
    }
    if meets.is_empty() {
        meets.push(Box::new(move |op| {
            format!("(value_type = 'text' AND value_text {} ?{v})", op.sql())
        }));
    }
    let compare = |op: PropertyOp| {
        let alternatives: Vec<String> = meets.iter().map(|meet| meet(op)).collect();
        format!("({})", alternatives.join(" OR "))
    };
    let eq = if wildcard {
        // `*` is a wildcard for `=`/`!=`: any value whose text matches, list
        // items and dates included (`%status=d*`, `%at=2024-01*`).
        let w = bind(like_pattern(value));
        format!("(value_text LIKE ?{w} ESCAPE '\\')")
    } else {
        // Equality also matches any non-number value written exactly as `value`.
        format!(
            "({} OR (value_type <> 'number' AND value_text = ?{v}))",
            compare(PropertyOp::Eq)
        )
    };
    match op {
        PropertyOp::Eq => format!("SELECT path FROM properties WHERE key = ?{k} AND {eq}"),
        PropertyOp::Ne => format!(
            "SELECT path FROM property_keys WHERE key = ?{k} \
             EXCEPT SELECT path FROM properties WHERE key = ?{k} AND {eq}"
        ),
        PropertyOp::Lt | PropertyOp::Le | PropertyOp::Gt | PropertyOp::Ge => format!(
            "SELECT path FROM properties WHERE key = ?{k} AND {}",
            compare(op)
        ),
    }
}

/// A query value as date and date-time values are compared: by instant
/// (seconds since 1970, UTC; see [`instant_seconds`]).
struct TemporalForm {
    /// An exact `YYYY-MM-DD` at its midnight, a date-time at its instant (a
    /// local time read as UTC), a partial date at the start of its period.
    start: f64,
    /// Where a partial date's period (`2024`, `2024-02`) ends: the start of
    /// the next one. `None` for a single instant.
    end: Option<f64>,
}

/// `value` as a [`TemporalForm`], or `None` when it is no date, date-time or
/// partial date.
fn temporal_form(value: &str) -> Option<TemporalForm> {
    let digits = |s: &str, len: usize| s.len() == len && s.bytes().all(|b| b.is_ascii_digit());
    let midnight =
        |date: chrono::NaiveDate| instant_seconds(date.and_time(chrono::NaiveTime::MIN).and_utc());
    let period = match value.split_once('-') {
        None if digits(value, 4) => Some((format!("{value}-01-01"), 12)),
        Some((year, month)) if digits(year, 4) && digits(month, 2) => {
            Some((format!("{value}-01"), 1))
        }
        _ => None,
    };
    if let Some((first_day, months)) = period {
        let start = crate::dates::parse_iso_date(&first_day)?;
        let end = start.checked_add_months(chrono::Months::new(months))?;
        return Some(TemporalForm {
            start: midnight(start),
            end: Some(midnight(end)),
        });
    }
    let start = match date_in_text(value)? {
        PropertyValue::Date(date) => midnight(date),
        PropertyValue::DateTime(dt) => instant_seconds(dt.to_utc()),
        _ => return None,
    };
    Some(TemporalForm { start, end: None })
}

/// An instant as seconds since 1970 (UTC), fractions kept — the number date
/// and date-time values are compared and sorted by.
pub(super) fn instant_seconds(instant: chrono::DateTime<chrono::Utc>) -> f64 {
    instant.timestamp() as f64 + f64::from(instant.timestamp_subsec_nanos()) / 1e9
}

/// One note's value for a property sort: the first value (a list's first
/// item) of the key. Ordered exactly as a query's `or:prop:key` sorts
/// (ascending): numbers by value, then dates and date-times by the instant
/// they name, then text. A note without the key has no value; such notes sort
/// after every valued one in both directions.
#[derive(Debug, Clone)]
pub enum PropertySortValue {
    /// A number property.
    Number(f64),
    /// A date (its midnight) or date-time, as seconds since the Unix epoch,
    /// UTC. Text that is exactly a date or date-time sorts as one too.
    Instant(f64),
    /// Any other value, in search form (case-folded, accents stripped).
    Text(String),
}

impl PropertySortValue {
    /// The group a value sorts in: numbers, then instants, then text.
    fn rank(&self) -> u8 {
        match self {
            PropertySortValue::Number(_) => 0,
            PropertySortValue::Instant(_) => 1,
            PropertySortValue::Text(_) => 2,
        }
    }
}

impl Ord for PropertySortValue {
    // The single comparison the query sort uses too (`cmp_property_sort_keys`
    // in `Index::search`), so both orders cannot drift apart.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use PropertySortValue::{Instant, Number, Text};
        match (self, other) {
            (Number(x), Number(y)) | (Instant(x), Instant(y)) => x.total_cmp(y),
            (Text(x), Text(y)) => x.cmp(y),
            (x, y) => x.rank().cmp(&y.rank()),
        }
    }
}

impl PartialOrd for PropertySortValue {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for PropertySortValue {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}

impl Eq for PropertySortValue {}

/// Each note's first value (`list_index = 0`) of `key`, by canonical path.
pub(super) fn property_sort_keys(
    conn: &Connection,
    key: &str,
) -> Result<HashMap<String, PropertySortValue>, DBError> {
    let rows: Vec<(String, String, String, Option<f64>)> = query_rows(
        conn,
        "SELECT path, value_type, value_text, value_num FROM properties \
         WHERE key = ? AND list_index = 0",
        [key],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    Ok(rows
        .into_iter()
        .map(|(path, ty, text, num)| {
            let k = match (ty.as_str(), num) {
                ("number", Some(n)) => PropertySortValue::Number(n),
                ("date" | "datetime", Some(n)) => PropertySortValue::Instant(n),
                // Date-looking text sorts among the dates: a list's first
                // item, or a YAML date-time written with a space.
                _ => match text_instant(&text) {
                    Some(instant) => PropertySortValue::Instant(instant),
                    None => PropertySortValue::Text(text),
                },
            };
            (path, k)
        })
        .collect())
}

/// The instant a date or date-time written as text names (`2024-01-15`,
/// `2024-01-15 10:00:00`), or `None`.
fn text_instant(text: &str) -> Option<f64> {
    let text = match text.as_bytes().get(10) {
        Some(b' ') => format!("{}T{}", &text[..10], &text[11..]),
        _ => text.to_string(),
    };
    temporal_form(&text)
        .filter(|form| form.end.is_none())
        .map(|form| form.start)
}

/// Missing values sort last in both directions; direction applies otherwise.
pub(super) fn cmp_property_sort_keys(
    a: Option<&PropertySortValue>,
    b: Option<&PropertySortValue>,
    asc: bool,
) -> std::cmp::Ordering {
    use std::cmp::Ordering::{Equal, Greater, Less};
    match (a, b) {
        (None, None) => Equal,
        (None, Some(_)) => Greater,
        (Some(_), None) => Less,
        (Some(x), Some(y)) if asc => x.cmp(y),
        (Some(x), Some(y)) => y.cmp(x),
    }
}
