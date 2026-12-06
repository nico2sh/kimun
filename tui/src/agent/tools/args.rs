//! Reading the arguments of a model's tool call into a [`ToolCall`], and the
//! checks on them that the MCP server shares.

use chrono::NaiveDate;
use kimun_core::Card;
use serde_json::Value;

use super::*;
use crate::agent::catalogue::CATALOGUE_TOOL;
use crate::agent::proposal::Proposal;

// ── Argument parsing ───────────────────────────────────────────────────────

fn str_arg(args: &Value, name: &str) -> Result<Option<String>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("argument `{name}` must be a string")),
    }
}

fn required_str(args: &Value, name: &str) -> Result<String, String> {
    match str_arg(args, name)? {
        Some(s) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        _ => Err(format!("argument `{name}` is required")),
    }
}

fn optional_str(args: &Value, name: &str) -> Result<Option<String>, String> {
    Ok(str_arg(args, name)?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty()))
}

fn count_arg(args: &Value, name: &str) -> Result<Option<usize>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("argument `{name}` must be a non-negative integer")),
    }
}

fn date_arg(args: &Value, name: &str) -> Result<NaiveDate, String> {
    let s = required_str(args, name)?;
    NaiveDate::parse_from_str(&s, DATE_FORMAT)
        .map_err(|_| format!("argument `{name}` must be a date as YYYY-MM-DD, got `{s}`"))
}

fn queries_arg(args: &Value) -> Result<Vec<String>, String> {
    let items: Vec<Value> = match args.get("queries") {
        Some(Value::Array(items)) => items.clone(),
        // A model sometimes sends one query as a plain string.
        Some(one @ Value::String(_)) => vec![one.clone()],
        None | Some(Value::Null) => return Err("argument `queries` is required".to_string()),
        Some(_) => return Err("argument `queries` must be a list of strings".to_string()),
    };
    let mut queries = Vec::new();
    for item in &items {
        let q = item
            .as_str()
            .ok_or("argument `queries` must be a list of strings")?
            .trim();
        if !q.is_empty() && !queries.iter().any(|known: &String| known == q) {
            queries.push(q.to_string());
        }
    }
    match query_count_problem(queries.len()) {
        Some(QueryCountProblem::Empty) => {
            Err("argument `queries` needs at least one query".to_string())
        }
        Some(QueryCountProblem::TooMany(n)) => Err(format!(
            "argument `queries` takes at most {MAX_QUERIES} queries, got {n}"
        )),
        None => Ok(queries),
    }
}

/// Why a list of queries has the wrong length.
enum QueryCountProblem {
    /// No query at all.
    Empty,
    /// More than [`MAX_QUERIES`]; the count given.
    TooMany(usize),
}

/// The one rule on how many queries a search takes: 1 to [`MAX_QUERIES`].
/// The agent's argument reader and [`check_queries`] both apply it, each
/// with its own wording.
fn query_count_problem(count: usize) -> Option<QueryCountProblem> {
    match count {
        0 => Some(QueryCountProblem::Empty),
        n if n > MAX_QUERIES => Some(QueryCountProblem::TooMany(n)),
        _ => None,
    }
}

/// Reads the `propose_action` arguments as a [`Proposal`]. Serde does the
/// work, so its error text goes back to the model: it names the missing field,
/// the unknown kind, or the argument of the wrong type. A `null` counts as
/// absent, a number or a boolean `value` or `item` is read as text, and a
/// blank required string is refused.
fn parse_proposal(args: &Value) -> Result<Proposal, String> {
    let mut args = args.clone();
    if let Value::Object(map) = &mut args {
        map.retain(|_, v| !v.is_null());
        // A model often sends a number or a boolean as a property value.
        // Properties are written as text, so read it as text.
        for key in ["value", "item"] {
            if let Some(v) = map.get_mut(key)
                && (v.is_number() || v.is_boolean())
            {
                *v = Value::String(v.to_string());
            }
        }
    }
    let mut proposal: Proposal = serde_json::from_value(args.clone()).map_err(|e| {
        // Serde does not name the field of a wrong type inside a tagged enum,
        // so a non-string argument is named here.
        match args.as_object().and_then(|m| {
            m.iter()
                .find(|(k, v)| !v.is_string() && !matches!(k.as_str(), "folders" | "parent"))
        }) {
            Some((name, _)) if e.to_string().starts_with("invalid type") => {
                format!("argument `{name}` must be a string ({e})")
            }
            _ => e.to_string(),
        }
    })?;
    // An empty optional value is no value, so the required check below
    // does not see it: the `source` of a create, the `date` of a journal
    // entry. A required `source` (of a cite) stays refused.
    match &mut proposal {
        Proposal::CreateNote { source, .. } => drop_blank(source),
        Proposal::JournalAppend { date, .. } => drop_blank(date),
        _ => {}
    }
    // `new` of a revise may be empty: an empty `new` deletes the text. A
    // missing `expected_hash` gets its own message from the runner, which
    // says where the hash comes from. An empty `zone` hint is no hint.
    if let Ok(Value::Object(fields)) = serde_json::to_value(&proposal) {
        for (name, value) in fields {
            if !matches!(name.as_str(), "new" | "expected_hash" | "zone")
                && value.as_str().is_some_and(|s| s.trim().is_empty())
            {
                return Err(format!("argument `{name}` is required"));
            }
        }
    }
    Ok(proposal)
}

/// Sets `value` to `None` when it holds only white space.
fn drop_blank(value: &mut Option<String>) {
    if value.as_deref().is_some_and(|v| v.trim().is_empty()) {
        *value = None;
    }
}

fn card_arg(args: &Value) -> Result<Card, String> {
    let card = match args.get("card") {
        None | Some(Value::Null) => return Err("argument `card` is required".to_string()),
        // A model sometimes sends the object as JSON text.
        Some(Value::String(s)) => serde_json::from_str::<Value>(s)
            .map_err(|e| format!("argument `card` is not a JSON object: {e}"))?,
        Some(v) => v.clone(),
    };
    serde_json::from_value(card).map_err(|e| format!("argument `card`: {e}"))
}

/// Validates a tool call the model made. The message of an `Err` goes back to
/// the model. Arguments that were not valid JSON (a [`Value::String`]) are an
/// error.
pub fn parse_call(name: &str, args: &Value) -> Result<ToolCall, String> {
    if let Value::String(raw) = args {
        return Err(format!(
            "the arguments of `{name}` are not valid JSON: {raw}"
        ));
    }
    match name {
        SEARCH_TOOL => Ok(ToolCall::Search {
            queries: queries_arg(args)?,
            limit: count_arg(args, "limit")?
                .unwrap_or(DEFAULT_SEARCH_LIMIT)
                .max(1),
        }),
        READ_TOOL => {
            let section = optional_str(args, "section")?;
            let raw = match args.get("raw") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err("argument `raw` must be true or false".to_string()),
            };
            if raw && section.is_some() {
                return Err("raw: true reads the whole note: leave out section".to_string());
            }
            Ok(ToolCall::Read {
                path: required_str(args, "path")?,
                section,
                raw,
            })
        }
        JOURNAL_TOOL => {
            let from = date_arg(args, "from")?;
            let to = date_arg(args, "to")?;
            if from > to {
                return Err(format!("from ({from}) is after to ({to}); swap them"));
            }
            Ok(ToolCall::Journal {
                from,
                to,
                query: optional_str(args, "query")?,
            })
        }
        RELATED_TOOL => Ok(ToolCall::Related {
            path: required_str(args, "path")?,
            limit: count_arg(args, "limit")?
                .unwrap_or(DEFAULT_RELATED_LIMIT)
                .clamp(1, MAX_RELATED_LIMIT),
        }),
        DATE_KEYS_TOOL => Ok(ToolCall::ListDateKeys),
        CATALOGUE_TOOL => Ok(ToolCall::WikiCatalogue {
            group: optional_str(args, "group")?,
            offset: count_arg(args, "offset")?.unwrap_or(0),
        }),
        PROPOSE_TOOL => parse_proposal(args).map(ToolCall::Propose),
        WRITE_CARD_TOOL => Ok(ToolCall::WriteCard {
            path: required_str(args, "path")?,
            card: card_arg(args)?,
        }),
        other => Err(format!("unknown tool `{other}`")),
    }
}

/// The MCP server's check on its `queries`: 1 to [`MAX_QUERIES`] entries,
/// each with some text.
pub fn check_queries(queries: &[String]) -> Result<(), String> {
    if query_count_problem(queries.len()).is_some() || queries.iter().any(|q| q.trim().is_empty()) {
        return Err(format!(
            "Give 1 to {MAX_QUERIES} queries, each with some text."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn propose(args: Value) -> Result<Proposal, String> {
        match parse_call(PROPOSE_TOOL, &args)? {
            ToolCall::Propose(p) => Ok(p),
            other => panic!("not a proposal: {other:?}"),
        }
    }

    #[test]
    fn an_empty_source_or_date_counts_as_absent() {
        let create = propose(json!({
            "kind": "create_note", "path": "a", "text": "x", "source": " ",
        }))
        .unwrap();
        assert!(
            matches!(create, Proposal::CreateNote { source: None, .. }),
            "{create:?}"
        );
        let journal = propose(json!({
            "kind": "journal_append", "date": "", "text": "x",
        }))
        .unwrap();
        assert!(
            matches!(journal, Proposal::JournalAppend { date: None, .. }),
            "{journal:?}"
        );
    }

    #[test]
    fn an_empty_required_source_is_still_refused() {
        let err = propose(json!({
            "kind": "cite_source", "path": "wiki/a", "source": "",
        }))
        .unwrap_err();
        assert!(err.contains("argument `source` is required"), "{err}");
    }
}
