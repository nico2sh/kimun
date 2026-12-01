//! The four tools the model can call during an agentic ask: `search`,
//! `list_date_keys`, `read_note` and `related_notes`.
//!
//! Every tool is locked to the asking collection: a [`ToolRunner`] holds the
//! collection key, and no tool argument can name another one. A tool never
//! fails the loop: a problem comes back as a [`ToolOutput`] whose text starts
//! with `error:`, so the model can read it and change course.

use crate::dbembeddings::{DateFilter, QueryFilter};
use crate::document::JOURNAL_DATE_FORMAT;
use crate::proposal::Proposal;
use crate::vault_context::{ContextCatalogue, ContextEntry};
use crate::{CollectionKey, KimunRag, ScoredChunk};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};

/// A tool as the model sees it.
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON schema of the arguments.
    pub schema: Value,
}

/// A parsed, validated tool call.
#[derive(Debug)]
pub enum ToolCall {
    Search {
        query: String,
        filter: QueryFilter,
    },
    ListDateKeys,
    ReadNote {
        path: String,
        section: Option<String>,
    },
    RelatedNotes {
        path: String,
    },
    /// The wiki catalogue the app sent: an overview, one group or a page of
    /// entries.
    WikiCatalogue {
        group: Option<String>,
        offset: usize,
    },
    /// A note action for the user to confirm. The server never runs it.
    Propose(Proposal),
}

/// What a tool hands back to the loop.
pub struct ToolOutput {
    /// The text the model reads. Starts with `error:` when the call failed.
    pub text: String,
    /// The chunks the model can cite: the search results, or the chunks of the
    /// note that was read. Only chunks whose text made it into `text`.
    pub chunks: Vec<ScoredChunk>,
    /// One plain line describing the step, for the trail.
    pub trail: String,
}

/// The start of the text of every failed call.
const ERROR_PREFIX: &str = "error: ";

impl ToolOutput {
    /// Whether the call failed, so its text is an error and no result.
    pub fn is_error(&self) -> bool {
        self.text.starts_with(ERROR_PREFIX)
    }
}

/// Longest tool result text, in characters. A longer result is cut and ends
/// with `TRUNCATED_MARKER`.
pub const TOOL_RESULT_CAP: usize = 12_000;

/// Room kept in a catalogue result for the closing line, in characters.
const CATALOGUE_CLOSING_ROOM: usize = 200;

pub(crate) const CATALOGUE_TOOL: &str = "wiki_catalogue";

pub(crate) const TRUNCATED_MARKER: &str = "[truncated]";

/// The tools offered to the model. `wiki_catalogue` is offered only when the
/// request carries a catalogue.
pub fn tool_specs(allow_actions: bool, has_catalogue: bool) -> Vec<ToolSpec> {
    let mut specs = read_tool_specs();
    if has_catalogue {
        specs.push(catalogue_spec());
    }
    if allow_actions {
        specs.push(propose_action_spec());
    }
    specs
}

fn catalogue_spec() -> ToolSpec {
    ToolSpec {
        name: CATALOGUE_TOOL,
        description: "List the wiki pages with their titles and summaries. A small wiki \
                      comes as one list. A large wiki comes as an overview of its groups \
                      (folders): call it again with group set to a folder to list that \
                      folder's pages. A long list ends with the offset to use for the \
                      next call. The list comes from the user's notes but has no [n] \
                      numbers, so it needs no [n] citation and no \"Not from your notes:\" \
                      label. To cite what a page says, read it with read_note and cite its \
                      [n]. Otherwise name the pages by path, without [n].",
        schema: json!({
            "type": "object",
            "properties": {
                "group": {"type": "string", "description": "A group folder from the overview. Omit for the whole wiki or the overview."},
                "offset": {"type": "integer", "description": "How many entries to skip, from the line ending the previous result."}
            }
        }),
    }
}

fn propose_action_spec() -> ToolSpec {
    ToolSpec {
        name: "propose_action",
        description: "Propose one change to the notes. Nothing changes until the user \
                      confirms. Call it once per change. Give only the fields the kind \
                      needs: create_note and append_note take path and text; rename_note \
                      takes from and to; set_property takes path, key and value; \
                      remove_property takes path and key; revise_note takes path, old and new \
                      (old is replaced once by new); add_to_list takes path, key and item \
                      (it adds one item to a list property and does not replace the list); \
                      regroup takes folders (each with folder, summary and pages) and an \
                      optional parent (with group_page and summary): each new folder sits \
                      directly inside the wiki folder, differs from the folder that splits, \
                      and must not take the name of a page it receives, and parent is only \
                      for the split of a subfolder, so leave parent out for a flat wiki; \
                      stamp_sources takes nothing.",
        schema: json!({
            "type": "object",
            "properties": {
                "kind": {"type": "string", "enum": Proposal::KINDS},
                "path": {"type": "string", "description": "Path of the note to change or create."},
                "text": {"type": "string", "description": "The note body (create_note) or the text to add at the end (append_note). If the body starts with YAML frontmatter between --- lines, put quotes around every value that has a colon, for example summary: \"A note: with a colon\"."},
                "from": {"type": "string", "description": "Current path of the note (rename_note)."},
                "to": {"type": "string", "description": "New path of the note (rename_note)."},
                "key": {"type": "string", "description": "Property name (set_property, remove_property, add_to_list)."},
                "value": {"type": "string", "description": "Property value (set_property)."},
                "item": {"type": "string", "description": "One item to add to a list property (add_to_list), for example [[name]]. Send it without quote marks."},
                "old": {"type": "string", "description": "The exact text to replace. It must appear once in the page, copied as it is in the page (revise_note)."},
                "new": {"type": "string", "description": "The replacement text. An empty string deletes the old text. Write each link as [[name]] (revise_note)."},
                "folders": {
                    "type": "array",
                    "description": "The new groups (regroup). Each folder gets a summary and the pages that move into it.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "folder": {"type": "string", "description": "Path of the new folder. It sits directly inside the wiki folder, differs from the folder that splits, and must not take the name of a page it receives."},
                            "summary": {"type": "string", "description": "One sentence on what the group holds."},
                            "pages": {"type": "array", "items": {"type": "string"}, "description": "Paths of the pages that move into the folder."}
                        },
                        "required": ["folder", "summary", "pages"]
                    }
                },
                "parent": {
                    "type": "object",
                    "description": "Only for the split of a subfolder (regroup). The old group page of the folder that splits moves to the top of the wiki folder and links the new group pages. List every page of that folder in the new folders, or the regroup is refused. Leave parent out for a flat wiki.",
                    "properties": {
                        "group_page": {"type": "string", "description": "Path of the old group page <wiki>/<folder>/<folder> of the folder that splits, for example wiki/bees/bees."},
                        "summary": {"type": "string", "description": "The new summary of that group page after it moves to the top of the wiki folder: one sentence on what the new groups hold."}
                    },
                    "required": ["group_page", "summary"]
                }
            },
            "required": ["kind"]
        }),
    }
}

fn read_tool_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "search",
            description: "Search the notes by meaning. Returns the best matching note passages, \
                          best first. Optional filters narrow the notes searched. Use a date \
                          range for questions about a period of time. With a date range the \
                          query only orders the results, so use a broad query such as the \
                          topic, or the word notes. Dates are inclusive, YYYY-MM-DD; work them \
                          out from today's date given in the system prompt. Daily or journal \
                          notes use date_key journal. Other date_key values come from \
                          list_date_keys. A result ending in [truncated] means: narrow the \
                          range or the query.",
            schema: json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "What to look for."},
                    "date_from": {"type": "string", "description": "First day of the range, YYYY-MM-DD. Give it together with date_to."},
                    "date_to": {"type": "string", "description": "Last day of the range, YYYY-MM-DD. Give it together with date_from."},
                    "date_key": {"type": "string", "description": "Which note date the range applies to: \"journal\" (the date in a journal note's name) or a date property such as \"due\". See list_date_keys. Omit to match any."},
                    "folder": {"type": "string", "description": "Only notes in this folder and its subfolders."},
                    "tags": {"type": "array", "items": {"type": "string"}, "description": "Only notes that have every one of these tags."}
                },
                "required": ["query"]
            }),
        },
        ToolSpec {
            name: "list_date_keys",
            description: "List the date keys the notes have: \"journal\" and any date property \
                          such as \"due\". Use it to pick a date_key for search.",
            schema: json!({"type": "object", "properties": {}}),
        },
        ToolSpec {
            name: "read_note",
            description: "Read a note by its path, whole or one section of it.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path of the note, as shown in search results."},
                    "section": {"type": "string", "description": "Optional. The last part of a section title as shown after ›. Omit to read the whole note."}
                },
                "required": ["path"]
            }),
        },
        ToolSpec {
            name: "related_notes",
            description: "For a note, list the notes it links to and the notes that link to it.",
            schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "Path of the note, as shown in search results."}
                },
                "required": ["path"]
            }),
        },
    ]
}

fn str_arg(args: &Value, name: &str) -> Result<Option<String>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("argument `{name}` must be a string")),
    }
}

fn required_str(args: &Value, name: &str) -> Result<String, String> {
    match str_arg(args, name)? {
        Some(s) if !s.trim().is_empty() => Ok(s),
        _ => Err(format!("argument `{name}` is required")),
    }
}

fn date_arg(args: &Value, name: &str) -> Result<Option<chrono::NaiveDate>, String> {
    str_arg(args, name)?
        .map(|s| {
            chrono::NaiveDate::parse_from_str(s.trim(), JOURNAL_DATE_FORMAT)
                .map_err(|_| format!("argument `{name}` must be a date as YYYY-MM-DD, got `{s}`"))
        })
        .transpose()
}

/// Reads the search filter out of `args`: `date_from`, `date_to`, `date_key`,
/// `folder` and `tags`, all optional. The search tool and `/api/embeddings`
/// both use it. The dates must come together.
pub fn parse_filter(args: &Value) -> Result<QueryFilter, String> {
    let from = date_arg(args, "date_from")?;
    let to = date_arg(args, "date_to")?;
    let key = str_arg(args, "date_key")?
        .map(|k| k.trim().to_lowercase())
        .filter(|k| !k.is_empty());
    let dates = match (from, to) {
        (Some(from), Some(to)) => Some(DateFilter {
            source: key,
            from,
            to,
        }),
        (None, None) if key.is_none() => None,
        (None, None) => {
            return Err("`date_key` needs `date_from` and `date_to`".to_string());
        }
        _ => return Err("`date_from` and `date_to` must be given together".to_string()),
    };
    let folder = str_arg(args, "folder")?
        .map(|f| f.trim().trim_matches('/').to_string())
        .filter(|f| !f.is_empty());
    let tags = match args.get("tags") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|t| {
                t.as_str()
                    .map(|t| t.trim().trim_start_matches('#').to_lowercase())
                    .ok_or_else(|| "argument `tags` must be a list of strings".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect(),
        Some(_) => return Err("argument `tags` must be a list of strings".to_string()),
    };
    Ok(QueryFilter {
        dates,
        folder,
        tags,
    })
}

/// The error text for a date range whose start is after its end, else `None`.
pub fn date_order_error(filter: &QueryFilter) -> Option<String> {
    let d = filter.dates.as_ref()?;
    (d.from > d.to).then(|| {
        format!(
            "date_from ({}) is after date_to ({}); swap them",
            d.from, d.to
        )
    })
}

/// Validates a tool call the model made. The message of an `Err` goes back to
/// the model.
pub fn parse_call(name: &str, args: &Value) -> Result<ToolCall, String> {
    match name {
        "search" => {
            let query = required_str(args, "query")?;
            let filter = parse_filter(args)?;
            Ok(ToolCall::Search { query, filter })
        }
        "list_date_keys" => Ok(ToolCall::ListDateKeys),
        "read_note" => Ok(ToolCall::ReadNote {
            path: required_str(args, "path")?,
            section: str_arg(args, "section")?.filter(|s| !s.trim().is_empty()),
        }),
        "related_notes" => Ok(ToolCall::RelatedNotes {
            path: required_str(args, "path")?,
        }),
        CATALOGUE_TOOL => {
            let offset = match args.get("offset") {
                None | Some(Value::Null) => 0,
                Some(v) => v
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or("argument `offset` must be a non-negative integer")?,
            };
            Ok(ToolCall::WikiCatalogue {
                group: str_arg(args, "group")?.filter(|g| !g.trim().is_empty()),
                offset,
            })
        }
        "propose_action" => parse_proposal(args).map(ToolCall::Propose),
        other => Err(format!("unknown tool `{other}`")),
    }
}

/// Reads the `propose_action` arguments as a [`Proposal`]. Serde does the
/// work, so its error text goes back to the model: it names the missing field,
/// the unknown kind, or the argument of the wrong type. A `null` counts as absent,
/// a number or a boolean `value` or `item` is read as text, and a blank
/// required string is refused, as it always was.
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
    let proposal: Proposal = serde_json::from_value(args.clone()).map_err(|e| {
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
    // `new` of a revise may be empty: an empty `new` deletes the text.
    if let Ok(Value::Object(fields)) = serde_json::to_value(&proposal) {
        for (name, value) in fields {
            if name != "new" && value.as_str().is_some_and(|s| s.trim().is_empty()) {
                return Err(format!("argument `{name}` is required"));
            }
        }
    }
    Ok(proposal)
}

fn error_output(message: impl std::fmt::Display, trail: String) -> ToolOutput {
    ToolOutput {
        text: format!("{ERROR_PREFIX}{message}"),
        chunks: Vec::new(),
        trail,
    }
}

/// Cuts `text` to the cap on a char boundary and appends the marker.
fn cap_text(text: String) -> String {
    match text.char_indices().nth(TOOL_RESULT_CAP) {
        None => text,
        Some((cut, _)) => format!("{}\n{TRUNCATED_MARKER}", &text[..cut]),
    }
}

/// Joins rendered chunks while they fit under the cap. Returns the text and
/// how many leading chunks it holds, so the model is never offered a source
/// it did not get to read.
fn fit_chunks(pieces: &[String]) -> (String, usize) {
    let mut text = String::new();
    let mut used = 0;
    let mut count = 0;
    for piece in pieces {
        let len = piece.chars().count() + 2;
        if used + len > TOOL_RESULT_CAP && count > 0 {
            text.push_str(TRUNCATED_MARKER);
            return (text, count);
        }
        text.push_str(piece);
        text.push_str("\n\n");
        used += len;
        count += 1;
    }
    (text.trim_end().to_string(), count)
}

fn trail_for_search(query: &str, filter: &QueryFilter) -> String {
    match &filter.dates {
        Some(d) => {
            let what = match d.source.as_deref() {
                Some("journal") => "journal entries".to_string(),
                Some(key) => format!("notes by {key}"),
                None => "notes dated".to_string(),
            };
            format!("Searching {what} from {} to {}", d.from, d.to)
        }
        None => format!("Searching: \"{query}\""),
    }
}

fn entry_line(e: &ContextEntry) -> String {
    let mut line = format!("{}  {}", e.path, e.title);
    if let Some(summary) = e.summary.as_deref().filter(|s| !s.is_empty()) {
        line.push_str("  ");
        line.push_str(summary);
    }
    line
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Joins `lines` from `offset` while the text stays under the cap, and never
/// cuts a line. When the lines run out, `footer` ends the text. Otherwise the
/// text ends with the offset for the next call.
fn page_lines(
    lines: &[String],
    offset: usize,
    footer: Option<&str>,
    middle_note: Option<&str>,
) -> String {
    let n = lines.len();
    if offset >= n {
        return format!("No more entries. There are {n}.");
    }
    let budget = TOOL_RESULT_CAP - CATALOGUE_CLOSING_ROOM;
    let mut text = String::new();
    let mut used = 0;
    let mut end = offset;
    for line in &lines[offset..] {
        let len = line.chars().count() + 1;
        if used + len > budget && end > offset {
            break;
        }
        text.push_str(line);
        text.push('\n');
        used += len;
        end += 1;
    }
    if end == n {
        if let Some(footer) = footer {
            text.push_str(footer);
        } else {
            text.pop();
        }
    } else {
        text.push_str(&format!(
            "Shown {}-{end} of {n}. Call {CATALOGUE_TOOL} again with offset {end}.",
            offset + 1
        ));
        if let Some(note) = middle_note {
            text.push(' ');
            text.push_str(note);
        }
    }
    text
}

/// The closing line of a list that holds `sent` of `total` pages. `place`
/// says where to search, as in `inside wiki/bees`.
fn cut_footer(sent: usize, total: usize, place: &str) -> String {
    format!("{sent} of {total} pages listed. Search {place} for the rest.")
}

/// The `wiki_catalogue` result: the flat list of a small wiki, the overview
/// of a large one, or the pages of one group. It cites nothing.
fn catalogue_output(c: &ContextCatalogue, group: Option<&str>, offset: usize) -> ToolOutput {
    let trail = match group {
        Some(g) => format!("Read the wiki catalogue: {g}"),
        None => "Read the wiki catalogue".to_string(),
    };
    let text = match group {
        Some(g) => {
            let wanted = path_key(g.trim().trim_end_matches('/'));
            let lines: Vec<String> = c
                .entries
                .iter()
                .filter(|e| path_key(&e.group) == wanted)
                .map(entry_line)
                .collect();
            let folder = g.trim();
            let known = c.groups.iter().find(|x| path_key(&x.folder) == wanted);
            if lines.is_empty() {
                return match known {
                    Some(x) => ToolOutput {
                        text: if x.pages == 0 {
                            format!("{folder} holds no pages besides its group page.")
                        } else {
                            format!(
                                "The pages of {folder} were not sent. Search inside {folder} to find them."
                            )
                        },
                        chunks: Vec::new(),
                        trail,
                    },
                    None => error_output(format!("no group `{g}` in the wiki catalogue"), trail),
                };
            }
            // The app stops sending entries at a cap, so a group can be cut.
            let footer = known
                .filter(|x| x.pages > lines.len())
                .map(|x| cut_footer(lines.len(), x.pages, &format!("inside {folder}")));
            page_lines(&lines, offset, footer.as_deref(), footer.as_deref())
        }
        None if !c.groups.is_empty() => {
            let lines: Vec<String> = c
                .groups
                .iter()
                .map(|g| {
                    let pages = plural(g.pages, "page", "pages");
                    match g.summary.as_deref().filter(|s| !s.is_empty()) {
                        Some(s) => format!("group {}  {pages}  {s}", g.folder),
                        None if g.sample_titles.is_empty() => {
                            format!("group {}  {pages}", g.folder)
                        }
                        None => format!(
                            "group {}  {pages}  titles: {}",
                            g.folder,
                            g.sample_titles.join(", ")
                        ),
                    }
                })
                .collect();
            let footer = format!(
                "{} in {}. Call {CATALOGUE_TOOL} with group set to a folder to list its pages.",
                plural(c.total, "page", "pages"),
                plural(c.groups.len(), "group", "groups"),
            );
            page_lines(&lines, offset, Some(&footer), None)
        }
        None => {
            let lines: Vec<String> = c.entries.iter().map(entry_line).collect();
            if lines.is_empty() {
                "The wiki has no pages.".to_string()
            } else {
                // The app can send fewer entries than the wiki has pages.
                let cut = (c.total > lines.len())
                    .then(|| cut_footer(lines.len(), c.total, "the wiki folder"));
                page_lines(&lines, offset, cut.as_deref(), cut.as_deref())
            }
        }
    };
    ToolOutput {
        text,
        chunks: Vec::new(),
        trail,
    }
}

/// Runs tool calls against one collection.
pub struct ToolRunner<'a> {
    rag: &'a KimunRag,
    collection: &'a CollectionKey,
    catalogue: Option<&'a ContextCatalogue>,
}

impl<'a> ToolRunner<'a> {
    pub fn new(rag: &'a KimunRag, collection: &'a CollectionKey) -> Self {
        Self {
            rag,
            collection,
            catalogue: None,
        }
    }

    /// Gives the `wiki_catalogue` tool the catalogue of the request.
    pub fn with_catalogue(mut self, catalogue: Option<&'a ContextCatalogue>) -> Self {
        self.catalogue = catalogue;
        self
    }

    pub async fn run(&self, call: &ToolCall) -> ToolOutput {
        match call {
            ToolCall::Search { query, filter } => self.search(query, filter).await,
            ToolCall::ListDateKeys => self.list_date_keys().await,
            ToolCall::ReadNote { path, section } => self.read_note(path, section.as_deref()).await,
            ToolCall::RelatedNotes { path } => self.related_notes(path).await,
            ToolCall::WikiCatalogue { group, offset } => match self.catalogue {
                Some(c) => catalogue_output(c, group.as_deref(), *offset),
                None => error_output(
                    "this vault has no wiki catalogue",
                    "Read the wiki catalogue".to_string(),
                ),
            },
            // The agent loop collects proposals itself; it never runs one.
            ToolCall::Propose(_) => error_output(
                "propose_action is not run as a read tool",
                "Proposed an action".to_string(),
            ),
        }
    }

    async fn search(&self, query: &str, filter: &QueryFilter) -> ToolOutput {
        let trail = trail_for_search(query, filter);
        if let Some(msg) = date_order_error(filter) {
            return error_output(msg, trail);
        }
        let found = match self
            .rag
            .retrieve_filtered(self.collection, query, filter)
            .await
        {
            Ok(found) => found,
            Err(e) => return error_output(e, trail),
        };
        if found.is_empty() {
            return ToolOutput {
                text: "No matching notes.".to_string(),
                chunks: Vec::new(),
                trail,
            };
        }
        let pieces: Vec<String> = found
            .iter()
            .map(|(_, c)| {
                let dates: Vec<String> = c
                    .meta
                    .dates
                    .iter()
                    .map(|d| format!("{} {}", d.source, d.day))
                    .collect();
                let dates = if dates.is_empty() {
                    String::new()
                } else {
                    format!("dates: {}\n", dates.join(", "))
                };
                format!("[{}] {}\n{dates}{}", c.doc_path, c.title, c.text)
            })
            .collect();
        let (text, count) = fit_chunks(&pieces);
        ToolOutput {
            text,
            chunks: found.into_iter().take(count).collect(),
            trail,
        }
    }

    async fn list_date_keys(&self) -> ToolOutput {
        let trail = "Listing date properties".to_string();
        match self.rag.store.date_sources(self.collection.as_str()).await {
            Ok(keys) if keys.is_empty() => ToolOutput {
                text: "No notes have a date.".to_string(),
                chunks: Vec::new(),
                trail,
            },
            Ok(keys) => ToolOutput {
                text: cap_text(keys.join("\n")),
                chunks: Vec::new(),
                trail,
            },
            Err(e) => error_output(e, trail),
        }
    }

    /// The indexed paths of the collection.
    async fn note_paths(&self) -> anyhow::Result<Vec<String>> {
        let mut paths: Vec<String> = self
            .rag
            .store
            .indexed_notes(self.collection.as_str())
            .await?
            .into_keys()
            .collect();
        paths.sort();
        Ok(paths)
    }

    /// The collection's note path the model meant, if there is one.
    async fn find_note(&self, path: &str) -> Result<String, String> {
        let wanted = path_key(path);
        let paths = self.note_paths().await.map_err(|e| e.to_string())?;
        paths
            .into_iter()
            .find(|p| path_key(p) == wanted)
            .ok_or_else(|| format!("no note at `{path}` in this vault"))
    }

    async fn read_note(&self, path: &str, section: Option<&str>) -> ToolOutput {
        let trail = format!("Reading {path}");
        let found = match self.find_note(path).await {
            Ok(p) => p,
            Err(e) => return error_output(e, trail),
        };
        let rows = match self
            .rag
            .store
            .chunks_with_vectors(self.collection.as_str(), std::slice::from_ref(&found))
            .await
        {
            Ok(rows) => rows,
            Err(e) => return error_output(e, trail),
        };
        let chunks: Vec<&crate::document::FlattenedChunk> = rows
            .iter()
            .map(|r| &r.chunk)
            .filter(|c| section.is_none_or(|s| section_matches(&c.title, s)))
            .collect();
        if chunks.is_empty() {
            let message = match section {
                Some(s) => format!("no section `{s}` in `{found}`"),
                None => format!("`{found}` has no text"),
            };
            return error_output(message, trail);
        }
        let mut last_title: Option<&str> = None;
        let pieces: Vec<String> = chunks
            .iter()
            .map(|c| {
                let heading = if last_title != Some(c.title.as_str()) && !c.title.is_empty() {
                    format!("## {}\n", c.title.replace('\u{1f}', " \u{203a} "))
                } else {
                    String::new()
                };
                last_title = Some(c.title.as_str());
                format!("{heading}{}", c.text)
            })
            .collect();
        let (text, count) = fit_chunks(&pieces);
        ToolOutput {
            text,
            chunks: chunks
                .into_iter()
                .take(count)
                .map(|c| (1.0, c.clone()))
                .collect(),
            trail,
        }
    }

    async fn related_notes(&self, path: &str) -> ToolOutput {
        let trail = format!("Finding notes related to {path}");
        let found = match self.find_note(path).await {
            Ok(p) => p,
            Err(e) => return error_output(e, trail),
        };
        let (paths, links) = match self.note_paths().await {
            Ok(paths) => match self.rag.store.note_links(self.collection.as_str()).await {
                Ok(links) => (paths, links),
                Err(e) => return error_output(e, trail),
            },
            Err(e) => return error_output(e, trail),
        };
        let index = LinkIndex::new(&paths);

        let mut to = BTreeSet::new();
        let mut missing = BTreeSet::new();
        for link in links.get(&found).map(Vec::as_slice).unwrap_or_default() {
            let target = clean_target(link);
            if target.is_empty() {
                continue;
            }
            let hits = index.resolve(&found, &target);
            if hits.is_empty() {
                missing.insert(target);
            }
            to.extend(
                hits.into_iter()
                    .map(|i| &paths[i])
                    .filter(|h| **h != found)
                    .cloned(),
            );
        }
        let mut from = BTreeSet::new();
        for (source, written) in &links {
            if *source == found {
                continue;
            }
            let hit = written.iter().any(|link| {
                let target = clean_target(link);
                !target.is_empty()
                    && index
                        .resolve(source, &target)
                        .iter()
                        .any(|i| paths[*i] == found)
            });
            if hit {
                from.insert(source.clone());
            }
        }

        let section = |heading: &str, items: &BTreeSet<String>| {
            let body = if items.is_empty() {
                "(none)".to_string()
            } else {
                items.iter().cloned().collect::<Vec<_>>().join("\n")
            };
            format!("{heading}:\n{body}")
        };
        let text = [
            section("Links to", &to),
            section("Linked from", &from),
            section("Missing", &missing),
        ]
        .join("\n\n");
        ToolOutput {
            text: cap_text(text),
            chunks: Vec::new(),
            trail,
        }
    }
}

/// Separators between the parts of a breadcrumb title: U+001F as core joins
/// them, ` › ` as the model sees them, and `>`. Never `/`: a heading can hold
/// one (`Q3/Q4 plan`).
const BREADCRUMB_SEPARATORS: [char; 3] = ['\u{1f}', '›', '>'];

/// The parts of a breadcrumb, trimmed and lowercase.
fn breadcrumb_parts(text: &str) -> Vec<String> {
    text.split(BREADCRUMB_SEPARATORS)
        .map(|p| p.trim().to_lowercase())
        .collect()
}

/// A section matches by its whole breadcrumb title (as core joins it or as
/// the model sees it) or by the last part of it, ignoring case.
fn section_matches(title: &str, wanted: &str) -> bool {
    let title = breadcrumb_parts(title);
    let wanted = breadcrumb_parts(wanted);
    title == wanted || (wanted.len() == 1 && title.last() == wanted.last())
}

// ── Link matching ───────────────────────────────────────────────────────────
// A small local copy of the rules of design/adr/0051: a link written as a name
// matches every note whose path ends with it, component by component. A link
// written as a path (`/`, `./`, `../`) matches exactly one path. Both ignore
// case, the `.md` extension, and any `#fragment`, `^block` or `|alias`.
// The server has no `kimun_core`, so paths are the canonical wire paths.

/// A path or link target in comparison form: lowercase, no leading `/`, no
/// `.md`.
pub(crate) fn path_key(path: &str) -> String {
    let lower = path.trim().to_lowercase();
    let trimmed = lower.trim_start_matches('/');
    trimmed.strip_suffix(".md").unwrap_or(trimmed).to_string()
}

/// A link target as written, minus fragment, block id and alias.
fn clean_target(raw: &str) -> String {
    let end = raw.find(['#', '^', '|']).unwrap_or(raw.len());
    raw[..end].trim().to_string()
}

/// The note paths of a collection, prepared once so that each link resolves
/// without a scan of every note. Results are indices into the paths it was
/// built from, in that order.
struct LinkIndex {
    /// Full `path_key` to the notes with that key.
    by_key: HashMap<String, Vec<usize>>,
    /// Last segment of the key to the notes whose key ends in it.
    by_last: HashMap<String, Vec<usize>>,
    /// Each note's key split on `/`, empty segments kept.
    segments: Vec<Vec<String>>,
}

impl LinkIndex {
    fn new(paths: &[String]) -> Self {
        let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_last: HashMap<String, Vec<usize>> = HashMap::new();
        let mut segments = Vec::with_capacity(paths.len());
        for (i, path) in paths.iter().enumerate() {
            let key = path_key(path);
            let parts: Vec<String> = key.split('/').map(String::from).collect();
            if let Some(last) = parts.last() {
                by_last.entry(last.clone()).or_default().push(i);
            }
            by_key.entry(key).or_default().push(i);
            segments.push(parts);
        }
        Self {
            by_key,
            by_last,
            segments,
        }
    }

    /// The notes with exactly this key.
    fn exact(&self, key: &str) -> &[usize] {
        self.by_key.get(key).map(Vec::as_slice).unwrap_or_default()
    }

    /// The notes a link written in `from` points at.
    fn resolve(&self, from: &str, target: &str) -> Vec<usize> {
        let is_path =
            target.starts_with('/') || target.starts_with("./") || target.starts_with("../");
        if is_path {
            let mut parts: Vec<String> = Vec::new();
            if !target.starts_with('/') {
                let from_key = path_key(from);
                let folder = from_key.rsplit_once('/').map_or("", |(f, _)| f);
                parts.extend(
                    folder
                        .split('/')
                        .filter(|p| !p.is_empty())
                        .map(String::from),
                );
            }
            let lower = target.to_lowercase();
            let lower = lower.strip_suffix(".md").unwrap_or(&lower);
            for part in lower.split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        if parts.pop().is_none() {
                            return Vec::new();
                        }
                    }
                    other => parts.push(other.to_string()),
                }
            }
            self.exact(&parts.join("/")).to_vec()
        } else {
            let key = path_key(target);
            let wanted: Vec<&str> = key.split('/').filter(|p| !p.is_empty()).collect();
            let Some(last) = wanted.last() else {
                // A name with no segment ends every path.
                return (0..self.segments.len()).collect();
            };
            self.by_last
                .get(*last)
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .copied()
                .filter(|&i| {
                    let have = &self.segments[i];
                    have.len() >= wanted.len()
                        && have[have.len() - wanted.len()..]
                            .iter()
                            .zip(&wanted)
                            .all(|(h, w)| h == w)
                })
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbembeddings::vecsqlite::VecSqlite;
    use crate::document::{KimunDoc, KimunSection, NoteDate};
    use crate::test_support::{FakeEmbedder, FakeVectorStore};
    use crate::vault_context::ContextGroup;
    use serde_json::json;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn key(s: &str) -> CollectionKey {
        CollectionKey::parse(s).unwrap()
    }

    async fn sqlite_rag() -> (KimunRag, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = VecSqlite::new(dir.path(), 8).await.unwrap();
        (
            KimunRag::new(Arc::new(store), Arc::new(FakeEmbedder), None),
            dir,
        )
    }

    fn doc(path: &str, text: &str) -> KimunDoc {
        KimunDoc {
            path: path.to_string(),
            hash: format!("h-{path}"),
            sections: vec![KimunSection {
                title: "T".to_string(),
                text: text.to_string(),
            }],
            ..Default::default()
        }
    }

    fn linking(path: &str, links: &[&str]) -> KimunDoc {
        KimunDoc {
            links: links.iter().map(|s| s.to_string()).collect(),
            ..doc(path, &format!("body of {path}"))
        }
    }

    fn day(s: &str) -> chrono::NaiveDate {
        chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn search_all(query: &str, filter: QueryFilter) -> ToolCall {
        ToolCall::Search {
            query: query.to_string(),
            filter,
        }
    }

    /// The lines under `heading:` up to the next blank line, minus `(none)`.
    fn listed(text: &str, heading: &str) -> Vec<String> {
        text.lines()
            .skip_while(|l| *l != format!("{heading}:"))
            .skip(1)
            .take_while(|l| !l.is_empty())
            .filter(|l| *l != "(none)")
            .map(String::from)
            .collect()
    }

    #[test]
    fn parse_call_reads_search_filters() {
        let call = parse_call(
            "search",
            &json!({
                "query": "standup",
                "date_from": "2026-11-17",
                "date_to": "2026-11-23",
                "date_key": "Journal",
                "folder": "work",
                "tags": ["Plan", "q4"],
            }),
        )
        .unwrap();
        let ToolCall::Search { query, filter } = call else {
            panic!("not a search");
        };
        assert_eq!(query, "standup");
        let dates = filter.dates.unwrap();
        assert_eq!(dates.source.as_deref(), Some("journal"));
        assert_eq!(dates.from, day("2026-11-17"));
        assert_eq!(dates.to, day("2026-11-23"));
        assert_eq!(filter.folder.as_deref(), Some("work"));
        assert_eq!(filter.tags, vec!["plan", "q4"]);

        let ToolCall::Search { filter, .. } = parse_call(
            "search",
            &json!({"query": "x", "date_from": "2026-11-17", "date_to": "2026-11-23", "date_key": "Due"}),
        )
        .unwrap() else {
            panic!()
        };
        assert_eq!(filter.dates.unwrap().source.as_deref(), Some("due"));

        let ToolCall::Search { filter, .. } = parse_call("search", &json!({"query": "x"})).unwrap()
        else {
            panic!()
        };
        assert!(filter.is_empty());
    }

    #[test]
    fn tool_specs_without_the_flag_has_four_tools() {
        let names: Vec<_> = tool_specs(false, false).iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            ["search", "list_date_keys", "read_note", "related_notes"]
        );
    }

    fn cat_entry(i: usize, group: &str, summary: Option<&str>) -> ContextEntry {
        ContextEntry {
            path: format!("wiki/{group}/p{i}.md"),
            title: format!("Page {i}"),
            summary: summary.map(String::from),
            group: format!("wiki/{group}"),
        }
    }

    fn small_catalogue() -> ContextCatalogue {
        ContextCatalogue {
            entries: vec![
                cat_entry(1, "bees", Some("About drones")),
                cat_entry(2, "bees", None),
                cat_entry(3, "wasps", Some("Nests")),
            ],
            groups: vec![],
            total: 3,
        }
    }

    #[test]
    fn the_catalogue_tool_is_offered_only_with_a_catalogue() {
        let without: Vec<_> = tool_specs(true, false).iter().map(|s| s.name).collect();
        assert!(!without.contains(&"wiki_catalogue"));
        let with: Vec<_> = tool_specs(true, true).iter().map(|s| s.name).collect();
        assert_eq!(with.len(), 6);
        assert_eq!(with[4], "wiki_catalogue");
        assert_eq!(with[5], "propose_action");
        assert!(matches!(
            parse_call(
                "wiki_catalogue",
                &json!({"group": "wiki/bees", "offset": 5})
            )
            .unwrap(),
            ToolCall::WikiCatalogue {
                group: Some(_),
                offset: 5
            }
        ));
        assert!(parse_call("wiki_catalogue", &json!({"offset": "x"})).is_err());
    }

    #[test]
    fn the_catalogue_tool_says_its_list_cites_nothing() {
        let spec = catalogue_spec();
        assert!(spec.description.contains("needs no [n] citation"));
        assert!(spec.description.contains("read_note"));
        assert!(spec.description.contains("without [n]"));
    }

    #[test]
    fn the_catalogue_tool_lists_a_small_wiki_flat() {
        let out = catalogue_output(&small_catalogue(), None, 0);
        assert_eq!(
            out.text,
            "wiki/bees/p1.md  Page 1  About drones\nwiki/bees/p2.md  Page 2\nwiki/wasps/p3.md  Page 3  Nests"
        );
        assert!(out.chunks.is_empty());
        assert_eq!(out.trail, "Read the wiki catalogue");
    }

    #[test]
    fn the_catalogue_tool_gives_the_overview_over_the_cap() {
        let c = ContextCatalogue {
            entries: (0..250).map(|i| cat_entry(i, "bees", None)).collect(),
            groups: vec![
                ContextGroup {
                    folder: "wiki/bees".into(),
                    summary: Some("Bee facts".into()),
                    pages: 249,
                    sample_titles: vec![],
                },
                ContextGroup {
                    folder: "wiki/wasps".into(),
                    summary: None,
                    pages: 1,
                    sample_titles: vec!["Nests".into(), "Stings".into()],
                },
            ],
            total: 250,
        };
        let out = catalogue_output(&c, None, 0);
        assert_eq!(
            out.text,
            "group wiki/bees  249 pages  Bee facts\n\
             group wiki/wasps  1 page  titles: Nests, Stings\n\
             250 pages in 2 groups. Call wiki_catalogue with group set to a folder to list its pages."
        );
    }

    #[test]
    fn the_catalogue_tool_lists_one_group() {
        let c = small_catalogue();
        let out = catalogue_output(&c, Some("Wiki/Bees/"), 0);
        assert!(
            out.text.contains("p1.md") && out.text.contains("p2.md"),
            "{}",
            out.text
        );
        assert!(!out.text.contains("p3.md"));
        assert_eq!(out.trail, "Read the wiki catalogue: Wiki/Bees/");
        let out = catalogue_output(&c, Some("wiki/ants"), 0);
        assert!(out.text.starts_with("error:"), "{}", out.text);
    }

    fn group_of(folder: &str, pages: usize) -> ContextGroup {
        ContextGroup {
            folder: folder.into(),
            summary: None,
            pages,
            sample_titles: vec![],
        }
    }

    #[test]
    fn a_group_in_the_overview_without_entries_says_its_pages_were_not_sent() {
        let c = ContextCatalogue {
            entries: vec![cat_entry(1, "bees", None)],
            groups: vec![group_of("wiki/bees", 1), group_of("wiki/wasps", 40)],
            total: 41,
        };
        let out = catalogue_output(&c, Some("Wiki/Wasps/"), 0);
        assert_eq!(
            out.text,
            "The pages of Wiki/Wasps/ were not sent. Search inside Wiki/Wasps/ to find them."
        );
        let out = catalogue_output(&c, Some("wiki/ants"), 0);
        assert!(out.text.starts_with("error:"), "{}", out.text);
    }

    #[test]
    fn a_group_cut_partway_says_more_pages_exist() {
        let c = ContextCatalogue {
            entries: (0..3).map(|i| cat_entry(i, "bees", None)).collect(),
            groups: vec![group_of("wiki/bees", 10), group_of("wiki/wasps", 5)],
            total: 15,
        };
        let out = catalogue_output(&c, Some("wiki/bees"), 0);
        assert!(
            out.text
                .ends_with("\n3 of 10 pages listed. Search inside wiki/bees for the rest."),
            "{}",
            out.text
        );
        // A fully sent group keeps its plain end.
        let c = ContextCatalogue {
            groups: vec![group_of("wiki/bees", 3), group_of("wiki/wasps", 5)],
            ..c
        };
        let out = catalogue_output(&c, Some("wiki/bees"), 0);
        assert!(out.text.ends_with("Page 2"), "{}", out.text);
    }

    #[test]
    fn a_group_cut_partway_and_paged_keeps_the_offset_hint() {
        let summary = "s".repeat(200);
        let c = ContextCatalogue {
            entries: (0..100)
                .map(|i| cat_entry(i, "bees", Some(&summary)))
                .collect(),
            groups: vec![group_of("wiki/bees", 300), group_of("wiki/wasps", 5)],
            total: 305,
        };
        let out = catalogue_output(&c, Some("wiki/bees"), 0);
        assert!(
            out.text.contains("Call wiki_catalogue again with offset"),
            "{}",
            out.text
        );
        // The last page of the sent entries ends with both hints.
        let last = catalogue_output(&c, Some("wiki/bees"), 99);
        assert!(
            last.text
                .ends_with("100 of 300 pages listed. Search inside wiki/bees for the rest."),
            "{}",
            last.text
        );
    }

    #[test]
    fn a_cut_flat_list_says_how_many_pages_it_lists() {
        let summary = "s".repeat(200);
        let c = ContextCatalogue {
            entries: (0..200)
                .map(|i| cat_entry(i, "g", Some(&summary)))
                .collect(),
            groups: vec![],
            total: 340,
        };
        let rest = "200 of 340 pages listed. Search the wiki folder for the rest.";
        let mut offset = 0;
        let mut pages = 0;
        loop {
            let out = catalogue_output(&c, None, offset);
            pages += 1;
            let closing = out.text.lines().last().unwrap().to_string();
            if closing.starts_with("Shown") {
                assert!(
                    closing.contains("Call wiki_catalogue again with offset"),
                    "{closing}"
                );
                assert!(out.text.contains(rest), "{}", out.text);
                let next = closing.split("offset ").nth(1).unwrap();
                let next = next.split('.').next().unwrap();
                offset = next.parse().unwrap();
            } else {
                assert!(out.text.ends_with(rest), "{}", out.text);
                break;
            }
        }
        assert!(pages >= 3, "a middle page was checked");
        // A fully sent flat list keeps its plain end.
        let c = ContextCatalogue { total: 200, ..c };
        let last = catalogue_output(&c, None, 199);
        assert!(
            last.text.ends_with(".md  s") || !last.text.contains("listed"),
            "{}",
            last.text
        );
    }

    #[test]
    fn a_group_with_only_its_group_page_says_it_holds_no_pages() {
        let c = ContextCatalogue {
            entries: vec![cat_entry(1, "bees", None)],
            groups: vec![group_of("wiki/bees", 1), group_of("wiki/ants", 0)],
            total: 1,
        };
        let out = catalogue_output(&c, Some("wiki/ants/"), 0);
        assert_eq!(
            out.text,
            "wiki/ants/ holds no pages besides its group page."
        );
    }

    #[test]
    fn the_overview_switch_depends_on_groups_only() {
        let entries: Vec<_> = (0..200).map(|i| cat_entry(i, "bees", None)).collect();
        let flat = ContextCatalogue {
            entries: entries.clone(),
            groups: vec![],
            total: 200,
        };
        let out = catalogue_output(&flat, None, 0);
        assert!(out.text.starts_with("wiki/bees/p0.md"), "{}", out.text);
        let overview = ContextCatalogue {
            entries,
            groups: vec![group_of("wiki/bees", 100), group_of("wiki/wasps", 100)],
            total: 200,
        };
        let out = catalogue_output(&overview, None, 0);
        assert!(out.text.starts_with("group wiki/bees"), "{}", out.text);
    }

    #[test]
    fn a_catalogue_over_the_tool_cap_pages_with_offset() {
        let summary = "s".repeat(200);
        let c = ContextCatalogue {
            entries: (0..200)
                .map(|i| cat_entry(i, "g", Some(&summary)))
                .collect(),
            groups: vec![],
            total: 200,
        };
        let out = catalogue_output(&c, None, 0);
        assert!(
            out.text.chars().count() <= TOOL_RESULT_CAP,
            "{}",
            out.text.len()
        );
        let (body, closing) = out.text.rsplit_once('\n').unwrap();
        let n = body.lines().count();
        assert!(n < 200);
        assert_eq!(
            closing,
            format!("Shown 1-{n} of 200. Call wiki_catalogue again with offset {n}.")
        );
        let expected: Vec<String> = c.entries.iter().take(n).map(entry_line).collect();
        assert_eq!(body.lines().collect::<Vec<_>>(), expected, "no line is cut");
        // The next page starts where the first stopped.
        let next = catalogue_output(&c, None, n);
        assert!(next.text.starts_with(&entry_line(&c.entries[n])));
        assert!(next.text.contains(&format!("Shown {}-", n + 1)));
    }

    #[test]
    fn a_group_cut_by_the_app_says_so_on_its_first_page() {
        let summary = "s".repeat(200);
        let c = ContextCatalogue {
            entries: (0..200)
                .map(|i| cat_entry(i, "g", Some(&summary)))
                .collect(),
            groups: vec![group_of("wiki/g", 300)],
            total: 300,
        };
        let out = catalogue_output(&c, Some("wiki/g"), 0);
        let closing = out.text.lines().last().unwrap();
        assert!(closing.starts_with("Shown 1-"), "{closing}");
        assert!(
            closing.ends_with("200 of 300 pages listed. Search inside wiki/g for the rest."),
            "{closing}"
        );
        assert!(out.text.chars().count() <= TOOL_RESULT_CAP);
    }

    #[test]
    fn tool_specs_with_the_flag_adds_propose_action() {
        let names: Vec<_> = tool_specs(true, false).iter().map(|s| s.name).collect();
        assert_eq!(names.len(), 5);
        assert_eq!(names[4], "propose_action");
    }

    #[test]
    fn the_propose_action_text_field_tells_the_model_to_quote_yaml_values_with_a_colon() {
        // An unquoted value such as `summary: Mites: how to count them` breaks
        // the whole YAML block, so the page reads as having no property.
        let specs = tool_specs(true, false);
        let propose = specs.iter().find(|s| s.name == "propose_action").unwrap();
        let text = propose.schema["properties"]["text"]["description"]
            .as_str()
            .unwrap();
        assert!(
            text.contains("put quotes around every value that has a colon"),
            "{text}"
        );
    }

    #[test]
    fn parse_call_reads_a_propose_action() {
        let cases = [
            (
                json!({"kind": "create_note", "path": "a.md", "text": "hi"}),
                Proposal::CreateNote {
                    path: "a.md".into(),
                    text: "hi".into(),
                },
            ),
            (
                json!({"kind": "append_note", "path": "a.md", "text": "hi"}),
                Proposal::AppendNote {
                    path: "a.md".into(),
                    text: "hi".into(),
                },
            ),
            (
                json!({"kind": "rename_note", "from": "a.md", "to": "b.md"}),
                Proposal::RenameNote {
                    from: "a.md".into(),
                    to: "b.md".into(),
                },
            ),
            (
                json!({"kind": "set_property", "path": "a.md", "key": "k", "value": "v"}),
                Proposal::SetProperty {
                    path: "a.md".into(),
                    key: "k".into(),
                    value: "v".into(),
                },
            ),
            (
                json!({"kind": "remove_property", "path": "a.md", "key": "k"}),
                Proposal::RemoveProperty {
                    path: "a.md".into(),
                    key: "k".into(),
                },
            ),
            (
                json!({"kind": "add_to_list", "path": "a.md", "key": "sources", "item": "[[s]]"}),
                Proposal::AddToList {
                    path: "a.md".into(),
                    key: "sources".into(),
                    item: "[[s]]".into(),
                },
            ),
        ];
        for (args, want) in cases {
            let ToolCall::Propose(got) = parse_call("propose_action", &args).unwrap() else {
                panic!("not a proposal: {args}");
            };
            assert_eq!(got, want);
        }
    }

    #[test]
    fn parse_call_rejects_a_propose_action_with_a_missing_field() {
        let err = parse_call(
            "propose_action",
            &json!({"kind": "rename_note", "from": "a.md"}),
        )
        .unwrap_err();
        assert!(err.contains("missing field `to`"), "{err}");
        let err = parse_call(
            "propose_action",
            &json!({"kind": "set_property", "path": "a.md", "key": "k"}),
        )
        .unwrap_err();
        assert!(err.contains("missing field `value`"), "{err}");
        let err = parse_call(
            "propose_action",
            &json!({"kind": "add_to_list", "path": "a.md", "key": "sources"}),
        )
        .unwrap_err();
        assert!(err.contains("missing field `item`"), "{err}");
        let err = parse_call("propose_action", &json!({})).unwrap_err();
        assert!(err.contains("missing field `kind`"), "{err}");
    }

    #[test]
    fn a_malformed_propose_action_gets_the_serde_error_that_names_the_problem() {
        let err = |args: Value| parse_call("propose_action", &args).unwrap_err();
        // Missing field: names the field.
        let e = err(json!({"kind": "rename_note", "from": "a.md"}));
        assert!(e.contains("missing field `to`"), "{e}");
        // Missing kind.
        let e = err(json!({"path": "a.md"}));
        assert!(e.contains("kind"), "{e}");
        // Unknown kind: names the kind and the valid ones.
        let e = err(json!({"kind": "delete_note", "path": "a.md"}));
        assert!(e.contains("unknown variant `delete_note`"), "{e}");
        assert!(e.contains("create_note"), "{e}");
        // Wrong type and null: still name the field.
        let e = err(json!({"kind": "create_note", "path": 5, "text": "x"}));
        assert!(e.contains("path"), "{e}");
        let e = err(json!({"kind": "create_note", "path": "a.md", "text": null}));
        assert!(e.contains("text"), "{e}");
        // A blank required value is still refused, as before.
        let e = err(json!({"kind": "create_note", "path": " ", "text": "x"}));
        assert!(e.contains("`path`"), "{e}");
    }

    #[test]
    fn every_kind_of_the_schema_is_a_proposal_variant() {
        for kind in Proposal::KINDS {
            let e = parse_call("propose_action", &json!({ "kind": kind }));
            // A bare kind is a full proposal (stamp_sources) or lacks a field,
            // never an unknown variant.
            if let Err(e) = e {
                assert!(!e.contains("unknown variant"), "{kind}: {e}");
            }
        }
        // No wildcard arm: a new variant must name its kind here, and the
        // kind must be listed in `KINDS`.
        let kind_of = |p: &Proposal| match p {
            Proposal::CreateNote { .. } => "create_note",
            Proposal::AppendNote { .. } => "append_note",
            Proposal::RenameNote { .. } => "rename_note",
            Proposal::SetProperty { .. } => "set_property",
            Proposal::RemoveProperty { .. } => "remove_property",
            Proposal::ReviseNote { .. } => "revise_note",
            Proposal::StampSources => "stamp_sources",
            Proposal::AddToList { .. } => "add_to_list",
            Proposal::Regroup { .. } => "regroup",
        };
        let s = String::new;
        let every = [
            Proposal::CreateNote {
                path: s(),
                text: s(),
            },
            Proposal::AppendNote {
                path: s(),
                text: s(),
            },
            Proposal::RenameNote { from: s(), to: s() },
            Proposal::SetProperty {
                path: s(),
                key: s(),
                value: s(),
            },
            Proposal::RemoveProperty {
                path: s(),
                key: s(),
            },
            Proposal::ReviseNote {
                path: s(),
                old: s(),
                new: s(),
            },
            Proposal::StampSources,
            Proposal::AddToList {
                path: s(),
                key: s(),
                item: s(),
            },
            Proposal::Regroup {
                folders: vec![],
                parent: None,
            },
        ];
        let names: Vec<&str> = every.iter().map(kind_of).collect();
        for name in &names {
            assert!(Proposal::KINDS.contains(name), "{name} not in KINDS");
        }
        assert_eq!(names.len(), Proposal::KINDS.len());
        let e = parse_call("propose_action", &json!({"kind": "nope"})).unwrap_err();
        for kind in Proposal::KINDS {
            assert!(e.contains(kind), "{kind} missing from {e}");
        }
    }

    #[test]
    fn parse_call_reads_a_regroup_and_names_its_fields_in_the_spec() {
        let ToolCall::Propose(got) = parse_call(
            "propose_action",
            &json!({"kind": "regroup",
                    "folders": [{"folder": "wiki/bee-biology", "summary": "Bees", "pages": ["wiki/a.md"]}],
                    "parent": {"group_page": "wiki/bees/bees", "summary": "All"}}),
        )
        .unwrap() else {
            panic!("not a proposal");
        };
        let Proposal::Regroup { folders, parent } = got else {
            panic!("not a regroup");
        };
        assert_eq!(folders[0].pages, ["wiki/a.md"]);
        assert_eq!(parent.unwrap().group_page, "wiki/bees/bees");
        // The parent is optional.
        assert!(parse_call("propose_action", &json!({"kind": "regroup", "folders": []})).is_ok());
        let specs = tool_specs(true, false);
        let propose = specs.iter().find(|s| s.name == "propose_action").unwrap();
        assert!(propose.description.contains("regroup takes folders"));
        assert!(
            propose.schema["properties"]["folders"]["items"]["properties"]["pages"].is_object()
        );
        assert!(propose.schema["properties"]["parent"]["properties"]["group_page"].is_object());
        // Core refuses a split that leaves a page of the folder behind.
        let parent = propose.schema["properties"]["parent"]["description"]
            .as_str()
            .unwrap();
        assert!(parent.contains(
            "List every page of that folder in the new folders, or the regroup is refused."
        ));
    }

    #[test]
    fn a_revise_note_with_a_null_new_deletes_the_text() {
        let ToolCall::Propose(got) = parse_call(
            "propose_action",
            &json!({"kind": "revise_note", "path": "a.md", "old": "x", "new": null}),
        )
        .unwrap() else {
            panic!("not a proposal");
        };
        assert_eq!(
            got,
            Proposal::ReviseNote {
                path: "a.md".into(),
                old: "x".into(),
                new: String::new(),
            }
        );
    }

    #[test]
    fn parse_call_reads_a_revise_note_and_a_stamp_sources() {
        let ToolCall::Propose(got) = parse_call(
            "propose_action",
            &json!({"kind": "revise_note", "path": "a.md", "old": "x", "new": "y"}),
        )
        .unwrap() else {
            panic!("not a proposal");
        };
        assert_eq!(
            got,
            Proposal::ReviseNote {
                path: "a.md".into(),
                old: "x".into(),
                new: "y".into(),
            }
        );
        let ToolCall::Propose(got) =
            parse_call("propose_action", &json!({"kind": "stamp_sources"})).unwrap()
        else {
            panic!("not a proposal");
        };
        assert_eq!(got, Proposal::StampSources);
    }

    #[test]
    fn a_revise_note_without_old_is_an_error_that_names_old() {
        let err = parse_call(
            "propose_action",
            &json!({"kind": "revise_note", "path": "a.md", "new": "y"}),
        )
        .unwrap_err();
        assert!(err.contains("missing field `old`"), "{err}");
    }

    #[test]
    fn a_revise_note_with_an_empty_new_is_accepted() {
        let ToolCall::Propose(got) = parse_call(
            "propose_action",
            &json!({"kind": "revise_note", "path": "a.md", "old": "x", "new": ""}),
        )
        .unwrap() else {
            panic!("not a proposal");
        };
        assert_eq!(
            got,
            Proposal::ReviseNote {
                path: "a.md".into(),
                old: "x".into(),
                new: String::new(),
            }
        );
    }

    #[test]
    fn parse_call_rejects_an_unknown_kind() {
        let err = parse_call(
            "propose_action",
            &json!({"kind": "delete_note", "path": "a.md"}),
        )
        .unwrap_err();
        assert!(err.contains("delete_note"), "{err}");
    }

    #[test]
    fn parse_call_rejects_bad_input() {
        assert!(parse_call("delete_everything", &json!({})).is_err());
        assert!(parse_call("search", &json!({})).is_err());
        let bad_date = json!({"query": "x", "date_from": "yesterday", "date_to": "2026-11-23"});
        assert!(parse_call("search", &bad_date).is_err());
        let one_date = json!({"query": "x", "date_from": "2026-11-17"});
        assert!(parse_call("search", &one_date).is_err());
        assert!(parse_call("read_note", &json!({})).is_err());
        assert!(parse_call("related_notes", &json!({})).is_err());
    }

    #[test]
    fn parse_call_cleans_the_folder() {
        for (given, want) in [
            ("work/", Some("work")),
            ("/work", Some("work")),
            ("/work/", Some("work")),
            ("/", None),
            ("", None),
        ] {
            let ToolCall::Search { filter, .. } =
                parse_call("search", &json!({"query": "x", "folder": given})).unwrap()
            else {
                panic!()
            };
            assert_eq!(filter.folder.as_deref(), want, "folder {given:?}");
        }
    }

    #[test]
    fn parse_call_reads_the_other_tools() {
        assert!(matches!(
            parse_call("list_date_keys", &json!({})).unwrap(),
            ToolCall::ListDateKeys
        ));
        let ToolCall::ReadNote { path, section } =
            parse_call("read_note", &json!({"path": "a.md", "section": "Plan"})).unwrap()
        else {
            panic!()
        };
        assert_eq!((path.as_str(), section.as_deref()), ("a.md", Some("Plan")));
        assert!(matches!(
            parse_call("related_notes", &json!({"path": "a.md"})).unwrap(),
            ToolCall::RelatedNotes { .. }
        ));
    }

    #[test]
    fn specs_name_the_four_tools() {
        let names: Vec<_> = tool_specs(false, false).iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            ["search", "list_date_keys", "read_note", "related_notes"]
        );
        let specs = tool_specs(false, false);
        for spec in &specs {
            assert_eq!(spec.schema["type"], "object", "{}", spec.name);
            assert!(spec.schema["properties"].is_object(), "{}", spec.name);
        }
        assert!(specs[0].description.contains("date_key journal"));
        assert!(specs[0].description.contains("[truncated]"));
        let section = &specs[2].schema["properties"]["section"]["description"];
        assert!(section.as_str().unwrap().contains('›'), "{section}");
    }

    #[test]
    fn section_matches_breadcrumb_titles() {
        // Core breadcrumbs join headings with U+001F; the model sees ` › `.
        let title = "Title\u{1f}Q4 plan";
        assert!(section_matches(title, "Title\u{1f}Q4 plan"));
        assert!(section_matches(title, "title › q4 plan"));
        assert!(section_matches(title, "  Q4 Plan "));
        assert!(section_matches("Title > Q4 plan", "q4 plan"));
        assert!(section_matches("Title › Q4 plan", "q4 plan"));
        assert!(section_matches("Plan", "plan"));
        // `/` is part of a heading, never a separator.
        assert!(!section_matches("Q3/Q4 plan", "Q4 plan"));
        assert!(section_matches("Q3/Q4 plan", "q3/q4 plan"));
        assert!(!section_matches(title, "Title"));
    }

    #[tokio::test]
    async fn search_with_reversed_range_returns_an_error_text() {
        let (rag, _dir) = sqlite_rag().await;
        let k = key("v");
        rag.index(&k, &[doc("journal/2026-11-18.md", "standup")])
            .await
            .unwrap();
        let call = parse_call(
            "search",
            &json!({"query": "standup", "date_from": "2026-11-23", "date_to": "2026-11-17"}),
        )
        .unwrap();
        let out = ToolRunner::new(&rag, &k).run(&call).await;
        assert!(out.text.starts_with("error:"), "{}", out.text);
        assert!(out.chunks.is_empty());
    }

    #[tokio::test]
    async fn search_filters_by_journal_range() {
        let (rag, _dir) = sqlite_rag().await;
        let k = key("v");
        rag.index(
            &k,
            &[
                doc("journal/2026-11-10.md", "standup notes"),
                doc("journal/2026-11-18.md", "standup notes"),
                doc("journal/2026-12-01.md", "standup notes"),
            ],
        )
        .await
        .unwrap();
        let call = parse_call(
            "search",
            &json!({"query": "standup", "date_from": "2026-11-17", "date_to": "2026-11-23", "date_key": "journal"}),
        )
        .unwrap();
        let out = ToolRunner::new(&rag, &k).run(&call).await;
        assert!(!out.chunks.is_empty());
        assert!(
            out.chunks
                .iter()
                .all(|(_, c)| c.doc_path == "journal/2026-11-18.md")
        );
        assert!(out.text.contains("journal/2026-11-18.md"));
        assert!(!out.text.contains("2026-11-10.md"));
        assert_eq!(
            out.trail,
            "Searching journal entries from 2026-11-17 to 2026-11-23"
        );
    }

    #[tokio::test]
    async fn search_without_filters_trails_the_query() {
        let (rag, _dir) = sqlite_rag().await;
        let k = key("v");
        rag.index(&k, &[doc("a.md", "alpha")]).await.unwrap();
        let out = ToolRunner::new(&rag, &k)
            .run(&search_all("alpha", QueryFilter::default()))
            .await;
        assert_eq!(out.trail, "Searching: \"alpha\"");
        assert_eq!(out.chunks.len(), 1);
    }

    #[tokio::test]
    async fn store_error_on_a_filter_becomes_an_error_text() {
        let store = FakeVectorStore {
            refuse_filtered: true,
            ..Default::default()
        };
        let rag = KimunRag::new(Arc::new(store), Arc::new(FakeEmbedder), None);
        let k = key("v");
        let call = parse_call("search", &json!({"query": "x", "folder": "work"})).unwrap();
        let out = ToolRunner::new(&rag, &k).run(&call).await;
        assert!(out.text.starts_with("error:"), "{}", out.text);
        assert!(
            out.text
                .contains("filtered search is not supported on the qdrant store")
        );
        assert!(out.chunks.is_empty());
    }

    #[tokio::test]
    async fn list_date_keys_lists_sources() {
        let (rag, _dir) = sqlite_rag().await;
        let k = key("v");
        let mut due = doc("tasks.md", "pay rent");
        due.dates = vec![NoteDate {
            source: "due".into(),
            day: day("2026-12-01"),
        }];
        rag.index(&k, &[due, doc("journal/2026-11-18.md", "x")])
            .await
            .unwrap();
        let out = ToolRunner::new(&rag, &k).run(&ToolCall::ListDateKeys).await;
        let lines: Vec<_> = out.text.lines().collect();
        assert!(lines.contains(&"journal"), "{}", out.text);
        assert!(lines.contains(&"due"), "{}", out.text);
        assert_eq!(out.trail, "Listing date properties");
    }

    #[tokio::test]
    async fn read_note_returns_whole_note_and_one_section() {
        let (rag, _dir) = sqlite_rag().await;
        let k = key("v");
        let mut d = doc("a.md", "");
        d.sections = vec![
            KimunSection {
                title: "Intro".into(),
                text: "first words".into(),
            },
            KimunSection {
                title: "Plan".into(),
                text: "second words".into(),
            },
        ];
        rag.index(&k, &[d]).await.unwrap();
        let runner = ToolRunner::new(&rag, &k);

        let whole = runner
            .run(&ToolCall::ReadNote {
                path: "a.md".into(),
                section: None,
            })
            .await;
        assert!(whole.text.contains("first words"));
        assert!(whole.text.contains("second words"));
        assert_eq!(whole.chunks.len(), 2);
        assert_eq!(whole.trail, "Reading a.md");

        let part = runner
            .run(&ToolCall::ReadNote {
                path: "a.md".into(),
                section: Some("plan".into()),
            })
            .await;
        assert!(part.text.contains("second words"));
        assert!(!part.text.contains("first words"));
        assert_eq!(part.chunks.len(), 1);

        let missing = runner
            .run(&ToolCall::ReadNote {
                path: "a.md".into(),
                section: Some("nope".into()),
            })
            .await;
        assert!(missing.text.starts_with("error:"));
        assert!(missing.chunks.is_empty());
    }

    #[tokio::test]
    async fn read_note_unknown_path_is_an_error_text() {
        let (rag, _dir) = sqlite_rag().await;
        let (mine, theirs) = (key("mine"), key("theirs"));
        rag.index(&mine, &[doc("a.md", "my words")]).await.unwrap();
        rag.index(&theirs, &[doc("secret.md", "other vault secret")])
            .await
            .unwrap();
        let runner = ToolRunner::new(&rag, &mine);
        for path in ["nope.md", "secret.md"] {
            let out = runner
                .run(&ToolCall::ReadNote {
                    path: path.into(),
                    section: None,
                })
                .await;
            assert!(out.text.starts_with("error:"), "{path}: {}", out.text);
            assert!(!out.text.contains("other vault secret"));
            assert!(out.chunks.is_empty());
        }
    }

    #[tokio::test]
    async fn read_note_cuts_at_the_cap_with_a_marker() {
        let (rag, _dir) = sqlite_rag().await;
        let k = key("v");
        rag.index(&k, &[doc("big.md", &"word ".repeat(5000))])
            .await
            .unwrap();
        let out = ToolRunner::new(&rag, &k)
            .run(&ToolCall::ReadNote {
                path: "big.md".into(),
                section: None,
            })
            .await;
        assert!(out.text.ends_with("[truncated]"));
        assert!(out.text.chars().count() <= TOOL_RESULT_CAP + "\n[truncated]".len());
    }

    #[tokio::test]
    async fn related_notes_resolves_links_and_builds_backlinks() {
        let (rag, _dir) = sqlite_rag().await;
        let k = key("v");
        rag.index(
            &k,
            &[
                linking(
                    "journal/today.md",
                    &["Dup", "work/dup", "./local", "../x/other", "ghost#part"],
                ),
                linking("b.md", &["WORK/DUP"]),
                linking("dup.md", &[]),
                linking("work/dup.md", &[]),
                linking("a/work/dup.md", &[]),
                linking("notwork/dup.md", &[]),
                linking("journal/local.md", &[]),
                linking("x/other.md", &[]),
            ],
        )
        .await
        .unwrap();
        let runner = ToolRunner::new(&rag, &k);
        let related = |p: &str| {
            let call = ToolCall::RelatedNotes { path: p.into() };
            let runner = &runner;
            async move { runner.run(&call).await }
        };

        let today = related("journal/today.md").await;
        assert_eq!(today.trail, "Finding notes related to journal/today.md");
        let mut to = listed(&today.text, "Links to");
        to.sort();
        assert_eq!(
            to,
            [
                "a/work/dup.md",
                "dup.md",
                "journal/local.md",
                "notwork/dup.md",
                "work/dup.md",
                "x/other.md"
            ]
        );
        assert_eq!(listed(&today.text, "Missing"), ["ghost"]);
        assert!(listed(&today.text, "Linked from").is_empty());

        // `work/dup` ends with a path, so notwork/dup.md is not a backlink
        // target of b.md's link (but it is of today's bare `Dup`).
        let mut from = listed(&related("work/dup.md").await.text, "Linked from");
        from.sort();
        assert_eq!(from, ["b.md", "journal/today.md"]);
        let from = listed(&related("notwork/dup.md").await.text, "Linked from");
        assert_eq!(from, ["journal/today.md"]);
        let from = listed(&related("journal/local.md").await.text, "Linked from");
        assert_eq!(from, ["journal/today.md"]);

        let unknown = related("nope.md").await;
        assert!(unknown.text.starts_with("error:"));
    }

    /// The scanning resolver `LinkIndex` replaced, kept as the oracle.
    fn naive_resolve(from: &str, target: &str, paths: &[String]) -> Vec<String> {
        let index: Vec<(String, String)> = paths.iter().map(|p| (p.clone(), path_key(p))).collect();
        let is_path =
            target.starts_with('/') || target.starts_with("./") || target.starts_with("../");
        if is_path {
            let mut parts: Vec<String> = Vec::new();
            if !target.starts_with('/') {
                let from_key = path_key(from);
                let folder = from_key.rsplit_once('/').map_or("", |(f, _)| f);
                parts.extend(
                    folder
                        .split('/')
                        .filter(|p| !p.is_empty())
                        .map(String::from),
                );
            }
            let lower = target.to_lowercase();
            let lower = lower.strip_suffix(".md").unwrap_or(&lower);
            for part in lower.split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        if parts.pop().is_none() {
                            return Vec::new();
                        }
                    }
                    other => parts.push(other.to_string()),
                }
            }
            let wanted = parts.join("/");
            index
                .iter()
                .filter(|(_, key)| *key == wanted)
                .map(|(p, _)| p.clone())
                .collect()
        } else {
            let key = path_key(target);
            let wanted: Vec<&str> = key.split('/').filter(|p| !p.is_empty()).collect();
            index
                .iter()
                .filter(|(_, k)| {
                    let have: Vec<&str> = k.split('/').collect();
                    have.len() >= wanted.len() && have[have.len() - wanted.len()..] == wanted[..]
                })
                .map(|(p, _)| p.clone())
                .collect()
        }
    }

    #[test]
    fn link_index_matches_the_naive_resolver() {
        let mut paths: Vec<String> = [
            "dup.md",
            "Dup.md",
            "work/dup.md",
            "a/work/dup.md",
            "notwork/dup.md",
            "/abs/Note.md",
            "/abs/sub/deep.md",
            "journal/2026-11-18.md",
            "journal/local.md",
            "x/other.md",
            "x/y/z/leaf.md",
            "trailing/",
            "trailing/dup/",
            "no-ext",
            "Mixed/CASE/File.MD",
            "mixed/case/file.md",
            "a.md.md",
            "",
            "/",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        paths.sort();
        let targets = [
            "dup",
            "DUP",
            "dup.md",
            "Dup.MD",
            "work/dup",
            "WORK/DUP.md",
            "k/dup",
            "./local",
            "./LOCAL.md",
            "../x/other",
            "../../x/other",
            "../../../way/up",
            "./../x/y/z/leaf",
            "/x/other",
            "/X/Other.md",
            "/abs/note",
            "/abs/sub/",
            "abs/sub/deep",
            "sub/deep/",
            "trailing",
            "trailing/",
            "trailing/dup/",
            "dup/",
            "file",
            "case/file.md",
            "a.md",
            "no-ext",
            "",
            ".md",
            "/",
            "./",
            "../",
            "ghost",
            "nowhere/dup",
            "z//leaf",
        ];
        let index = LinkIndex::new(&paths);
        let mut froms: Vec<&str> = paths.iter().map(String::as_str).collect();
        froms.extend(["journal/today.md", "x/y/z/q.md", "top.md"]);
        for from in &froms {
            for target in targets {
                let want = naive_resolve(from, target, &paths);
                let got: Vec<String> = index
                    .resolve(from, target)
                    .into_iter()
                    .map(|i| paths[i].clone())
                    .collect();
                assert_eq!(got, want, "from {from:?} target {target:?}");
            }
        }
    }

    #[tokio::test]
    async fn related_notes_is_fast_on_a_large_vault() {
        const NOTES: usize = 3000;
        let paths: Vec<String> = (0..NOTES)
            .map(|i| format!("/folder{}/sub{}/note{i}.md", i % 50, i % 7))
            .collect();
        let mut notes = HashMap::new();
        let mut links = HashMap::new();
        for (i, path) in paths.iter().enumerate() {
            notes.insert(
                path.clone(),
                crate::dbembeddings::IndexedNote {
                    path: path.clone(),
                    content_hash: "h".into(),
                    last_indexed: 0,
                },
            );
            let written: Vec<String> = (1..=10)
                .map(|n| match n % 3 {
                    0 => format!("note{}", (i + n * 37) % NOTES),
                    1 => format!("../sub{}/note{}", n % 7, (i + n) % NOTES),
                    _ => format!("/folder{}/sub{}/note{}", n % 50, n % 7, (i * n) % NOTES),
                })
                .collect();
            links.insert(path.clone(), written);
        }
        let store = FakeVectorStore {
            notes,
            links,
            ..Default::default()
        };
        let rag = KimunRag::new(Arc::new(store), Arc::new(FakeEmbedder), None);
        let k = key("v");
        let started = std::time::Instant::now();
        let out = ToolRunner::new(&rag, &k)
            .run(&ToolCall::RelatedNotes {
                path: paths[37].clone(),
            })
            .await;
        let elapsed = started.elapsed();
        assert!(!out.text.starts_with("error:"), "{}", out.text);
        assert!(
            elapsed < std::time::Duration::from_secs(10),
            "related_notes took {elapsed:?}"
        );
    }

    /// Real clients push canonical absolute paths (`/work/a.md`). Every tool
    /// works on them, whether the model writes the leading `/` or not.
    #[tokio::test]
    async fn tools_work_on_absolute_pushed_paths() {
        let (rag, _dir) = sqlite_rag().await;
        let k = key("v");
        rag.index(
            &k,
            &[
                linking("/journal/2026-11-18.md", &["dup", "./local", "/work/plan"]),
                linking("/journal/local.md", &[]),
                linking("/work/plan.md", &[]),
                linking("/work/dup.md", &[]),
                linking("/other/work/x.md", &[]),
            ],
        )
        .await
        .unwrap();
        let runner = ToolRunner::new(&rag, &k);

        let call = parse_call("search", &json!({"query": "body", "folder": "work"})).unwrap();
        let out = runner.run(&call).await;
        let mut found: Vec<&str> = out
            .chunks
            .iter()
            .map(|(_, c)| c.doc_path.as_str())
            .collect();
        found.sort();
        assert_eq!(found, ["/work/dup.md", "/work/plan.md"]);

        let call = parse_call(
            "search",
            &json!({"query": "body", "date_from": "2026-11-18", "date_to": "2026-11-18", "date_key": "journal"}),
        )
        .unwrap();
        let out = runner.run(&call).await;
        let found: Vec<&str> = out
            .chunks
            .iter()
            .map(|(_, c)| c.doc_path.as_str())
            .collect();
        assert_eq!(found, ["/journal/2026-11-18.md"]);

        for path in ["work/plan.md", "/work/plan.md", "/Work/Plan"] {
            let out = runner
                .run(&ToolCall::ReadNote {
                    path: path.into(),
                    section: None,
                })
                .await;
            assert!(
                out.text.contains("body of /work/plan.md"),
                "{path}: {}",
                out.text
            );
            assert_eq!(out.chunks.len(), 1, "{path}");
        }

        let out = runner
            .run(&ToolCall::RelatedNotes {
                path: "journal/2026-11-18.md".into(),
            })
            .await;
        let mut to = listed(&out.text, "Links to");
        to.sort();
        assert_eq!(to, ["/journal/local.md", "/work/dup.md", "/work/plan.md"]);
        assert!(listed(&out.text, "Missing").is_empty(), "{}", out.text);
        let out = runner
            .run(&ToolCall::RelatedNotes {
                path: "/work/plan.md".into(),
            })
            .await;
        assert_eq!(listed(&out.text, "Linked from"), ["/journal/2026-11-18.md"]);
    }
}
