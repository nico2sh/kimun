// tui/src/cli/commands/mcp/mod.rs
//
// MCP server handler for kimun — exposes vault operations as MCP tools.

pub mod config_print;
mod info;
pub mod prompts;
mod results;

use std::path::PathBuf;
use std::sync::Arc;

use color_eyre::eyre::{Result, eyre};
use kimun_core::note::{
    ContentChunk, FrontmatterFormat, NoteMetadata, PropertyInput, PropertyKind,
};
use kimun_core::{NoteVault, VaultAction, Zone, error::VaultError, nfs::VaultPath};
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler, ServiceExt,
    handler::server::{
        router::{prompt::PromptRouter, tool::ToolRouter},
        wrapper::Parameters,
    },
    model::*,
    prompt_handler, schemars,
    service::RequestContext,
    tool, tool_handler, tool_router,
    transport::stdio,
};
use serde::{Deserialize, Serialize};

use crate::cli::json_output::JsonProperties;
use crate::logic::views::outgoing_entries;

// ---------------------------------------------------------------------------
// Parameter structs
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CreateNoteParams {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct AppendNoteParams {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ShowNoteParams {
    pub path: String,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct SearchNotesParams {
    /// Search query. Optional when a date range is given. Give this or `queries`, never both.
    pub query: Option<String>,
    /// 1 to 10 variants of one question, searched together and fused into one ranked list. Give this or `query`, never both. Not combined with a date range.
    pub queries: Option<Vec<String>>,
    /// First day in range, YYYY-MM-DD (requires date_key)
    pub from: Option<String>,
    /// Last day in range, YYYY-MM-DD (requires date_key)
    pub to: Option<String>,
    /// Which date the range tests: `journal` (the date in a journal note's name) or a date property key. Use `property:journal` for a property literally named journal.
    pub date_key: Option<String>,
    /// Most hits to return (default 20, max 100; max 40 with `queries`)
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct WriteCardParams {
    /// The note the card describes
    pub path: String,
    /// The `source_hash` line from `show_note`, as it was when you read the note
    pub source_hash: String,
    /// The card, a JSON object: `summary` (text, at most 60 words), `keywords` (8 to 20 words that are not in the note, such as synonyms), `questions` (3 to 6 questions the note answers), `entities` (a list of `{"name": "...", "type": "person|project|organization|technology|place|other"}`), `note_type` (one of meeting, decision, idea, reference, howto, reflection, log, plan, todo, research, other), `dates` (a list of `YYYY-MM-DD`) and `language` (such as `en`). A note under 50 words may have fewer keywords and questions, at least one each.
    pub card: serde_json::Value,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct WikiInitParams {
    /// Folder for the raw source notes (default: sources inside the wiki folder, /wiki/sources)
    pub sources: Option<String>,
    /// Folder for the wiki pages (default: /wiki)
    pub wiki: Option<String>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct WikiCatalogueParams {
    /// Most pages to list (default 200)
    pub limit: Option<usize>,
    /// List the pages of one group, a folder under the wiki folder, such as
    /// `wiki/bees`. Take it from the overview.
    pub group: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct WikiClipParams {
    /// The https address of the page to save
    pub url: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ListNotesParams {
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct JournalParams {
    pub text: String,
    pub date: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct BacklinksParams {
    pub path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ChunksParams {
    pub path: String,
    /// A heading name, or a heading path as the listing prints it, such as
    /// `Title > Alpha`. Only the chunks under that heading come back, its
    /// subsections included. The match ignores case and surrounding spaces.
    /// An empty text lists the headings of the note and returns no body text.
    #[serde(default)]
    pub section: Option<String>,
}

/// The heading path of a chunk, as `A > B > C`. Empty when it has no heading.
fn breadcrumb_text(chunk: &ContentChunk) -> String {
    chunk
        .breadcrumb
        .replace(kimun_core::note::BREADCRUMB_SEP, " > ")
}

/// The chunks as text: each one after its heading path, blank line between.
fn chunk_lines(chunks: &[&ContentChunk]) -> String {
    chunks
        .iter()
        .map(|c| format!("[{}] {}", breadcrumb_text(c), c.text.trim()))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The heading paths of the chunks, one for each line, each path once, in
/// the order of the note. `None` when no chunk has a heading.
fn heading_lines(chunks: &[&ContentChunk]) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    let paths: Vec<String> = chunks
        .iter()
        .map(|c| breadcrumb_text(c))
        .filter(|path| !path.is_empty() && seen.insert(path.clone()))
        .collect();
    (!paths.is_empty()).then(|| paths.join("\n"))
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct OutlinksParams {
    pub path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RenameNoteParams {
    pub path: String,
    /// New filename stem — no extension, no path separator
    pub new_name: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct MoveNoteParams {
    pub path: String,
    pub new_path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct QuickNoteParams {
    /// Text content for the quick note
    pub content: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct OverwriteNoteParams {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ReplaceInNoteParams {
    pub path: String,
    /// Text to find
    pub old: String,
    /// Replacement text (may use $1/${name} capture references when regex is true)
    pub new: String,
    /// Replace every occurrence instead of requiring a unique match
    pub replace_all: Option<bool>,
    /// Treat `old` as a regular expression instead of a literal substring
    pub regex: Option<bool>,
    /// Preview the resulting content without writing the note (dry run)
    pub preview: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct DeleteNoteParams {
    pub path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetPropertiesParams {
    pub path: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetPropertyParams {
    pub path: String,
    /// Property key (case-insensitive; a new key is written as spelled)
    pub key: String,
    /// The value: a string (typed like the key's values in other notes, or by its look for a new key), a number, true/false, or an array of strings for a list
    pub value: serde_json::Value,
    /// Force a type: text, number, bool, date, datetime or list. Needed to store a value that doesn't fit the key's type elsewhere in the vault; only this note changes.
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// Frontmatter syntax for a note that has no frontmatter yet: "toml" (default) or "yaml". An existing block keeps its format.
    pub format: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RemovePropertyParams {
    pub path: String,
    /// Property key (case-insensitive)
    pub key: String,
}

/// `get_properties` reply: properties in the note's order, plus its labels.
#[derive(Serialize)]
struct PropertiesReply {
    properties: JsonProperties,
    tags: Vec<String>,
}

/// A `set_property` JSON value as core's [`PropertyInput`]: a string is left
/// to core's typing rules; a number, boolean or array *implies* its type (still
/// checked against the key's type in the vault); `kind` forces one.
fn property_input(value: &serde_json::Value, kind: Option<&str>) -> Result<PropertyInput, String> {
    use serde_json::Value;
    // One JSON scalar as the text core types, with the type it implies.
    fn scalar(v: &Value) -> Option<(String, Option<PropertyKind>)> {
        match v {
            Value::String(s) => Some((s.clone(), None)),
            Value::Number(n) => Some((n.to_string(), Some(PropertyKind::Number))),
            Value::Bool(b) => Some((b.to_string(), Some(PropertyKind::Bool))),
            _ => None,
        }
    }
    let forced = kind.map(str::parse::<PropertyKind>).transpose()?;
    let input = match value {
        Value::Array(items) => items
            .iter()
            .map(|item| scalar(item).map(|(text, _)| text))
            .collect::<Option<Vec<_>>>()
            .map(|values| PropertyInput::new(values).implied(PropertyKind::List))
            .ok_or("list items must be strings, numbers or true/false")?,
        _ => match scalar(value) {
            Some((text, Some(implied))) => PropertyInput::new(vec![text]).implied(implied),
            Some((text, None)) => PropertyInput::new(vec![text]),
            None => {
                return Err("value must be a string, number, true/false or an array".to_string());
            }
        },
    };
    Ok(input.forced(forced))
}

// ---------------------------------------------------------------------------
// Handler struct
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct KimunHandler {
    vault: Arc<NoteVault>,
    /// The limits and switches for `wiki_clip`. Strict unless a test says otherwise.
    fetch_policy: crate::clip::FetchPolicy,
    // Read at runtime by the `#[tool_handler]` / `#[prompt_handler]` generated
    // impls (see below); clippy can't see through the macro expansion, so it
    // flags these as unread despite being the live tool/prompt dispatch tables.
    #[allow(dead_code)]
    tool_router: ToolRouter<KimunHandler>,
    #[allow(dead_code)]
    prompt_router: PromptRouter<KimunHandler>,
}

// ---------------------------------------------------------------------------
// Tool implementations
// ---------------------------------------------------------------------------

/// Map a vault error to the result a note-operation handler returns: the core
/// user-facing message as a tool error the model can react to, or an internal
/// protocol error. The message and the recoverable/internal split both come from
/// core (`VaultError::user_message`), so the MCP server and the CLI render
/// identical wording and a new error variant flows automatically.
fn vault_err(e: kimun_core::error::VaultError) -> Result<CallToolResult, McpError> {
    match e.user_message() {
        Some(msg) => Ok(CallToolResult::error(vec![Content::text(msg)])),
        None => Err(McpError::internal_error(e.to_string(), None)),
    }
}

/// `true` when a rename or move failed because the source note is missing or the
/// destination is taken. Only these two cases keep the short "not found or
/// destination already exists" text. Every other failure, such as a protection
/// refusal, goes through [`vault_err`] with core's own message.
fn is_missing_or_taken(e: &kimun_core::error::VaultError) -> bool {
    use kimun_core::error::{FSError, VaultError};
    e.is_not_found()
        || match e {
            VaultError::NoteExists { .. }
            | VaultError::DirectoryExists { .. }
            | VaultError::FSError(FSError::AlreadyExists { .. })
            // `rename_dest_err` turns a taken destination into this variant.
            | VaultError::FSError(FSError::InvalidPath { .. }) => true,
            // The source file is gone: the raw IO error of the rename.
            VaultError::FSError(FSError::ReadFileError(io)) => {
                io.kind() == std::io::ErrorKind::NotFound
            }
            _ => false,
        }
}

/// The result of a failed rename or move.
fn rename_err(
    e: kimun_core::error::VaultError,
    from: &VaultPath,
    to: &VaultPath,
) -> Result<CallToolResult, McpError> {
    if is_missing_or_taken(&e) {
        Ok(CallToolResult::error(vec![Content::text(format!(
            "Note not found or destination already exists: {} → {}",
            from, to
        ))]))
    } else {
        vault_err(e)
    }
}

/// `content` without one leading `source_hash: <16 hex digits>` line, the
/// first line of a `show_note` reply, and the blank line after it. An agent
/// that writes a note it read with `show_note` may send that line back.
/// Written as is, it would push the frontmatter off line 1.
fn without_source_hash(content: &str) -> &str {
    let Some((first, rest)) = content.split_once('\n') else {
        return content;
    };
    let is_hash = first
        .trim_end_matches('\r')
        .strip_prefix("source_hash: ")
        .is_some_and(|hex| hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
    if !is_hash {
        return content;
    }
    rest.strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix('\n'))
        .unwrap_or(rest)
}

#[tool_router]
impl KimunHandler {
    pub fn new(vault: NoteVault) -> Self {
        Self {
            vault: Arc::new(vault),
            fetch_policy: crate::clip::FetchPolicy::strict(),
            tool_router: Self::tool_router(),
            prompt_router: Self::prompt_router(),
        }
    }

    #[tool(
        description = "Report today's date (local), the date keys the search tools accept as date_key, and whether the vault is a wiki: when it is, the reply names the wiki folders, the log note, the schema note and the required properties. Call it before a dated search, and read the schema note before you write wiki pages."
    )]
    async fn vault_info(&self) -> Result<CallToolResult, McpError> {
        match info::render(&self.vault).await {
            Ok(text) => Ok(CallToolResult::success(vec![Content::text(text)])),
            Err(e) => vault_err(e),
        }
    }

    fn resolve_path(path: &str) -> VaultPath {
        VaultPath::note_path_from(path)
    }

    /// Gives the handler a fetch policy for `wiki_clip`, so a test can reach a local server.
    #[cfg(test)]
    fn with_fetch_policy(mut self, policy: crate::clip::FetchPolicy) -> Self {
        self.fetch_policy = policy;
        self
    }

    /// Refreshes the wiki index notes after a write. A failure is logged and
    /// never changes the result of the tool that wrote.
    async fn after_write(&self, paths: &[VaultPath]) {
        if let Err(e) = self.vault.wiki_refresh_index(paths).await {
            log::warn!("could not refresh the wiki index: {e}");
        }
    }

    /// Runs `action` through core's apply as actor `mcp`, so the MCP write
    /// tools share Ask's data guards (protected sources, hand-edited pages,
    /// frontmatter checks), its backups and its `generated` stamp. Then
    /// refreshes the wiki index once for the paths the action touched. The
    /// caller maps the error, as a rename keeps its own message.
    async fn apply(&self, action: VaultAction) -> Result<(), VaultError> {
        let touched = self
            .vault
            .apply_action_deferring_index(&action, "mcp")
            .await?;
        self.after_write(&touched).await;
        Ok(())
    }

    #[tool(
        description = "Set up a wiki in this vault: the declaration file, the sources folder (inside the wiki folder), the wiki folder, and the schema and log notes. Call it first, before the other wiki tools. Anything that already exists is kept, so a second call changes nothing. Optional: sources and wiki name the two folders (defaults: /wiki/sources and /wiki).",
        annotations(destructive_hint = false)
    )]
    async fn wiki_init(
        &self,
        Parameters(p): Parameters<WikiInitParams>,
    ) -> Result<CallToolResult, McpError> {
        let options = kimun_core::WikiInitOptions {
            sources: p.sources.as_deref().map(VaultPath::new),
            wiki: p.wiki.as_deref().map(VaultPath::new),
        };
        match self.vault.wiki_init(options).await {
            Ok(report) => Ok(CallToolResult::success(vec![Content::text(
                super::wiki::init_text(&report),
            )])),
            Err(e) => vault_err(e),
        }
    }

    #[tool(
        description = "Check the vault against the wiki rules and list every finding as a line: `problem` or `info`, the rule, the note, and a message. The call succeeds even when it finds problems, because the tool ran. Works with or without a wiki declaration; with one, the wiki rules apply too (see wiki_init).",
        annotations(read_only_hint = true)
    )]
    async fn wiki_check(&self) -> Result<CallToolResult, McpError> {
        match self.vault.wiki_check().await {
            Ok(report) => Ok(CallToolResult::success(vec![Content::text(
                super::wiki::check_text(&report),
            )])),
            Err(e) => vault_err(e),
        }
    }

    #[tool(
        description = "List the wiki pages with their title, type and description, one per line. Needs a declared wiki: call wiki_init first. limit sets the most pages (default 200). When the wiki has more pages than limit and the pages fall into two or more groups (a group is a folder under the wiki folder; the pages at the top of the wiki count as one group), the result is an overview instead: one line per group with its page count and its description or first titles. Call again with group set to a folder from the overview to list that group's pages. When the pages form one group only, the result is the first limit pages. Whenever pages are left out of a list, the last line says how many are shown, as \"N of M pages shown\".",
        annotations(read_only_hint = true)
    )]
    async fn wiki_catalogue(
        &self,
        Parameters(p): Parameters<WikiCatalogueParams>,
    ) -> Result<CallToolResult, McpError> {
        let group = p.group.as_deref().map(VaultPath::new);
        match self
            .vault
            .wiki_catalogue(group.as_ref(), p.limit.unwrap_or(kimun_core::CATALOGUE_CAP))
            .await
        {
            Ok(view) => Ok(CallToolResult::success(vec![Content::text(
                super::wiki::group_catalogue_text(&view, group.as_ref()),
            )])),
            Err(e) => vault_err(e),
        }
    }

    #[tool(
        description = "Give every source note that has no content hash its hash and ingest date. Needs a declared wiki: call wiki_init first. A source that cannot be stamped is skipped and listed in the reply; the call still succeeds.",
        annotations(destructive_hint = false)
    )]
    async fn wiki_stamp(&self) -> Result<CallToolResult, McpError> {
        match self.vault.wiki_stamp().await {
            Ok(report) => Ok(CallToolResult::success(vec![Content::text(
                super::wiki::stamp_text(&report),
            )])),
            Err(e) => vault_err(e),
        }
    }

    #[tool(
        description = "Rewrite the index.md files of the wiki from its pages. Needs a wiki declaration.",
        annotations(destructive_hint = false)
    )]
    async fn wiki_index(&self) -> Result<CallToolResult, McpError> {
        match self.vault.wiki_index().await {
            Ok(report) => Ok(CallToolResult::success(vec![Content::text(
                super::wiki::index_text(&report),
            )])),
            Err(e) => vault_err(e),
        }
    }

    #[tool(
        description = "Fetch a web page and save it as a source note in the wiki. Needs a declared wiki (call wiki_init first) and an https address. Pages on private or local networks are refused. The reply gives the note path and the page title.",
        annotations(open_world_hint = true, destructive_hint = false)
    )]
    async fn wiki_clip(
        &self,
        Parameters(p): Parameters<WikiClipParams>,
    ) -> Result<CallToolResult, McpError> {
        match crate::clip::clip_url(&self.vault, &p.url, &self.fetch_policy).await {
            Ok(outcome) => Ok(CallToolResult::success(vec![Content::text(
                super::wiki::clip_text(&outcome),
            )])),
            Err(crate::clip::ClipFailure::Vault(e)) => vault_err(e),
            Err(crate::clip::ClipFailure::Clip(e)) => {
                Ok(CallToolResult::error(vec![Content::text(e.to_string())]))
            }
        }
    }

    #[tool(
        description = "Create a new note at the given vault path with the given markdown content. Fails if the note already exists."
    )]
    async fn create_note(
        &self,
        Parameters(p): Parameters<CreateNoteParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        let content = without_source_hash(&p.content);
        // Saving pasted text as a new source is how the wiki skill ingests
        // it, and core's apply refuses every path in the sources folder.
        // The plain create still refuses a source that exists.
        let created = if matches!(self.vault.zone_of(&vault_path).await, Ok(Zone::Sources)) {
            let created = self.vault.create_note(&vault_path, content).await;
            if created.is_ok() {
                self.after_write(std::slice::from_ref(&vault_path)).await;
            }
            created.map(|_| ())
        } else {
            self.apply(VaultAction::CreateNote {
                path: vault_path.clone(),
                text: content.to_string(),
                source: None,
            })
            .await
        };
        match created {
            Ok(()) => Ok(CallToolResult::success(vec![Content::text(format!(
                "Note created: {}",
                vault_path
            ))])),
            Err(e) => vault_err(e),
        }
    }

    #[tool(description = "Append text to an existing note. Creates the note if it does not exist.")]
    async fn append_note(
        &self,
        Parameters(p): Parameters<AppendNoteParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        let action = VaultAction::AppendNote {
            path: vault_path.clone(),
            text: without_source_hash(&p.content).to_string(),
        };
        if let Err(e) = self.apply(action).await {
            return vault_err(e);
        }
        Ok(CallToolResult::success(vec![Content::text(format!(
            "Note saved: {}",
            vault_path
        ))]))
    }

    #[tool(
        description = "Replace a note's entire content with new markdown. The previous content is backed up first. Destructive. Never include a `source_hash:` line from show_note: it is metadata, not part of the note. A leading one is dropped.",
        annotations(destructive_hint = true)
    )]
    async fn overwrite_note(
        &self,
        Parameters(p): Parameters<OverwriteNoteParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        // No hash: MCP has no read step to pin (ADR 0073, amendment "MCP
        // writes use the core action path"). Core still refuses empty text
        // and every other unsafe overwrite.
        let action = VaultAction::OverwriteNote {
            path: vault_path.clone(),
            text: without_source_hash(&p.content).to_string(),
            expected_hash: None,
        };
        match self.apply(action).await {
            Ok(()) => Ok(CallToolResult::success(vec![Content::text(format!(
                "Note saved: {}",
                vault_path
            ))])),
            Err(e) => vault_err(e),
        }
    }

    #[tool(
        description = "Replace text in a note. `old` is a literal substring by default; set regex=true to treat it as a regular expression, in which case `new` may reference capture groups ($1, ${name}; $$ for a literal $). The match must be unique unless replace_all is true. Set preview=true to get the resulting content back without writing (dry run). The previous content is backed up first. Destructive.",
        annotations(destructive_hint = true)
    )]
    async fn replace_in_note(
        &self,
        Parameters(p): Parameters<ReplaceInNoteParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        let all = p.replace_all.unwrap_or(false);
        let regex = p.regex.unwrap_or(false);

        if p.preview.unwrap_or(false) {
            return match self
                .vault
                .preview_replace(&vault_path, &p.old, &p.new, all, regex)
                .await
            {
                Ok(pv) => Ok(CallToolResult::success(vec![Content::text(format!(
                    "{} occurrence(s) would be replaced in {} (preview — not written). Resulting content:\n\n{}",
                    pv.count, vault_path, pv.content
                ))])),
                Err(e) => vault_err(e),
            };
        }

        // Core restamps a wiki page, so the tool's own edit does not read as
        // a hand edit, and leaves a page edited by hand before it flagged.
        match self
            .vault
            .replace_in_note_stamped(&vault_path, &p.old, &p.new, all, regex, "mcp")
            .await
        {
            Ok(n) => {
                self.after_write(std::slice::from_ref(&vault_path)).await;
                Ok(CallToolResult::success(vec![Content::text(format!(
                    "Replaced {} occurrence(s) in {}",
                    n, vault_path
                ))]))
            }
            Err(e) => vault_err(e),
        }
    }

    #[tool(
        description = "Delete a note. The content is backed up first. Destructive.",
        annotations(destructive_hint = true)
    )]
    async fn delete_note(
        &self,
        Parameters(p): Parameters<DeleteNoteParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        let action = VaultAction::DeleteNote {
            path: vault_path.clone(),
            expected_hash: None,
        };
        match self.apply(action).await {
            Ok(()) => Ok(CallToolResult::success(vec![Content::text(format!(
                "Note deleted: {}",
                vault_path
            ))])),
            Err(e) => vault_err(e),
        }
    }

    #[tool(
        description = "Return a note's frontmatter properties as JSON, in the note's order: {\"properties\": {\"status\": \"done\", \"priority\": 2, \"due\": \"2024-03-01\", \"tags\": [\"a\"]}, \"tags\": [\"a\", \"inline\"]}. A key the note has with no value (YAML `due:`) or with one that can't be read (a TOML time of day, nan) is null. `tags` is every label of the note — its inline #hashtags plus its frontmatter tags."
    )]
    async fn get_properties(
        &self,
        Parameters(p): Parameters<GetPropertiesParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        // Both fields from the one text read, so they can't disagree when the
        // index lags behind an outside edit.
        let meta = match self.vault.get_note_text(&vault_path).await {
            Ok(text) => NoteMetadata::of(&text),
            Err(e) => return vault_err(e),
        };
        let reply = PropertiesReply {
            properties: JsonProperties(meta.properties),
            tags: meta.tags,
        };
        let json = serde_json::to_string(&reply)
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        Ok(CallToolResult::success(vec![Content::text(json)]))
    }

    #[tool(
        description = "Set a frontmatter property on a note, keeping the rest of its frontmatter (format, comments, order) as is. `value` is a string, number, true/false, or an array of strings (a list). `tags` is always a list (comma-separated text becomes separate items; [] clears it); `aliases` and `cssclasses` are always lists too, values kept as given. Any other value must fit the type the key has in other notes — a string is read as that type (a single string for a list key becomes a one-item list), and a number, true/false or array must match it too; a value that doesn't fit is refused — pass `type` to store it anyway (only this note changes). For a key no other note has, a number/true/false/array keeps its JSON type and a string is typed by its look: 5 → number, true → true/false, 2024-03-01 → date, 2024-03-01T14:30 → date-time (local, or with its offset as written), else text; text that only looks numeric (02134, 1.10) stays text. A note without frontmatter gets a TOML (+++) block unless format is \"yaml\"."
    )]
    async fn set_property(
        &self,
        Parameters(p): Parameters<SetPropertyParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        let input = property_input(&p.value, p.kind.as_deref()).and_then(|input| {
            let format = p
                .format
                .as_deref()
                .map(str::parse::<FrontmatterFormat>)
                .transpose()?;
            Ok((input, format.unwrap_or_default()))
        });
        let (input, format) = match input {
            Ok(input) => input,
            Err(msg) => return Ok(CallToolResult::error(vec![Content::text(msg)])),
        };
        match self
            .vault
            .set_property_from_input(&vault_path, &p.key, &input, format)
            .await
        {
            Ok(value) => {
                self.after_write(std::slice::from_ref(&vault_path)).await;
                Ok(CallToolResult::success(vec![Content::text(format!(
                    "Set {} = {} ({}) in {}",
                    p.key,
                    value,
                    value.kind(),
                    vault_path
                ))]))
            }
            Err(e) => vault_err(e),
        }
    }

    #[tool(
        description = "Remove a frontmatter property from a note (with any comment lines directly above it). Not an error when the note doesn't have it.",
        annotations(destructive_hint = true)
    )]
    async fn remove_property(
        &self,
        Parameters(p): Parameters<RemovePropertyParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        match self.vault.remove_property(&vault_path, &p.key).await {
            Ok(true) => {
                self.after_write(std::slice::from_ref(&vault_path)).await;
                Ok(CallToolResult::success(vec![Content::text(format!(
                    "Removed {} from {}",
                    p.key, vault_path
                ))]))
            }
            Ok(false) => Ok(CallToolResult::success(vec![Content::text(format!(
                "No property '{}' in {}",
                p.key, vault_path
            ))])),
            Err(e) => vault_err(e),
        }
    }

    #[tool(
        description = "Return the full markdown content of a note. The first line, `source_hash: <hex>`, identifies this version of the note. Pass it to write_card. That line is metadata, not part of the note: never write it back into a note."
    )]
    async fn show_note(
        &self,
        Parameters(p): Parameters<ShowNoteParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        let text = match self.vault.get_note_text(&vault_path).await {
            Ok(text) => text,
            Err(e) => return vault_err(e),
        };
        let hash = match self.vault.note_source_hash(&vault_path).await {
            Ok(hash) => hash,
            Err(e) => return vault_err(e),
        };
        Ok(CallToolResult::success(vec![Content::text(format!(
            "source_hash: {hash}\n\n{text}"
        ))]))
    }

    #[tool(
        description = "Save a card for a note: a summary, keywords, questions and entities that make the note easier to find by meaning. Write one after you read a note that has no card. Take source_hash from the first line of show_note, taken when you read the note. If the note changed since, the call is refused: read it again. The card is a JSON object (see its schema). Keywords should be words the note does not use, such as synonyms and broader terms. If the reply says card writing is turned off, stop calling this tool for the rest of the session.",
        annotations(destructive_hint = false)
    )]
    async fn write_card(
        &self,
        Parameters(p): Parameters<WriteCardParams>,
    ) -> Result<CallToolResult, McpError> {
        use crate::agent::tools::card_error_text;
        let tool_error = |msg: String| Ok(CallToolResult::error(vec![Content::text(msg)]));
        let card: kimun_core::Card = match serde_json::from_value(p.card) {
            Ok(card) => card,
            Err(e) => return tool_error(format!("The card does not match the schema: {e}")),
        };
        let path = Self::resolve_path(&p.path);
        let stamp = kimun_core::CardStamp {
            model: "harness".to_string(),
            generated_by: "kimun:mcp".to_string(),
        };
        match self
            .vault
            .write_card(&path, p.source_hash.trim(), card, stamp)
            .await
        {
            Ok(()) => Ok(CallToolResult::success(vec![Content::text(format!(
                "Card saved for {path}."
            ))])),
            Err(e) => tool_error(card_error_text(&e)),
        }
    }

    #[tool(
        description = "Search notes by query. Supports =name (or name:name) to match by note name, @heading (or in:heading), /path prefix, #label (or lb:label) for hashtag-derived labels, <note (or lk:note) for notes that link to the given note (its backlinks), >note (or fwd:note) for the notes the given note links to (its forward links), %key<op>value (or prop:key<op>value) for frontmatter properties with op one of = != < <= > >= (e.g. %status=done, %priority>=2, %due<2024-04-01; numbers compare numerically, dates chronologically, on a list = means contains; quote values or keys with spaces: %status=\"in progress\", %\"due date\"<2024-04-01; * is a wildcard with = and !=: %status=d*) or a bare %key for notes that have the property at all, ^%key (or or:prop:key; ^%\"due date\" for a key with spaces) to sort by a property (-^%key descending; notes without it last), and - prefix for exclusion (e.g. -term, -#label, -lb:label, -=name, -@heading, -/path, -<note, -lk:note, ->note, -fwd:note, -%key, -%key=value). The link filters match by note name (the .md extension is optional, case-insensitive); a bare name matches a linked note in any folder, a path like <dir/note disambiguates, and * wildcards are allowed (<proj*). Labels (#label) come from hashtags in note body text and from the frontmatter `tags` property (a list, or one string) — hashtags written inside frontmatter, fenced code blocks, inline code, HTML, markdown link bodies, [[wikilinks]], footnote markers ([^#x]) and link reference definitions ([r]: #x) are not indexed, and neither is an escaped \\#name. Inline label names hold letters, digits and combining marks of any script and `_` (a digits-only name such as #2024 is a label), with single separators between them: `-`, `/`, U+200C or U+200D; a name cannot start with a separator, and a separator at the end is not part of the label; labels are flat (#sub does not find sub/tag); * is a wildcard in an unquoted label (#sub/*, #*, -#*); all labels are matched case-insensitively. Long queries are truncated at 8 KB. Optional date range: from and/or to (YYYY-MM-DD, inclusive) with date_key (`journal` for the date in a journal note's name, or a date property key; `property:journal` for a property literally named journal). With a range and no query, notes in range are listed newest first; with a query, in relevance order. Give a query, a range, or both. limit sets the most hits returned (default 20, max 100). Each hit shows `path — title`, then its dates, tags, link counts and a snippet. With `query`, results come in relevance order (best match of the words, with stems and synonyms). For a question about meaning or topic, give `queries` instead: 4 to 10 short variants of the question (1 to 10 allowed), each 2 to 6 words, with synonyms, broader and narrower terms, answer-shaped phrases, entity names and other languages the vault uses. The variants are searched together and merged into one list; each hit adds `matched_by` (the lists that found it: `q1` is the first variant) and the note's card summary when it has one. A first line `weak: true` means the evidence is thin: search again with different variants. Give `query` or `queries`, never both; `queries` does not take a date range, and its limit is at most 40."
    )]
    async fn search_notes(
        &self,
        Parameters(p): Parameters<SearchNotesParams>,
    ) -> Result<CallToolResult, McpError> {
        let tool_error = |msg: String| Ok(CallToolResult::error(vec![Content::text(msg)]));
        let query = results::present(p.query.as_deref()).unwrap_or("");
        // Some agent apps fill an optional list with `[]`: that means not set.
        let queries = p.queries.as_deref().filter(|q| !q.is_empty());
        if !query.is_empty() && queries.is_some() {
            return tool_error(
                "Give either query or queries, not both. Use queries for several variants of one question."
                    .to_string(),
            );
        }
        if let Some(queries) = queries {
            return self.search_fused_tool(queries, &p).await;
        }
        let range = match results::resolve_range(
            &self.vault,
            p.from.as_deref(),
            p.to.as_deref(),
            p.date_key.as_deref(),
        )
        .await
        {
            Ok(r) => r,
            Err(results::RangeError::Tool(m)) => return tool_error(m),
            Err(results::RangeError::Vault(e)) => return vault_err(e),
        };
        if query.is_empty() && range.is_none() {
            return tool_error(
                "Give a query, or a date range with date_key. Listing the whole vault is not supported; use list_notes for that."
                    .to_string(),
            );
        }
        let results = if let Some(range) = range {
            let filter = kimun_core::DateFilter {
                source: results::parse_date_key(&range.key),
                from: range.from,
                to: range.to,
            };
            self.vault.search_notes_dated(query, &filter).await
        } else {
            self.vault.search_notes(query).await
        };
        let results = match results {
            Ok(r) => r,
            Err(e) => return vault_err(e),
        };
        if results.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text(
                "No results found.",
            )]));
        }
        let cap = (p.limit.map(|l| l as usize).unwrap_or(results::DEFAULT_HITS))
            .clamp(1, results::MAX_HITS);
        let total = results.len();
        let mut hits = Vec::new();
        for (entry, content) in results.iter().take(cap) {
            match results::build_hit(&self.vault, &entry.path, &content.title).await {
                Ok(hit) => hits.push(results::render_hit(&hit)),
                Err(e) => return vault_err(e),
            }
        }
        let mut text = hits.join("\n");
        if total > cap {
            text.push_str(&format!("\n(showing {cap} of {total} results)"));
        }
        Ok(CallToolResult::success(vec![Content::text(text)]))
    }

    /// The `queries` form of `search_notes`: one fused, ranked list.
    async fn search_fused_tool(
        &self,
        queries: &[String],
        p: &SearchNotesParams,
    ) -> Result<CallToolResult, McpError> {
        let tool_error = |msg: String| Ok(CallToolResult::error(vec![Content::text(msg)]));
        if let Err(msg) = crate::agent::tools::check_queries(queries) {
            return tool_error(msg);
        }
        let queries: Vec<String> = queries.iter().map(|q| q.trim().to_string()).collect();
        if results::present(p.from.as_deref()).is_some()
            || results::present(p.to.as_deref()).is_some()
            || results::present(p.date_key.as_deref()).is_some()
        {
            return tool_error(
                "A date range works with query, not with queries. Search with query and a date range, or use queries alone."
                    .to_string(),
            );
        }
        let cap = (p.limit.map(|l| l as usize).unwrap_or(results::DEFAULT_HITS))
            .clamp(1, results::MAX_FUSED_HITS);
        let fused = match self.vault.search_fused(&queries, cap).await {
            Ok(r) => r,
            Err(e) => return vault_err(e),
        };
        if fused.hits.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text(
                "No results found.",
            )]));
        }
        let mut hits = Vec::new();
        for found in &fused.hits {
            let mut hit = match results::build_hit(
                &self.vault,
                &found.entry.path,
                &found.content.title,
            )
            .await
            {
                Ok(hit) => hit,
                Err(e) => return vault_err(e),
            };
            hit.matched_by = found
                .matched_by
                .iter()
                .map(crate::agent::tools::matched_label)
                .collect();
            // The agent's search and FIND show the same card summary, from
            // core: a current card file, or a wiki page's `description`.
            hit.card = self
                .vault
                .card_summary(&found.entry.path)
                .await
                .map(|summary| results::cap_chars(&summary, 600));
            hits.push(results::render_hit(&hit));
        }
        let mut text = String::new();
        if let Some(line) = crate::agent::tools::weak_line(fused.weak, queries.len()) {
            text.push_str(line);
            text.push('\n');
        }
        text.push_str(&hits.join("\n"));
        if fused.total_hits > fused.hits.len() {
            text.push_str(&format!(
                "\n(showing {} of {} results)",
                fused.hits.len(),
                fused.total_hits
            ));
        }
        Ok(CallToolResult::success(vec![Content::text(text)]))
    }

    #[tool(description = "List all notes in the vault, optionally filtered by path prefix.")]
    async fn list_notes(
        &self,
        Parameters(p): Parameters<ListNotesParams>,
    ) -> Result<CallToolResult, McpError> {
        let all = self
            .vault
            .get_all_notes()
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        let filtered: Vec<_> = match &p.path {
            None => all,
            Some(prefix) => {
                let norm = prefix.trim_matches('/');
                all.into_iter()
                    .filter(|(entry, _)| {
                        let mut p = entry.path.clone();
                        p.to_relative();
                        p.to_string().starts_with(norm)
                    })
                    .collect()
            }
        };
        if filtered.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text(
                "No notes found.",
            )]));
        }
        let lines: Vec<String> = filtered
            .iter()
            .map(|(entry, content)| format!("{} — {}", entry.path, content.title))
            .collect();
        Ok(CallToolResult::success(vec![Content::text(
            lines.join("\n"),
        )]))
    }

    #[tool(
        description = "Append text to today's journal entry (or a specific date). Creates the entry if absent."
    )]
    async fn journal(
        &self,
        Parameters(p): Parameters<JournalParams>,
    ) -> Result<CallToolResult, McpError> {
        // Both today and a specific date resolve to journal/<date> (core's
        // rule, shared with Ask's journal append). The path is resolved here
        // for the reply, and a bad date keeps its own message.
        let vault_path = match self.vault.journal_entry_path(p.date.as_deref()) {
            Ok((_, path)) => path,
            Err(e) => return Ok(CallToolResult::error(vec![Content::text(e.to_string())])),
        };
        let action = VaultAction::JournalAppend {
            date: p.date.clone(),
            text: without_source_hash(&p.text).to_string(),
        };
        if let Err(e) = self.apply(action).await {
            return vault_err(e);
        }
        Ok(CallToolResult::success(vec![Content::text(format!(
            "Note saved: {}",
            vault_path
        ))]))
    }

    #[tool(description = "Return the list of notes that link to the given note (backlinks).")]
    async fn get_backlinks(
        &self,
        Parameters(p): Parameters<BacklinksParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        let backlinks = self
            .vault
            .get_backlinks(&vault_path)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;
        if backlinks.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text(
                "No backlinks found.",
            )]));
        }
        let lines: Vec<String> = backlinks
            .iter()
            .map(|(entry, content)| format!("{} — {}", entry.path, content.title))
            .collect();
        Ok(CallToolResult::success(vec![Content::text(
            lines.join("\n"),
        )]))
    }

    #[tool(
        description = "Return the content chunks (sections) of a note, each after its heading path. Without section, every chunk comes back. To read one part of a long note, pass section with a heading name: only the chunks under that heading come back, its subsections included (case does not matter). Pass an empty section to list the headings of the note, with no body text."
    )]
    async fn get_chunks(
        &self,
        Parameters(p): Parameters<ChunksParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);
        let chunks_map = self
            .vault
            .get_note_chunks(&vault_path)
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let chunks: Vec<&ContentChunk> = chunks_map.values().flatten().collect();
        if chunks.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text(
                "No chunks found.",
            )]));
        }
        let text = match p.section.as_deref().map(str::trim) {
            None => chunk_lines(&chunks),
            Some("") => {
                heading_lines(&chunks).unwrap_or_else(|| "This note has no headings.".to_string())
            }
            Some(name) => {
                let picked: Vec<&ContentChunk> = chunks
                    .iter()
                    .copied()
                    .filter(|c| c.is_in_section(name))
                    .collect();
                if picked.is_empty() {
                    let headings = heading_lines(&chunks)
                        .unwrap_or_else(|| "This note has no headings.".to_string());
                    return Ok(CallToolResult::error(vec![Content::text(format!(
                        "No section named \"{name}\". Headings of this note:\n{headings}"
                    ))]));
                }
                chunk_lines(&picked)
            }
        };
        Ok(CallToolResult::success(vec![Content::text(text)]))
    }

    #[tool(
        description = "Return the list of notes that this note links to (wikilinks and markdown links, each resolved: every note a shared wikilink name matches; a link to no note lists the path it would create)."
    )]
    async fn get_outlinks(
        &self,
        Parameters(p): Parameters<OutlinksParams>,
    ) -> Result<CallToolResult, McpError> {
        let vault_path = Self::resolve_path(&p.path);

        let md_note = match self.vault.get_markdown_and_links(&vault_path).await {
            Ok(n) => n,
            Err(e) => return vault_err(e),
        };

        // Each link resolved by its form, like LINKS Outgoing: a wikilink
        // name finds its note in any folder (every candidate when several
        // share it), a markdown link is an exact path.
        let entries = outgoing_entries(&self.vault, md_note.links).await;
        if entries.is_empty() {
            return Ok(CallToolResult::success(vec![Content::text(
                "No outlinks found.",
            )]));
        }

        let lines: Vec<String> = entries
            .into_iter()
            .map(|entry| {
                let title = if entry.title.is_empty() {
                    entry.path.get_clean_name()
                } else {
                    entry.title
                };
                format!("{} — {}", entry.path, title)
            })
            .collect();

        Ok(CallToolResult::success(vec![Content::text(
            lines.join("\n"),
        )]))
    }

    #[tool(
        description = "Rename a note within its current directory (filename only). Use move_note to change the directory."
    )]
    async fn rename_note(
        &self,
        Parameters(p): Parameters<RenameNoteParams>,
    ) -> Result<CallToolResult, McpError> {
        if p.new_name.contains('/') {
            return Ok(CallToolResult::error(vec![Content::text(
                "new_name must not contain '/'. Use move_note to change a note's directory.",
            )]));
        }

        let from = Self::resolve_path(&p.path);
        let (parent, _) = from.get_parent_path();
        let to = parent
            .append(&VaultPath::note_path_from(&p.new_name))
            .absolute();

        let action = VaultAction::RenameNote {
            from: from.clone(),
            to: to.clone(),
        };
        match self.apply(action).await {
            Ok(()) => Ok(CallToolResult::success(vec![Content::text(format!(
                "Note renamed: {} → {}",
                from, to
            ))])),
            Err(e) => rename_err(e, &from, &to),
        }
    }

    #[tool(
        description = "Move a note to a new vault path (different directory and/or name). Backlinks in other notes are updated automatically."
    )]
    async fn move_note(
        &self,
        Parameters(p): Parameters<MoveNoteParams>,
    ) -> Result<CallToolResult, McpError> {
        let from = Self::resolve_path(&p.path);
        let to = Self::resolve_path(&p.new_path);

        let action = VaultAction::RenameNote {
            from: from.clone(),
            to: to.clone(),
        };
        match self.apply(action).await {
            Ok(()) => Ok(CallToolResult::success(vec![Content::text(format!(
                "Note moved: {} → {}",
                from, to
            ))])),
            Err(e) => rename_err(e, &from, &to),
        }
    }

    #[tool(
        description = "Quickly capture a thought into a timestamped note in the inbox directory. Returns the path of the created note."
    )]
    async fn quick_note(
        &self,
        Parameters(p): Parameters<QuickNoteParams>,
    ) -> Result<CallToolResult, McpError> {
        let content = without_source_hash(&p.content);
        if content.trim().is_empty() {
            return Ok(CallToolResult::error(vec![Content::text(
                "Content cannot be empty.",
            )]));
        }
        match self.vault.quick_note(content).await {
            Ok(details) => {
                self.after_write(std::slice::from_ref(&details.path)).await;
                Ok(CallToolResult::success(vec![Content::text(format!(
                    "Note saved: {}",
                    details.path
                ))]))
            }
            Err(e) => Err(McpError::internal_error(e.to_string(), None)),
        }
    }
}

// ---------------------------------------------------------------------------
// ServerHandler implementation
// ---------------------------------------------------------------------------

/// The answering method, shared with `skills/kimun-ask/SKILL.md`. CI checks
/// that the skill carries the same text (`.github/scripts/check-agent-guidance.py`).
pub(crate) const GUIDANCE: &str = include_str!("guidance.md");

/// Notes about the index and version errors, appended to the guidance.
const INDEX_NOTES: &str = "Kimun notes MCP server — read and write vault notes via tools. \
             Search, listing, backlinks, and labels are served from an index that \
             these tools keep in sync automatically. If vault files are modified \
             outside Kimün (e.g. edited directly with sed, another editor, or a sync \
             tool), the index goes stale and results may be wrong until the workspace \
             is reindexed — run `kimun workspace reindex` and reconnect to this server. \
             If a tool fails with \"This vault's index was made by a newer version of \
             Kimün\", this server is older than the app that last opened the vault. A \
             reindex does not fix it and retrying does not help. Tell the user to update \
             the terminal app (`kimun update --check` shows whether a release is \
             available, `kimun update` installs it; a Homebrew or cargo install uses its \
             own upgrade command, which `kimun update` prints), then reconnect to this \
             server. An index from an older version needs no action: Kimün rebuilds it \
             on its own.";

/// The block of `guidance` between the `short:start` and `short:end` markers,
/// trimmed. Empty when the markers are missing.
fn short_guidance(guidance: &str) -> &str {
    const START: &str = "<!-- short:start -->";
    const END: &str = "<!-- short:end -->";
    let Some(from) = guidance.find(START).map(|i| i + START.len()) else {
        return "";
    };
    match guidance[from..].find(END) {
        Some(len) => guidance[from..from + len].trim(),
        None => "",
    }
}

#[tool_handler]
#[prompt_handler]
impl ServerHandler for KimunHandler {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .build(),
        )
        .with_instructions(format!(
            "{short_guidance}\n\n{INDEX_NOTES}",
            short_guidance = short_guidance(GUIDANCE)
        ))
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let notes = self
            .vault
            .get_all_notes()
            .await
            .map_err(|e| McpError::internal_error(e.to_string(), None))?;

        let resources: Vec<Resource> = notes
            .into_iter()
            .map(|(entry, content)| {
                // Build URI: note://{relative_path_with_ext}
                let mut rel_path = entry.path.clone();
                rel_path.to_relative();
                let uri = format!("note://{}", rel_path.to_string_with_ext());

                // Name: title from NoteContentData, or stem of filename if title empty
                let name = if content.title.is_empty() {
                    entry.path.get_clean_name()
                } else {
                    content.title.clone()
                };

                RawResource::new(uri, name)
                    .with_mime_type("text/markdown")
                    .no_annotation()
            })
            .collect();

        Ok(ListResourcesResult {
            resources,
            next_cursor: None,
            meta: None,
        })
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<ReadResourceResult, McpError> {
        let uri = &request.uri;

        // Validate URI scheme
        let path_with_ext = uri.strip_prefix("note://").ok_or_else(|| {
            McpError::invalid_params(
                format!("invalid URI scheme — expected note://, got: {}", uri),
                None,
            )
        })?;

        let vault_path = VaultPath::note_path_from(path_with_ext);

        // Fetch note text
        match self.vault.get_note_text(&vault_path).await {
            Ok(text) => Ok(ReadResourceResult::new(vec![ResourceContents::text(
                text,
                uri.clone(),
            )])),
            Err(kimun_core::error::VaultError::FSError(
                kimun_core::error::FSError::VaultPathNotFound { .. },
            )) => Err(McpError::invalid_params(
                format!("note not found: {}", uri),
                None,
            )),
            Err(e) => Err(McpError::internal_error(e.to_string(), None)),
        }
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        Ok(ListResourceTemplatesResult {
            resource_templates: vec![],
            next_cursor: None,
            meta: None,
        })
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

pub async fn run(config_path: Option<PathBuf>) -> Result<()> {
    let (vault, _) = crate::cli::helpers::create_and_init_vault(config_path).await?;
    let handler = KimunHandler::new(vault);
    let service = handler.serve(stdio()).await.map_err(|e| eyre!("{e}"))?;
    let served = service.waiting().await;
    served.map_err(|e| eyre!("{e}"))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::{NoteVault, VaultConfig};
    use tempfile::TempDir;

    #[test]
    fn short_guidance_takes_only_the_marked_block() {
        let full = "intro\n<!-- short:start -->\nline one\nline two\n<!-- short:end -->\nrest";
        assert_eq!(short_guidance(full), "line one\nline two");
        assert_eq!(short_guidance("no markers"), "");
    }

    #[test]
    fn real_guidance_has_a_short_block() {
        let short = short_guidance(GUIDANCE);
        assert!(short.contains("vault_info"));
        assert!(!short.contains("Research a topic"));
    }

    #[test]
    fn full_guidance_teaches_queries_and_cards_and_has_the_older_binary_line() {
        assert!(!GUIDANCE.contains("semantic_search"));
        assert!(GUIDANCE.contains("## Writing the variants"));
        assert!(GUIDANCE.contains("`write_card`"));
        assert!(GUIDANCE.contains("card writing is turned off"));
        assert!(GUIDANCE.contains("search_notes"));
        let line = GUIDANCE
            .lines()
            .find(|l| l.contains("older than this method"))
            .expect("older-binary line");
        assert!(line.contains("vault_info"));
        assert!(line.contains("queries"));
        assert!(line.contains("update Kimün"));
    }

    #[test]
    fn short_block_does_not_mention_the_server_rule() {
        let short = short_guidance(GUIDANCE);
        assert!(!short.contains("## When the tools are missing"));
        assert!(!short.contains("older than this method"));
    }

    #[tokio::test]
    async fn instructions_contain_short_guidance() {
        let (handler, _dir) = make_handler().await;
        let text = handler.get_info().instructions.unwrap();
        assert!(text.contains(short_guidance(GUIDANCE)));
        assert!(text.contains("the index goes stale"));
        assert!(text.contains("was made by a newer version"));
    }

    async fn make_handler() -> (KimunHandler, TempDir) {
        let dir = TempDir::new().unwrap();
        let vault = NoteVault::new(crate::test_support::vault_config(crate::test_support::sys(
            dir.path(),
        )))
        .await
        .unwrap();
        vault.validate_and_init().await.unwrap();
        let handler = KimunHandler::new(vault);
        (handler, dir)
    }

    /// A handler over a vault with source protection on and a wiki declared.
    /// `/wiki/sources/a` exists and is protected.
    async fn make_protected_handler() -> (KimunHandler, TempDir) {
        let dir = TempDir::new().unwrap();
        let vault = NoteVault::new(VaultConfig {
            origin: kimun_core::EditOrigin::Automated,
            ..crate::test_support::vault_config(crate::test_support::sys(dir.path()))
        })
        .await
        .unwrap();
        vault.validate_and_init().await.unwrap();
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        vault
            .create_note(
                &VaultPath::note_path_from("/wiki/sources/a"),
                "# A\n\nraw text",
            )
            .await
            .unwrap();
        (KimunHandler::new(vault), dir)
    }

    #[tokio::test]
    async fn append_note_on_a_protected_source_is_a_recoverable_error() {
        let (handler, _dir) = make_protected_handler().await;
        let result = handler
            .append_note(Parameters(AppendNoteParams {
                path: "/wiki/sources/a".to_string(),
                content: "more".to_string(),
            }))
            .await
            .expect("a protection refusal is a tool error, not a protocol error");
        assert!(!is_success(&result));
        assert!(result_text(&result).contains(".kimun/wiki.toml"));
    }

    #[tokio::test]
    async fn rename_note_on_a_protected_source_names_the_protection_not_a_missing_note() {
        let (handler, _dir) = make_protected_handler().await;
        let result = handler
            .rename_note(Parameters(RenameNoteParams {
                path: "/wiki/sources/a".to_string(),
                new_name: "b".to_string(),
            }))
            .await
            .unwrap();
        assert!(!is_success(&result));
        let text = result_text(&result);
        assert!(text.contains(".kimun/wiki.toml"), "{text}");
        assert!(!text.contains("not found"), "{text}");
    }

    #[tokio::test]
    async fn move_note_on_a_protected_source_names_the_protection() {
        let (handler, _dir) = make_protected_handler().await;
        let result = handler
            .move_note(Parameters(MoveNoteParams {
                path: "/wiki/sources/a".to_string(),
                new_path: "/elsewhere/a".to_string(),
            }))
            .await
            .unwrap();
        assert!(!is_success(&result));
        let text = result_text(&result);
        assert!(text.contains(".kimun/wiki.toml"), "{text}");
        assert!(!text.contains("not found"), "{text}");
    }

    #[tokio::test]
    async fn rename_of_a_page_that_a_source_links_to_names_the_link_reason() {
        let (handler, _dir) = make_protected_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "/wiki/page".to_string(),
                content: "# Page\n\nbody".to_string(),
            }))
            .await
            .unwrap();
        handler
            .vault
            .create_note(
                &VaultPath::note_path_from("/wiki/sources/linker"),
                "# Linker\n\nsee [[page]]",
            )
            .await
            .unwrap();
        let result = handler
            .rename_note(Parameters(RenameNoteParams {
                path: "/wiki/page".to_string(),
                new_name: "renamed".to_string(),
            }))
            .await
            .unwrap();
        assert!(!is_success(&result));
        let text = result_text(&result);
        assert!(text.contains("would rewrite a link"), "{text}");
        assert!(text.contains("linker"), "{text}");
    }

    #[tokio::test]
    async fn journal_with_a_malformed_declaration_is_a_recoverable_error() {
        let (handler, dir) = make_protected_handler().await;
        std::fs::write(
            dir.path().join(".kimun").join("wiki.toml"),
            "not_a_known_key = 1\n",
        )
        .unwrap();
        let result = handler
            .journal(Parameters(JournalParams {
                text: "entry".to_string(),
                date: Some("2026-01-02".to_string()),
            }))
            .await
            .expect("a bad declaration is a tool error, not a protocol error");
        assert!(!is_success(&result));
        assert!(result_text(&result).contains(".kimun/wiki.toml"));
    }

    #[tokio::test]
    async fn rename_note_still_says_not_found_for_a_missing_note() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .rename_note(Parameters(RenameNoteParams {
                path: "ghost".to_string(),
                new_name: "other".to_string(),
            }))
            .await
            .unwrap();
        assert!(!is_success(&result));
        assert!(result_text(&result).contains("Note not found or destination already exists"));
    }

    #[tokio::test]
    async fn rename_note_still_says_destination_exists_for_a_taken_name() {
        let (handler, _dir) = make_handler().await;
        for name in ["one", "two"] {
            handler
                .create_note(Parameters(CreateNoteParams {
                    path: name.to_string(),
                    content: "# N\n\nbody".to_string(),
                }))
                .await
                .unwrap();
        }
        let result = handler
            .rename_note(Parameters(RenameNoteParams {
                path: "one".to_string(),
                new_name: "two".to_string(),
            }))
            .await
            .unwrap();
        assert!(!is_success(&result));
        assert!(result_text(&result).contains("Note not found or destination already exists"));
    }

    // ---- writes go through core's apply, as actor `mcp` ----

    /// A handler over a declared wiki with backups and source protection
    /// both off in the vault's own configuration: the MCP write tools turn
    /// them on for themselves.
    async fn make_unguarded_wiki_handler() -> (KimunHandler, TempDir) {
        let dir = TempDir::new().unwrap();
        let vault = NoteVault::new(crate::test_support::vault_config(crate::test_support::sys(
            dir.path(),
        )))
        .await
        .unwrap();
        vault.validate_and_init().await.unwrap();
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        (KimunHandler::new(vault), dir)
    }

    fn backup_count(dir: &TempDir) -> usize {
        let mut count = 0;
        let mut stack = vec![dir.path().join(".kimun").join("backups")];
        while let Some(d) = stack.pop() {
            let Ok(read) = std::fs::read_dir(&d) else {
                continue;
            };
            for e in read.flatten() {
                if e.path().is_dir() {
                    stack.push(e.path());
                } else {
                    count += 1;
                }
            }
        }
        count
    }

    async fn text_of(handler: &KimunHandler, path: &str) -> String {
        handler
            .vault
            .get_note_text(&VaultPath::note_path_from(path))
            .await
            .unwrap()
    }

    async fn overwrite(handler: &KimunHandler, path: &str, content: &str) -> CallToolResult {
        handler
            .overwrite_note(Parameters(OverwriteNoteParams {
                path: path.to_string(),
                content: content.to_string(),
            }))
            .await
            .expect("a refusal is a tool error, not a protocol error")
    }

    async fn delete(handler: &KimunHandler, path: &str) -> CallToolResult {
        handler
            .delete_note(Parameters(DeleteNoteParams {
                path: path.to_string(),
            }))
            .await
            .expect("a refusal is a tool error, not a protocol error")
    }

    #[tokio::test]
    async fn overwrite_of_a_hand_edited_wiki_page_is_refused() {
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        let page = VaultPath::note_path_from("/wiki/a");
        handler
            .vault
            .create_note(&page, "---\ntype: Topic\n---\n# A\n")
            .await
            .unwrap();
        // An automated write stamps the page with the hash of its body.
        handler
            .vault
            .apply_action(
                &kimun_core::VaultAction::SetProperty {
                    path: page.clone(),
                    key: "status".into(),
                    value: "draft".into(),
                },
                "kimun",
            )
            .await
            .unwrap();
        let edited = format!("{}Added by hand.\n", text_of(&handler, "/wiki/a").await);
        handler.vault.save_note(&page, &edited).await.unwrap();

        let result = overwrite(&handler, "/wiki/a", "---\ntype: Topic\n---\n# A\nNew\n").await;
        assert!(!is_success(&result));
        assert!(
            result_text(&result).contains("edited by hand"),
            "{}",
            result_text(&result)
        );
        assert_eq!(text_of(&handler, "/wiki/a").await, edited);
    }

    #[tokio::test]
    async fn overwrite_that_drops_the_properties_block_is_refused() {
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        let old = "---\nstatus: draft\n---\nBody\n";
        note_with(&handler, "n", old).await;
        let result = overwrite(&handler, "n", "New body\n").await;
        assert!(!is_success(&result));
        assert!(
            result_text(&result).contains("remove its properties"),
            "{}",
            result_text(&result)
        );
        assert_eq!(text_of(&handler, "n").await, old);
    }

    async fn replace(
        handler: &KimunHandler,
        path: &str,
        old: &str,
        new: &str,
        preview: bool,
    ) -> CallToolResult {
        handler
            .replace_in_note(Parameters(ReplaceInNoteParams {
                path: path.to_string(),
                old: old.to_string(),
                new: new.to_string(),
                replace_all: None,
                regex: None,
                preview: Some(preview),
            }))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_page_edited_with_replace_in_note_is_not_hand_edited() {
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        note_with(
            &handler,
            "/wiki/a",
            "---\ntype: Topic\n---\n# A\n\nOld line.\n",
        )
        .await;
        let stamped = text_of(&handler, "/wiki/a").await;
        let result = replace(&handler, "/wiki/a", "Old line.", "New line.", false).await;
        assert!(is_success(&result), "{}", result_text(&result));
        let text = text_of(&handler, "/wiki/a").await;
        assert!(text.contains("New line."), "{text}");
        assert!(text.contains(r#"by: "mcp""#), "{text}");
        assert_ne!(text, stamped.replace("Old line.", "New line."), "restamped");
        handler
            .vault
            .ensure_not_hand_edited(&VaultPath::note_path_from("/wiki/a"))
            .await
            .expect("the tool's own edit is not a hand edit");
        let result = overwrite(
            &handler,
            "/wiki/a",
            "---\ntype: Topic\n---\n# A\n\nAll new.\n",
        )
        .await;
        assert!(is_success(&result), "{}", result_text(&result));
    }

    #[tokio::test]
    async fn replace_in_note_does_not_stamp_a_note_outside_the_wiki_or_a_preview() {
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        note_with(&handler, "/notes/plain", "# Plain\n\nOld line.\n").await;
        let result = replace(&handler, "/notes/plain", "Old line.", "New line.", false).await;
        assert!(is_success(&result), "{}", result_text(&result));
        assert_eq!(
            text_of(&handler, "/notes/plain").await,
            "# Plain\n\nNew line.\n"
        );

        note_with(
            &handler,
            "/wiki/b",
            "---\ntype: Topic\n---\n# B\n\nOld line.\n",
        )
        .await;
        let before = text_of(&handler, "/wiki/b").await;
        let result = replace(&handler, "/wiki/b", "Old line.", "New line.", true).await;
        assert!(is_success(&result), "{}", result_text(&result));
        assert_eq!(text_of(&handler, "/wiki/b").await, before);
    }

    #[tokio::test]
    async fn a_page_changed_outside_the_tools_is_still_refused_after_a_replace() {
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        note_with(
            &handler,
            "/wiki/a",
            "---\ntype: Topic\n---\n# A\n\nOld line.\n",
        )
        .await;
        replace(&handler, "/wiki/a", "Old line.", "New line.", false).await;
        let page = VaultPath::note_path_from("/wiki/a");
        let edited = format!("{}Added by hand.\n", text_of(&handler, "/wiki/a").await);
        handler.vault.save_note(&page, &edited).await.unwrap();
        let result = overwrite(&handler, "/wiki/a", "---\ntype: Topic\n---\n# A\n").await;
        assert!(!is_success(&result));
        assert!(
            result_text(&result).contains("edited by hand"),
            "{}",
            result_text(&result)
        );
        assert_eq!(text_of(&handler, "/wiki/a").await, edited);
    }

    #[tokio::test]
    async fn replace_in_note_does_not_bless_a_hand_edit_made_before_it() {
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        note_with(
            &handler,
            "/wiki/a",
            "---\ntype: Topic\n---\n# A\n\nOld line.\n",
        )
        .await;
        let page = VaultPath::note_path_from("/wiki/a");
        let edited = format!("{}Added by hand.\n", text_of(&handler, "/wiki/a").await);
        handler.vault.save_note(&page, &edited).await.unwrap();

        let result = replace(&handler, "/wiki/a", "Old line.", "New line.", false).await;
        assert!(is_success(&result), "{}", result_text(&result));
        assert!(handler.vault.is_hand_edited(&page).await.unwrap());
        let replaced = text_of(&handler, "/wiki/a").await;
        assert_eq!(
            replaced,
            edited.replace("Old line.", "New line."),
            "no restamp"
        );

        for result in [
            overwrite(&handler, "/wiki/a", "---\ntype: Topic\n---\n# A\n").await,
            delete(&handler, "/wiki/a").await,
        ] {
            assert!(!is_success(&result));
            assert!(
                result_text(&result).contains("edited by hand"),
                "{}",
                result_text(&result)
            );
        }
        assert_eq!(text_of(&handler, "/wiki/a").await, replaced);
    }

    #[tokio::test]
    async fn append_note_does_not_bless_a_hand_edit_made_before_it() {
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        note_with(&handler, "/wiki/a", "---\ntype: Topic\n---\n# A\n").await;
        let page = VaultPath::note_path_from("/wiki/a");
        let edited = format!("{}Added by hand.\n", text_of(&handler, "/wiki/a").await);
        handler.vault.save_note(&page, &edited).await.unwrap();

        let result = handler
            .append_note(Parameters(AppendNoteParams {
                path: "/wiki/a".to_string(),
                content: "Appended.".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "{}", result_text(&result));
        assert!(handler.vault.is_hand_edited(&page).await.unwrap());

        let result = overwrite(&handler, "/wiki/a", "---\ntype: Topic\n---\n# A\n").await;
        assert!(!is_success(&result));
        assert!(
            result_text(&result).contains("edited by hand"),
            "{}",
            result_text(&result)
        );
        assert!(
            text_of(&handler, "/wiki/a")
                .await
                .contains("Added by hand.")
        );
    }

    #[tokio::test]
    async fn replace_in_note_stamps_a_page_with_no_hash() {
        // An older page: `generated` without a hash is never hand-edited.
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        let page = VaultPath::note_path_from("/wiki/old");
        handler
            .vault
            .create_note(
                &page,
                "---\ntype: Topic\ngenerated: { by: x, at: 2026-01-01 }\n---\n# Old\n\nOld line.\n",
            )
            .await
            .unwrap();
        let result = replace(&handler, "/wiki/old", "Old line.", "New line.", false).await;
        assert!(is_success(&result), "{}", result_text(&result));
        let text = text_of(&handler, "/wiki/old").await;
        assert!(text.contains(r#"by: "mcp""#), "{text}");
        assert!(!handler.vault.is_hand_edited(&page).await.unwrap());
    }

    #[tokio::test]
    async fn overwrite_with_whitespace_only_content_is_refused() {
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        note_with(&handler, "n", "keep\n").await;
        let result = overwrite(&handler, "n", "  \n\t\n").await;
        assert!(!is_success(&result));
        assert!(
            result_text(&result).contains("Refusing to overwrite"),
            "{}",
            result_text(&result)
        );
        assert_eq!(text_of(&handler, "n").await, "keep\n");
    }

    #[tokio::test]
    async fn delete_of_a_protected_source_is_refused_and_a_normal_delete_backs_up() {
        let (handler, dir) = make_unguarded_wiki_handler().await;
        note_with(&handler, "/wiki/sources/s", "# S\n\nraw\n").await;
        let result = delete(&handler, "/wiki/sources/s").await;
        assert!(!is_success(&result));
        assert!(
            result_text(&result).contains(".kimun/wiki.toml"),
            "{}",
            result_text(&result)
        );
        assert!(
            handler
                .vault
                .exists(&VaultPath::note_path_from("/wiki/sources/s"))
                .await
        );

        note_with(&handler, "n", "bye\n").await;
        let result = delete(&handler, "n").await;
        assert!(is_success(&result), "{}", result_text(&result));
        assert!(result_text(&result).contains("Note deleted: "));
        assert_eq!(backup_count(&dir), 1);
    }

    #[tokio::test]
    async fn overwrite_and_delete_need_no_hash_even_after_an_outside_edit() {
        let (handler, dir) = make_unguarded_wiki_handler().await;
        note_with(&handler, "n", "as read\n").await;
        handler
            .vault
            .save_note(&VaultPath::note_path_from("n"), "edited since\n")
            .await
            .unwrap();
        let result = overwrite(&handler, "n", "new\n").await;
        assert!(is_success(&result), "{}", result_text(&result));
        assert!(result_text(&result).contains("Note saved: "));
        assert_eq!(text_of(&handler, "n").await, "new\n");
        let result = delete(&handler, "n").await;
        assert!(is_success(&result), "{}", result_text(&result));
        assert_eq!(backup_count(&dir), 2, "the overwrite and the delete");
    }

    #[tokio::test]
    async fn overwrite_and_delete_of_a_missing_note_say_not_found() {
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        for result in [
            overwrite(&handler, "ghost", "text\n").await,
            delete(&handler, "ghost").await,
        ] {
            assert!(!is_success(&result));
            assert!(
                result_text(&result).contains("not found"),
                "{}",
                result_text(&result)
            );
        }
    }

    #[tokio::test]
    async fn create_note_still_saves_a_new_source() {
        // The wiki skill saves pasted text as a source with create_note.
        let (handler, _dir) = make_protected_handler().await;
        let result = handler
            .create_note(Parameters(CreateNoteParams {
                path: "/wiki/sources/pasted".to_string(),
                content: "# Pasted\n\nraw text".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "{}", result_text(&result));
        assert!(result_text(&result).contains("Note created: "));
        assert_eq!(
            text_of(&handler, "/wiki/sources/pasted").await,
            "# Pasted\n\nraw text"
        );
    }

    #[tokio::test]
    async fn a_wiki_page_written_by_mcp_gets_the_generated_stamp() {
        let (handler, _dir) = make_unguarded_wiki_handler().await;
        let result = handler
            .create_note(Parameters(CreateNoteParams {
                path: "/wiki/topic".to_string(),
                content: "---\ntype: Topic\n---\n# Topic\n".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "{}", result_text(&result));
        let text = text_of(&handler, "/wiki/topic").await;
        assert!(text.contains("generated:"), "{text}");
        assert!(text.contains(r#"by: "mcp""#), "{text}");
        // A note outside the wiki gets no stamp.
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "/notes/plain".to_string(),
                content: "# Plain\n".to_string(),
            }))
            .await
            .unwrap();
        assert_eq!(text_of(&handler, "/notes/plain").await, "# Plain\n");
    }

    async fn set_prop(
        handler: &KimunHandler,
        path: &str,
        key: &str,
        value: serde_json::Value,
        kind: Option<&str>,
    ) -> CallToolResult {
        handler
            .set_property(Parameters(SetPropertyParams {
                path: path.to_string(),
                key: key.to_string(),
                value,
                kind: kind.map(str::to_string),
                format: None,
            }))
            .await
            .unwrap()
    }

    async fn properties_json(handler: &KimunHandler, path: &str) -> serde_json::Value {
        let result = handler
            .get_properties(Parameters(GetPropertiesParams {
                path: path.to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "{}", result_text(&result));
        let text = match &result.content[0].raw {
            RawContent::Text(t) => t.text.clone(),
            other => panic!("expected text content, got {other:?}"),
        };
        serde_json::from_str(&text).unwrap()
    }

    #[tokio::test]
    async fn search_tool_descriptions_point_at_each_other() {
        let (handler, _dir) = make_handler().await;
        let tools = handler.tool_router.list_all();
        let desc = |name: &str| -> String {
            tools
                .iter()
                .find(|t| t.name == name)
                .and_then(|t| t.description.as_ref().map(|d| d.to_string()))
                .unwrap_or_else(|| panic!("no tool {name}"))
        };
        assert!(desc("search_notes").contains("queries"));
        // The counts match the in-app search tool and the system prompt.
        use crate::agent::tools::{MAX_QUERIES, SUGGESTED_MIN_QUERIES};
        let counts = format!(
            "{SUGGESTED_MIN_QUERIES} to {MAX_QUERIES} short variants of the question (1 to {MAX_QUERIES} allowed)"
        );
        assert!(
            desc("search_notes").contains(&counts),
            "{}",
            desc("search_notes")
        );
        assert!(desc("write_card").contains("show_note"));
        assert!(desc("show_note").contains("write_card"));
        assert!(!tools.iter().any(|t| t.name == "semantic_search"));
    }

    #[test]
    fn json_values_imply_their_type_and_type_forces_it() {
        use serde_json::json;
        let text = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            property_input(&json!("5"), None),
            Ok(PropertyInput::new(text(&["5"])))
        );
        assert_eq!(
            property_input(&json!(5), None),
            Ok(PropertyInput::new(text(&["5"])).implied(PropertyKind::Number))
        );
        assert_eq!(
            property_input(&json!(true), None),
            Ok(PropertyInput::new(text(&["true"])).implied(PropertyKind::Bool))
        );
        assert_eq!(
            property_input(&json!(["a", 2]), None),
            Ok(PropertyInput::new(text(&["a", "2"])).implied(PropertyKind::List))
        );
        assert_eq!(
            property_input(&json!([]), None),
            Ok(PropertyInput::new(vec![]).implied(PropertyKind::List))
        );
        assert_eq!(
            property_input(&json!(2024), Some("text")),
            Ok(PropertyInput::new(text(&["2024"]))
                .implied(PropertyKind::Number)
                .forced(Some(PropertyKind::Text)))
        );
        assert!(property_input(&json!({"a": 1}), None).is_err());
        assert!(property_input(&json!([["nested"]]), None).is_err());
        assert!(property_input(&json!("x"), Some("float")).is_err());
    }

    #[tokio::test]
    async fn test_property_tools_round_trip() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "garden".to_string(),
                content: "Garden #outdoor".to_string(),
            }))
            .await
            .unwrap();
        for (key, value) in [
            ("status", serde_json::json!("active")),
            ("priority", serde_json::json!(2)),
            ("due", serde_json::json!("2026-05-01")),
            ("tags", serde_json::json!(["garden", "spring"])),
        ] {
            let result = set_prop(&handler, "garden", key, value, None).await;
            assert!(is_success(&result), "{}", result_text(&result));
        }
        assert_eq!(
            properties_json(&handler, "garden").await,
            serde_json::json!({
                "properties": {
                    "status": "active",
                    "priority": 2,
                    "due": "2026-05-01",
                    "tags": ["garden", "spring"],
                },
                "tags": ["garden", "outdoor", "spring"],
            })
        );

        let removed = handler
            .remove_property(Parameters(RemovePropertyParams {
                path: "garden".to_string(),
                key: "Status".to_string(),
            }))
            .await
            .unwrap();
        assert!(result_text(&removed).contains("Removed"));
        let again = handler
            .remove_property(Parameters(RemovePropertyParams {
                path: "garden".to_string(),
                key: "status".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&again) && result_text(&again).contains("No property"));
    }

    #[tokio::test]
    async fn test_set_property_refuses_vault_type_mismatch() {
        let (handler, _dir) = make_handler().await;
        for path in ["a", "b", "c"] {
            handler
                .create_note(Parameters(CreateNoteParams {
                    path: path.to_string(),
                    content: "body".to_string(),
                }))
                .await
                .unwrap();
        }
        set_prop(&handler, "a", "priority", serde_json::json!(1), None).await;
        let refused = set_prop(&handler, "b", "priority", serde_json::json!("high"), None).await;
        assert_eq!(refused.is_error, Some(true));
        assert!(result_text(&refused).contains("holds number values"));
        let typed = set_prop(
            &handler,
            "b",
            "priority",
            serde_json::json!("high"),
            Some("text"),
        )
        .await;
        assert!(is_success(&typed), "{}", result_text(&typed));
        let bad_type = set_prop(&handler, "b", "x", serde_json::json!("1"), Some("float")).await;
        assert_eq!(bad_type.is_error, Some(true));
        // `priority` is tied number/text by now; `rating` is clearly a number.
        set_prop(&handler, "a", "rating", serde_json::json!(4), None).await;
        let json_bool = set_prop(&handler, "c", "rating", serde_json::json!(true), None).await;
        assert_eq!(
            json_bool.is_error,
            Some(true),
            "a JSON value's own type is still checked against the vault"
        );
        assert!(
            result_text(&json_bool).contains("holds number values"),
            "refused for its type, not for a missing note: {}",
            result_text(&json_bool)
        );
        let cleared = set_prop(&handler, "b", "tags", serde_json::json!([]), None).await;
        assert!(is_success(&cleared), "{}", result_text(&cleared));
    }

    #[tokio::test]
    async fn test_get_properties_missing_note_is_tool_error() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .get_properties(Parameters(GetPropertiesParams {
                path: "nope".to_string(),
            }))
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(true));
    }

    fn is_success(result: &CallToolResult) -> bool {
        result.is_error != Some(true)
    }

    fn result_text(result: &CallToolResult) -> String {
        serde_json::to_string(&result.content).unwrap_or_default()
    }

    #[tokio::test]
    async fn test_create_note_succeeds() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .create_note(Parameters(CreateNoteParams {
                path: "test/hello".to_string(),
                content: "# Hello\n\nworld".to_string(),
            }))
            .await
            .unwrap();
        assert!(
            is_success(&result),
            "expected success, got: {:?}",
            result_text(&result)
        );
        assert!(result_text(&result).contains("test/hello"));
    }

    #[tokio::test]
    async fn test_create_note_fails_if_exists() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "test/hello".to_string(),
                content: "first".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .create_note(Parameters(CreateNoteParams {
                path: "test/hello".to_string(),
                content: "second".to_string(),
            }))
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(true));
    }

    #[tokio::test]
    async fn test_overwrite_note_replaces_whole_body() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "n".to_string(),
                content: "old body".to_string(),
            }))
            .await
            .unwrap();

        let result = handler
            .overwrite_note(Parameters(OverwriteNoteParams {
                path: "n".to_string(),
                content: "new body".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "got: {:?}", result_text(&result));

        let shown = handler
            .show_note(Parameters(ShowNoteParams {
                path: "n".to_string(),
            }))
            .await
            .unwrap();
        assert!(result_text(&shown).contains("new body"));
        assert!(!result_text(&shown).contains("old body"));
    }

    #[tokio::test]
    async fn test_replace_in_note_unique_match() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "n".to_string(),
                content: "hello world".to_string(),
            }))
            .await
            .unwrap();

        let result = handler
            .replace_in_note(Parameters(ReplaceInNoteParams {
                path: "n".to_string(),
                old: "world".to_string(),
                new: "there".to_string(),
                replace_all: None,
                regex: None,
                preview: None,
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "got: {:?}", result_text(&result));

        let shown = handler
            .show_note(Parameters(ShowNoteParams {
                path: "n".to_string(),
            }))
            .await
            .unwrap();
        assert!(result_text(&shown).contains("hello there"));
    }

    #[tokio::test]
    async fn test_replace_in_note_non_unique_is_error() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "n".to_string(),
                content: "a a".to_string(),
            }))
            .await
            .unwrap();

        let result = handler
            .replace_in_note(Parameters(ReplaceInNoteParams {
                path: "n".to_string(),
                old: "a".to_string(),
                new: "b".to_string(),
                replace_all: None,
                regex: None,
                preview: None,
            }))
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(true));
    }

    #[tokio::test]
    async fn test_delete_note_removes_it() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "n".to_string(),
                content: "x".to_string(),
            }))
            .await
            .unwrap();

        let result = handler
            .delete_note(Parameters(DeleteNoteParams {
                path: "n".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "got: {:?}", result_text(&result));

        let shown = handler
            .show_note(Parameters(ShowNoteParams {
                path: "n".to_string(),
            }))
            .await
            .unwrap();
        assert_eq!(shown.is_error, Some(true));
    }

    #[tokio::test]
    async fn test_show_note_returns_content() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "show/me".to_string(),
                content: "# Show me\n\nsome content".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .show_note(Parameters(ShowNoteParams {
                path: "show/me".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result));
        assert!(result_text(&result).contains("some content"));
    }

    #[tokio::test]
    async fn test_show_note_not_found_returns_error_result() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .show_note(Parameters(ShowNoteParams {
                path: "missing/note".to_string(),
            }))
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(true));
    }

    #[tokio::test]
    async fn test_append_note_creates_if_absent() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .append_note(Parameters(AppendNoteParams {
                path: "new/note".to_string(),
                content: "appended text".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result));
        let show = handler
            .show_note(Parameters(ShowNoteParams {
                path: "new/note".to_string(),
            }))
            .await
            .unwrap();
        assert!(result_text(&show).contains("appended text"));
    }

    #[tokio::test]
    async fn test_append_note_appends_to_existing() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "exist/note".to_string(),
                content: "original".to_string(),
            }))
            .await
            .unwrap();
        handler
            .append_note(Parameters(AppendNoteParams {
                path: "exist/note".to_string(),
                content: "added".to_string(),
            }))
            .await
            .unwrap();
        let show = handler
            .show_note(Parameters(ShowNoteParams {
                path: "exist/note".to_string(),
            }))
            .await
            .unwrap();
        let text = result_text(&show);
        assert!(text.contains("original"), "missing 'original' in: {}", text);
        assert!(text.contains("added"), "missing 'added' in: {}", text);
        let orig_pos = text.find("original").expect("original not found");
        let added_pos = text.find("added").expect("added not found");
        assert!(orig_pos < added_pos, "original should appear before added");
    }

    #[tokio::test]
    async fn test_search_notes_finds_match() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "alpha/one".to_string(),
                content: "# Alpha\n\ncontains unique_keyword_xyz".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .search_notes(Parameters(SearchNotesParams {
                query: Some("unique_keyword_xyz".to_string()),
                ..Default::default()
            }))
            .await
            .unwrap();
        assert!(
            is_success(&result),
            "expected success: {}",
            result_text(&result)
        );
        assert!(
            result_text(&result).contains("alpha/one"),
            "search result did not include 'alpha/one': {}",
            result_text(&result)
        );
    }

    async fn note_with(handler: &KimunHandler, path: &str, content: &str) {
        handler
            .create_note(Parameters(CreateNoteParams {
                path: path.to_string(),
                content: content.to_string(),
            }))
            .await
            .unwrap();
    }

    fn sample_card_json() -> serde_json::Value {
        serde_json::json!({
            "summary": "How the service lost messages under load.",
            "keywords": ["backpressure", "queue"],
            "questions": ["Why were messages lost?"],
            "entities": [{"name": "Kafka", "type": "technology"}],
            "note_type": "reference",
            "dates": [],
            "language": "en"
        })
    }

    async fn source_hash_of_note(handler: &KimunHandler, path: &str) -> String {
        let shown = handler
            .show_note(Parameters(ShowNoteParams {
                path: path.to_string(),
            }))
            .await
            .unwrap();
        plain_text(&shown)
            .lines()
            .next()
            .unwrap()
            .strip_prefix("source_hash: ")
            .unwrap()
            .to_string()
    }

    #[tokio::test]
    async fn mcp_matched_by_uses_query_labels() {
        let (handler, _dir) = make_handler().await;
        note_with(&handler, "a/one", "# One\n\nthe zebrafish swims upstream").await;
        note_with(&handler, "a/two", "# Two\n\nnothing relevant here").await;
        let result = handler
            .search_notes(Parameters(SearchNotesParams {
                queries: Some(vec!["zebrafish".to_string(), "upstream".to_string()]),
                ..Default::default()
            }))
            .await
            .unwrap();
        let text = plain_text(&result);
        assert!(is_success(&result), "{text}");
        assert!(text.contains("a/one"), "{text}");
        assert!(!text.contains("a/two"), "{text}");
        assert!(text.contains("  matched_by: q1, q2"), "{text}");
    }

    #[tokio::test]
    async fn search_notes_with_queries_shows_the_card_summary() {
        let (handler, _dir) = make_handler().await;
        note_with(&handler, "a/one", "# One\n\nthe zebrafish swims upstream").await;
        let hash = source_hash_of_note(&handler, "a/one").await;
        let saved = handler
            .write_card(Parameters(WriteCardParams {
                path: "a/one".to_string(),
                source_hash: hash,
                card: sample_card_json(),
            }))
            .await
            .unwrap();
        assert!(is_success(&saved), "{}", plain_text(&saved));
        let result = handler
            .search_notes(Parameters(SearchNotesParams {
                queries: Some(vec!["zebrafish".to_string()]),
                ..Default::default()
            }))
            .await
            .unwrap();
        let text = plain_text(&result);
        assert!(
            text.contains("  card: How the service lost messages under load."),
            "{text}"
        );
        assert!(!text.contains("snippet:"), "{text}");
    }

    #[tokio::test]
    async fn search_notes_hides_a_stale_card() {
        let (handler, _dir) = make_handler().await;
        note_with(&handler, "a/one", "# One\n\nthe zebrafish swims upstream").await;
        let hash = source_hash_of_note(&handler, "a/one").await;
        let saved = handler
            .write_card(Parameters(WriteCardParams {
                path: "a/one".to_string(),
                source_hash: hash,
                card: sample_card_json(),
            }))
            .await
            .unwrap();
        assert!(is_success(&saved), "{}", plain_text(&saved));
        handler
            .vault
            .save_note(
                &VaultPath::note_path_from("a/one"),
                "# One\n\nthe zebrafish swims upstream, edited",
            )
            .await
            .unwrap();
        let result = handler
            .search_notes(Parameters(SearchNotesParams {
                queries: Some(vec!["zebrafish".to_string()]),
                ..Default::default()
            }))
            .await
            .unwrap();
        let text = plain_text(&result);
        assert!(
            !text.contains("card: How the service lost messages under load."),
            "{text}"
        );
    }

    #[tokio::test]
    async fn search_notes_with_queries_shows_a_wiki_page_description() {
        let (handler, dir) = make_handler().await;
        handler
            .vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        // The index learns the wiki layout when the vault opens.
        drop(handler);
        let vault = NoteVault::new(crate::test_support::vault_config(crate::test_support::sys(
            dir.path(),
        )))
        .await
        .unwrap();
        let handler = KimunHandler::new(vault);
        // A wiki page has no card file: its card is the `description` property.
        note_with(
            &handler,
            "wiki/zebrafish",
            "---\ndescription: How zebrafish  swim\n  upstream.\n---\n# Zebrafish\n\nthe zebrafish swims upstream",
        )
        .await;
        let result = handler
            .search_notes(Parameters(SearchNotesParams {
                queries: Some(vec!["zebrafish".to_string()]),
                ..Default::default()
            }))
            .await
            .unwrap();
        let text = plain_text(&result);
        assert!(
            text.contains("  card: How zebrafish swim upstream."),
            "{text}"
        );
        // The page's own hit shows its card, not a snippet. The generated
        // index note lists the page too and keeps its snippet.
        let page_hit = text
            .split("\n/")
            .find(|hit| hit.trim_start_matches('/').starts_with("wiki/zebrafish"))
            .unwrap();
        assert!(!page_hit.contains("snippet:"), "{text}");
    }

    #[tokio::test]
    async fn search_notes_with_queries_shows_no_card_for_a_plain_description() {
        let (handler, _dir) = make_handler().await;
        // Only a wiki page's `description` is a card. A plain note's is not.
        note_with(
            &handler,
            "zebrafish",
            "---\ndescription: How zebrafish swim upstream.\n---\n# Zebrafish\n\nthe zebrafish swims upstream",
        )
        .await;
        let result = handler
            .search_notes(Parameters(SearchNotesParams {
                queries: Some(vec!["zebrafish".to_string()]),
                ..Default::default()
            }))
            .await
            .unwrap();
        let text = plain_text(&result);
        assert!(!text.contains("card:"), "{text}");
    }

    #[tokio::test]
    async fn search_notes_rejects_query_and_queries_together() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .search_notes(Parameters(SearchNotesParams {
                query: Some("alpha".to_string()),
                queries: Some(vec!["beta".to_string()]),
                ..Default::default()
            }))
            .await
            .unwrap();
        assert!(!is_success(&result));
        assert!(plain_text(&result).contains("either query or queries"));
    }

    #[tokio::test]
    async fn search_notes_rejects_too_many_queries() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .search_notes(Parameters(SearchNotesParams {
                queries: Some((0..11).map(|i| format!("word{i}")).collect()),
                ..Default::default()
            }))
            .await
            .unwrap();
        assert!(!is_success(&result));
        assert!(plain_text(&result).contains("1 to 10"));
    }

    #[tokio::test]
    async fn write_card_tool_refuses_stale_hash() {
        let (handler, _dir) = make_handler().await;
        note_with(&handler, "a/one", "# One\n\nthe zebrafish swims upstream").await;
        let result = handler
            .write_card(Parameters(WriteCardParams {
                path: "a/one".to_string(),
                source_hash: "0000000000000000".to_string(),
                card: sample_card_json(),
            }))
            .await
            .unwrap();
        assert!(!is_success(&result));
        assert_eq!(
            plain_text(&result),
            "The note changed since you read it; read it again and retry."
        );
    }

    #[tokio::test]
    async fn write_card_tool_reports_switch_off() {
        let (handler, dir) = make_handler().await;
        note_with(&handler, "a/one", "# One\n\nthe zebrafish swims upstream").await;
        let hash = source_hash_of_note(&handler, "a/one").await;
        std::fs::create_dir_all(dir.path().join(".kimun")).unwrap();
        std::fs::write(
            dir.path().join(".kimun").join("retrieval.toml"),
            "write_cards = false\n",
        )
        .unwrap();
        let result = handler
            .write_card(Parameters(WriteCardParams {
                path: "a/one".to_string(),
                source_hash: hash,
                card: sample_card_json(),
            }))
            .await
            .unwrap();
        assert!(!is_success(&result));
        assert_eq!(
            plain_text(&result),
            "Card writing is turned off in .kimun/retrieval.toml."
        );
    }

    #[tokio::test]
    async fn write_card_tool_reports_bad_card_and_missing_note() {
        let (handler, _dir) = make_handler().await;
        note_with(&handler, "a/one", "# One\n\nthe zebrafish swims upstream").await;
        let hash = source_hash_of_note(&handler, "a/one").await;
        let bad = handler
            .write_card(Parameters(WriteCardParams {
                path: "a/one".to_string(),
                source_hash: hash.clone(),
                card: serde_json::json!({"summary": "x"}),
            }))
            .await
            .unwrap();
        assert!(!is_success(&bad));
        assert!(plain_text(&bad).contains("does not match the schema"));
        let missing = handler
            .write_card(Parameters(WriteCardParams {
                path: "a/none".to_string(),
                source_hash: hash,
                card: sample_card_json(),
            }))
            .await
            .unwrap();
        assert!(!is_success(&missing));
        assert_eq!(plain_text(&missing), "No such note.");
    }

    #[tokio::test]
    async fn show_note_prints_source_hash() {
        let (handler, _dir) = make_handler().await;
        note_with(&handler, "a/one", "# One\n\nbody text").await;
        let shown = handler
            .show_note(Parameters(ShowNoteParams {
                path: "a/one".to_string(),
            }))
            .await
            .unwrap();
        let text = plain_text(&shown);
        let first = text.lines().next().unwrap();
        let hash = first.strip_prefix("source_hash: ").expect(first);
        assert_eq!(hash.len(), 16);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(text.contains("body text"));
    }

    #[tokio::test]
    async fn test_search_notes_returns_empty_for_no_match() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .search_notes(Parameters(SearchNotesParams {
                query: Some("nonexistent_zzz_123".to_string()),
                ..Default::default()
            }))
            .await
            .unwrap();
        assert!(is_success(&result));
    }

    async fn make_dated_handler() -> (KimunHandler, TempDir) {
        let (handler, dir) = make_handler().await;
        for (path, content) in [
            ("journal/2026-11-10", "# Ten\n\nfirst day"),
            ("journal/2026-11-20", "# Twenty\n\nsecond day #tagged"),
            ("journal/2026-12-01", "# December\n\nthird day"),
        ] {
            handler
                .create_note(Parameters(CreateNoteParams {
                    path: path.to_string(),
                    content: content.to_string(),
                }))
                .await
                .unwrap();
        }
        (handler, dir)
    }

    async fn search(handler: &KimunHandler, p: SearchNotesParams) -> CallToolResult {
        handler.search_notes(Parameters(p)).await.unwrap()
    }

    fn range(from: Option<&str>, to: Option<&str>, key: Option<&str>) -> SearchNotesParams {
        SearchNotesParams {
            from: from.map(str::to_string),
            to: to.map(str::to_string),
            date_key: key.map(str::to_string),
            ..Default::default()
        }
    }

    fn plain_text(result: &CallToolResult) -> String {
        match &result.content[0].raw {
            RawContent::Text(t) => t.text.clone(),
            other => panic!("expected text content, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn search_with_range_and_no_query_lists_newest_first() {
        let (handler, _dir) = make_dated_handler().await;
        let result = search(
            &handler,
            range(Some("2026-11-01"), Some("2026-12-31"), Some("journal")),
        )
        .await;
        assert!(is_success(&result), "{}", result_text(&result));
        let text = plain_text(&result);
        let dec = text.find("2026-12-01.md —").expect(&text);
        let twenty = text.find("2026-11-20.md —").expect(&text);
        let ten = text.find("2026-11-10.md —").expect(&text);
        assert!(dec < twenty && twenty < ten, "{text}");
        assert!(text.contains("  dates: journal 2026-11-20"), "{text}");
        assert!(text.contains("  snippet: second day"), "{text}");
    }

    #[tokio::test]
    async fn search_from_alone_and_to_alone_fill_the_open_end() {
        let (handler, _dir) = make_dated_handler().await;
        let from =
            plain_text(&search(&handler, range(Some("2026-11-20"), None, Some("journal"))).await);
        assert!(
            from.contains("2026-12-01.md —") && from.contains("2026-11-20.md —"),
            "{from}"
        );
        assert!(!from.contains("2026-11-10.md —"), "{from}");
        let to =
            plain_text(&search(&handler, range(None, Some("2026-11-20"), Some("journal"))).await);
        assert!(
            to.contains("2026-11-10.md —") && to.contains("2026-11-20.md —"),
            "{to}"
        );
        assert!(!to.contains("2026-12-01.md —"), "{to}");
    }

    #[tokio::test]
    async fn search_accepts_property_journal_form() {
        let (handler, _dir) = make_dated_handler().await;
        // No property named journal exists, so the prefix picked the property
        // source and the call fails with the keys of the vault.
        let result = search(
            &handler,
            range(Some("2026-11-01"), None, Some("property:journal")),
        )
        .await;
        assert_eq!(result.is_error, Some(true));
        let text = plain_text(&result);
        assert!(text.contains("Unknown date property 'journal'"), "{text}");
        assert!(
            text.contains("Date sources in this vault: journal"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn search_property_key_with_from_alone_lists_the_later_notes() {
        let (handler, _dir) = make_dated_handler().await;
        for (path, due) in [("early", "2026-11-05"), ("late", "2026-11-25")] {
            handler
                .create_note(Parameters(CreateNoteParams {
                    path: path.to_string(),
                    content: format!("---\ndue: {due}\n---\n# {path}\n\nbody"),
                }))
                .await
                .unwrap();
        }
        let result = search(&handler, range(Some("2026-11-11"), None, Some("due"))).await;
        assert!(is_success(&result), "{}", plain_text(&result));
        let text = plain_text(&result);
        assert!(text.contains("/late.md — "), "{text}");
        assert!(!text.contains("/early.md — "), "{text}");
    }

    #[tokio::test]
    async fn search_lists_the_other_hits_when_an_indexed_file_was_deleted() {
        let (handler, dir) = make_dated_handler().await;
        std::fs::remove_file(dir.path().join("journal").join("2026-11-20.md")).unwrap();
        let result = search(
            &handler,
            SearchNotesParams {
                query: Some("day".into()),
                ..Default::default()
            },
        )
        .await;
        assert!(is_success(&result), "{}", plain_text(&result));
        let text = plain_text(&result);
        assert!(text.contains("/journal/2026-11-10.md — Ten"), "{text}");
        assert!(text.contains("/journal/2026-12-01.md — December"), "{text}");
        // The stale entry is a bare `path — title` line.
        let lines: Vec<&str> = text.lines().collect();
        let at = lines
            .iter()
            .position(|l| l.starts_with("/journal/2026-11-20.md — "))
            .expect(&text);
        assert_eq!(lines[at], "/journal/2026-11-20.md — Twenty");
        assert!(
            lines.get(at + 1).is_none_or(|l| !l.starts_with("  ")),
            "{text}"
        );
    }

    #[tokio::test]
    async fn search_range_without_date_key_errors_listing_keys() {
        let (handler, _dir) = make_dated_handler().await;
        let result = search(&handler, range(Some("2026-11-01"), None, None)).await;
        assert_eq!(result.is_error, Some(true));
        let text = plain_text(&result);
        assert!(text.contains("date_key"), "{text}");
        assert!(text.contains("journal"), "{text}");
    }

    #[tokio::test]
    async fn search_with_neither_query_nor_range_errors() {
        let (handler, _dir) = make_dated_handler().await;
        let result = search(&handler, SearchNotesParams::default()).await;
        assert_eq!(result.is_error, Some(true));
        let blank = search(
            &handler,
            SearchNotesParams {
                query: Some("  ".into()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(blank.is_error, Some(true));
    }

    #[tokio::test]
    async fn search_invalid_date_names_the_format() {
        let (handler, _dir) = make_dated_handler().await;
        let result = search(&handler, range(Some("11/20/2026"), None, Some("journal"))).await;
        assert_eq!(result.is_error, Some(true));
        assert!(plain_text(&result).contains("YYYY-MM-DD"));
    }

    #[tokio::test]
    async fn search_from_after_to_gives_the_core_error() {
        let (handler, _dir) = make_dated_handler().await;
        let result = search(
            &handler,
            range(Some("2026-12-01"), Some("2026-11-01"), Some("journal")),
        )
        .await;
        assert_eq!(result.is_error, Some(true));
        assert!(plain_text(&result).contains("is after"));
    }

    #[tokio::test]
    async fn search_caps_hits_at_limit() {
        let (handler, _dir) = make_dated_handler().await;
        let mut p = range(Some("2026-01-01"), None, Some("journal"));
        p.limit = Some(2);
        let text = plain_text(&search(&handler, p).await);
        assert_eq!(text.matches(".md — ").count(), 2, "{text}");
        assert!(text.ends_with("(showing 2 of 3 results)"), "{text}");
    }

    #[tokio::test]
    async fn search_query_hit_has_first_line_path_dash_title() {
        let (handler, _dir) = make_dated_handler().await;
        let text = plain_text(
            &search(
                &handler,
                SearchNotesParams {
                    query: Some("second".into()),
                    ..Default::default()
                },
            )
            .await,
        );
        assert!(
            text.starts_with("/journal/2026-11-20.md — Twenty"),
            "{text}"
        );
        assert!(text.contains("  tags: tagged"), "{text}");
    }

    #[tokio::test]
    async fn test_list_notes_returns_all() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "folder/a".to_string(),
                content: "note a".to_string(),
            }))
            .await
            .unwrap();
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "folder/b".to_string(),
                content: "note b".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .list_notes(Parameters(ListNotesParams { path: None }))
            .await
            .unwrap();
        assert!(is_success(&result));
        let text = result_text(&result);
        assert!(text.contains("folder/a"), "missing 'folder/a': {}", text);
        assert!(text.contains("folder/b"), "missing 'folder/b': {}", text);
    }

    #[tokio::test]
    async fn test_journal_appends_to_today() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .journal(Parameters(JournalParams {
                text: "Today's thought".to_string(),
                date: None,
            }))
            .await
            .unwrap();
        assert!(
            is_success(&result),
            "expected success: {}",
            result_text(&result)
        );
        assert!(
            result_text(&result).contains("saved"),
            "expected 'saved' in result: {}",
            result_text(&result)
        );
    }

    #[tokio::test]
    async fn test_journal_with_explicit_date() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .journal(Parameters(JournalParams {
                text: "Entry for specific date".to_string(),
                date: Some("2026-01-15".to_string()),
            }))
            .await
            .unwrap();
        assert!(
            is_success(&result),
            "expected success: {}",
            result_text(&result)
        );
    }

    #[tokio::test]
    async fn test_journal_invalid_date_returns_error() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .journal(Parameters(JournalParams {
                text: "bad date".to_string(),
                date: Some("not-a-date".to_string()),
            }))
            .await
            .unwrap();
        assert_eq!(
            result.is_error,
            Some(true),
            "expected error for invalid date"
        );
    }

    #[tokio::test]
    async fn test_get_backlinks_empty_for_no_links() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "standalone".to_string(),
                content: "# Standalone\n\nNo links here.".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .get_backlinks(Parameters(BacklinksParams {
                path: "standalone".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result));
    }

    #[tokio::test]
    async fn test_get_backlinks_finds_linking_note() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "target".to_string(),
                content: "# Target".to_string(),
            }))
            .await
            .unwrap();
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "source".to_string(),
                content: "links to [[target]]".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .get_backlinks(Parameters(BacklinksParams {
                path: "target".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result));
        assert!(
            result_text(&result).contains("source"),
            "expected 'source' in backlinks: {}",
            result_text(&result)
        );
    }

    #[tokio::test]
    async fn test_get_chunks_returns_sections() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "chunked".to_string(),
                content: "# Title\n\n## Section One\n\nparagraph\n\n## Section Two\n\nmore"
                    .to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .get_chunks(Parameters(ChunksParams {
                path: "chunked".to_string(),
                section: None,
            }))
            .await
            .unwrap();
        assert!(is_success(&result));
        assert!(
            result_text(&result).contains("Section"),
            "expected section in chunks: {}",
            result_text(&result)
        );
    }

    #[tokio::test]
    async fn test_get_chunks_missing_note_returns_gracefully() {
        let (handler, _dir) = make_handler().await;
        // get_note_chunks on a missing note may return empty map or an error —
        // either way it should not panic.
        let result = handler
            .get_chunks(Parameters(ChunksParams {
                path: "missing/note".to_string(),
                section: None,
            }))
            .await;
        // Just verify it returned something without panicking
        let _ = result;
    }

    /// A note with nested headings, for the `section` tests.
    const SECTIONED: &str = "# Title\n\n## Alpha\n\ntext of alpha\n\n### Alpha child\n\ntext of the child\n\n## Beta\n\ntext of beta";

    async fn chunks_of(
        handler: &KimunHandler,
        path: &str,
        section: Option<&str>,
    ) -> CallToolResult {
        handler
            .get_chunks(Parameters(ChunksParams {
                path: path.to_string(),
                section: section.map(str::to_string),
            }))
            .await
            .unwrap()
    }

    async fn sectioned_handler() -> (KimunHandler, tempfile::TempDir) {
        let (handler, dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "sectioned".to_string(),
                content: SECTIONED.to_string(),
            }))
            .await
            .unwrap();
        (handler, dir)
    }

    #[tokio::test]
    async fn get_chunks_with_a_section_returns_only_that_section_and_its_children() {
        let (handler, _dir) = sectioned_handler().await;
        let result = chunks_of(&handler, "sectioned", Some("Alpha")).await;
        assert!(is_success(&result));
        let text = plain_text(&result);
        assert!(text.contains("text of alpha"), "{text}");
        assert!(text.contains("text of the child"), "{text}");
        assert!(!text.contains("text of beta"), "{text}");
    }

    #[tokio::test]
    async fn get_chunks_section_of_the_title_takes_every_subsection() {
        let (handler, _dir) = sectioned_handler().await;
        let text = plain_text(&chunks_of(&handler, "sectioned", Some("Title")).await);
        assert!(text.contains("text of alpha"), "{text}");
        assert!(text.contains("text of beta"), "{text}");
        // The agent prints heading paths with `›`. Both tools take them.
        let text = plain_text(&chunks_of(&handler, "sectioned", Some("Title \u{203a} Beta")).await);
        assert!(text.contains("text of beta"), "{text}");
        assert!(!text.contains("text of alpha"), "{text}");
    }

    #[tokio::test]
    async fn get_chunks_section_matches_a_child_heading_alone() {
        let (handler, _dir) = sectioned_handler().await;
        let text = plain_text(&chunks_of(&handler, "sectioned", Some("Alpha child")).await);
        assert!(text.contains("text of the child"), "{text}");
        assert!(!text.contains("text of alpha"), "{text}");
    }

    #[tokio::test]
    async fn get_chunks_section_ignores_case_and_surrounding_spaces() {
        let (handler, _dir) = sectioned_handler().await;
        let text = plain_text(&chunks_of(&handler, "sectioned", Some("  bETa ")).await);
        assert!(text.contains("text of beta"), "{text}");
        assert!(!text.contains("text of alpha"), "{text}");
    }

    #[tokio::test]
    async fn get_chunks_section_accepts_a_heading_path_from_the_listing() {
        let (handler, _dir) = sectioned_handler().await;
        let listing = plain_text(&chunks_of(&handler, "sectioned", Some("")).await);
        assert!(listing.contains("Title > Alpha > Alpha child"), "{listing}");
        let text = plain_text(
            &chunks_of(&handler, "sectioned", Some("Title > Alpha > Alpha child")).await,
        );
        assert!(text.contains("text of the child"), "{text}");
        assert!(!text.contains("text of alpha"), "{text}");
        let text = plain_text(&chunks_of(&handler, "sectioned", Some(" title>ALPHA ")).await);
        assert!(text.contains("text of alpha"), "{text}");
        assert!(text.contains("text of the child"), "{text}");
        assert!(!text.contains("text of beta"), "{text}");
    }

    #[tokio::test]
    async fn get_chunks_with_an_unknown_section_path_is_an_error() {
        let (handler, _dir) = sectioned_handler().await;
        for name in [
            "Title > Gamma",
            "Alpha > Alpha child",
            "Title > Alpha > Beta",
        ] {
            let result = chunks_of(&handler, "sectioned", Some(name)).await;
            assert_eq!(result.is_error, Some(true), "{name}");
            let text = plain_text(&result);
            assert!(text.contains("No section named"), "{text}");
        }
    }

    #[tokio::test]
    async fn get_chunks_with_an_unknown_section_is_an_error_that_lists_the_headings() {
        let (handler, _dir) = sectioned_handler().await;
        let result = chunks_of(&handler, "sectioned", Some("Gamma")).await;
        assert_eq!(result.is_error, Some(true));
        let text = plain_text(&result);
        assert!(text.contains("No section named \"Gamma\""), "{text}");
        for heading in ["Title", "Alpha", "Alpha child", "Beta"] {
            assert!(text.contains(heading), "{heading} missing: {text}");
        }
    }

    #[tokio::test]
    async fn get_chunks_with_an_empty_section_lists_the_headings_without_the_text() {
        let (handler, _dir) = sectioned_handler().await;
        let result = chunks_of(&handler, "sectioned", Some("")).await;
        assert!(is_success(&result));
        let text = plain_text(&result);
        assert!(text.contains("Title > Alpha > Alpha child"), "{text}");
        assert!(text.contains("Title > Beta"), "{text}");
        assert!(!text.contains("text of"), "no body text: {text}");
    }

    #[tokio::test]
    async fn get_chunks_without_a_section_still_returns_every_chunk() {
        let (handler, _dir) = sectioned_handler().await;
        let text = plain_text(&chunks_of(&handler, "sectioned", None).await);
        for body in ["text of alpha", "text of the child", "text of beta"] {
            assert!(text.contains(body), "{body} missing: {text}");
        }
    }

    // ---- Resource tests ----
    //
    // `list_resources` and `read_resource` require a `RequestContext<RoleServer>`,
    // which in turn requires a `Peer<R>` constructed via `Peer::new` — a
    // `pub(crate)` function not accessible outside rmcp.  There is no public
    // test constructor or `Default` impl, so these tests are marked `#[ignore]`
    // until rmcp exposes a test helper.  The implementations themselves are
    // correct and covered by the integration smoke test.

    #[tokio::test]
    #[ignore = "RequestContext<RoleServer> cannot be constructed outside rmcp (Peer::new is pub(crate))"]
    async fn test_list_resources_returns_notes() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "res/alpha".to_string(),
                content: "# Alpha Note".to_string(),
            }))
            .await
            .unwrap();
        // Cannot call handler.list_resources(None, ctx) — ctx requires Peer which
        // is not constructable from outside rmcp.
        // The assertion below would be:
        //   assert!(result.resources.iter().any(|r| r.uri.contains("res/alpha")));
        unreachable!("test is ignored");
    }

    #[tokio::test]
    #[ignore = "RequestContext<RoleServer> cannot be constructed outside rmcp (Peer::new is pub(crate))"]
    async fn test_read_resource_returns_content() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "res/beta".to_string(),
                content: "# Beta\n\nbeta content".to_string(),
            }))
            .await
            .unwrap();
        // Would call: handler.read_resource(ReadResourceRequestParams::new("note://res/beta.md"), ctx)
        // and assert content_json.contains("beta content")
        unreachable!("test is ignored");
    }

    #[tokio::test]
    #[ignore = "RequestContext<RoleServer> cannot be constructed outside rmcp (Peer::new is pub(crate))"]
    async fn test_read_resource_not_found_returns_error() {
        let (handler, _dir) = make_handler().await;
        // Would call: handler.read_resource(ReadResourceRequestParams::new("note://missing/note.md"), ctx)
        // and assert result.is_err()
        let _ = &handler;
        unreachable!("test is ignored");
    }

    #[tokio::test]
    #[ignore = "RequestContext<RoleServer> cannot be constructed outside rmcp (Peer::new is pub(crate))"]
    async fn test_read_resource_invalid_scheme_returns_error() {
        let (handler, _dir) = make_handler().await;
        // Would call: handler.read_resource(ReadResourceRequestParams::new("file:///etc/passwd"), ctx)
        // and assert result.is_err()
        let _ = &handler;
        unreachable!("test is ignored");
    }

    #[tokio::test]
    async fn test_get_outlinks_returns_linked_notes() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "source".to_string(),
                content: "# Source\n\nSee [[target]] for more.".to_string(),
            }))
            .await
            .unwrap();
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "target".to_string(),
                content: "# Target\n\nContent here.".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .get_outlinks(Parameters(OutlinksParams {
                path: "source".to_string(),
            }))
            .await
            .unwrap();
        assert!(
            is_success(&result),
            "expected success: {}",
            result_text(&result)
        );
        assert!(
            result_text(&result).contains("target"),
            "expected 'target' in outlinks: {}",
            result_text(&result)
        );
    }

    /// Each outlink is resolved by its form: a name finds its note in any
    /// folder (with its title), a shared name lists every candidate, a
    /// markdown path is exact (a missing one is listed by its path).
    #[tokio::test]
    async fn test_get_outlinks_resolves_each_link_by_its_form() {
        let (handler, _dir) = make_handler().await;
        for (path, content) in [
            ("work/target", "# Work Target\n\nbody"),
            ("dup", "# Dup Root"),
            ("work/dup", "# Dup Work"),
            (
                "journal/source",
                "[[target]] [[dup]] [x](dup.md) [y](../work/dup.md)",
            ),
        ] {
            handler
                .create_note(Parameters(CreateNoteParams {
                    path: path.to_string(),
                    content: content.to_string(),
                }))
                .await
                .unwrap();
        }
        let result = handler
            .get_outlinks(Parameters(OutlinksParams {
                path: "journal/source".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "{}", result_text(&result));
        let text = match &result.content[0].raw {
            RawContent::Text(t) => t.text.clone(),
            other => panic!("expected text content, got {other:?}"),
        };
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        lines.sort();
        assert_eq!(
            lines,
            [
                "/dup.md — Dup Root",
                "/journal/dup.md — dup",
                "/work/dup.md — Dup Work",
                "/work/target.md — Work Target",
            ]
        );
    }

    #[tokio::test]
    async fn test_get_outlinks_no_links_returns_empty_message() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "no-links".to_string(),
                content: "# No Links\n\nJust text, no wikilinks.".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .get_outlinks(Parameters(OutlinksParams {
                path: "no-links".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result));
        assert!(
            result_text(&result).contains("No outlinks found"),
            "expected empty message: {}",
            result_text(&result)
        );
    }

    #[tokio::test]
    async fn test_get_outlinks_note_not_found_returns_error() {
        let (handler, _dir) = make_handler().await;
        let result = handler
            .get_outlinks(Parameters(OutlinksParams {
                path: "missing/note".to_string(),
            }))
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(true));
    }

    #[tokio::test]
    async fn test_rename_note_succeeds() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "old-name".to_string(),
                content: "# Old\n\nunique_rename_content_xyz".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .rename_note(Parameters(RenameNoteParams {
                path: "old-name".to_string(),
                new_name: "new-name".to_string(),
            }))
            .await
            .unwrap();
        assert!(
            is_success(&result),
            "expected success: {}",
            result_text(&result)
        );
        let show = handler
            .show_note(Parameters(ShowNoteParams {
                path: "new-name".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&show), "new path should be readable");
        assert!(result_text(&show).contains("unique_rename_content_xyz"));
        let old = handler
            .show_note(Parameters(ShowNoteParams {
                path: "old-name".to_string(),
            }))
            .await
            .unwrap();
        assert_eq!(old.is_error, Some(true), "old path should be gone");
    }

    #[tokio::test]
    async fn test_rename_note_rejects_slash_in_name() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "some/note".to_string(),
                content: "content".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .rename_note(Parameters(RenameNoteParams {
                path: "some/note".to_string(),
                new_name: "other/dir".to_string(),
            }))
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(true));
        assert!(
            result_text(&result).contains("move_note"),
            "hint should mention move_note: {}",
            result_text(&result)
        );
    }

    #[tokio::test]
    async fn test_rename_note_updates_backlinks() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "target".to_string(),
                content: "# Target".to_string(),
            }))
            .await
            .unwrap();
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "linker".to_string(),
                content: "see [[target]] for details".to_string(),
            }))
            .await
            .unwrap();
        handler
            .rename_note(Parameters(RenameNoteParams {
                path: "target".to_string(),
                new_name: "renamed-target".to_string(),
            }))
            .await
            .unwrap();
        let show = handler
            .show_note(Parameters(ShowNoteParams {
                path: "linker".to_string(),
            }))
            .await
            .unwrap();
        assert!(
            result_text(&show).contains("renamed-target"),
            "backlink should be updated: {}",
            result_text(&show)
        );
    }

    #[tokio::test]
    async fn test_move_note_succeeds() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "original".to_string(),
                content: "# Original\n\nunique_move_content_xyz".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .move_note(Parameters(MoveNoteParams {
                path: "original".to_string(),
                new_path: "folder/moved".to_string(),
            }))
            .await
            .unwrap();
        assert!(
            is_success(&result),
            "expected success: {}",
            result_text(&result)
        );
        let show = handler
            .show_note(Parameters(ShowNoteParams {
                path: "folder/moved".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&show));
        assert!(result_text(&show).contains("unique_move_content_xyz"));
        let old = handler
            .show_note(Parameters(ShowNoteParams {
                path: "original".to_string(),
            }))
            .await
            .unwrap();
        assert_eq!(old.is_error, Some(true), "old path should be gone");
    }

    #[tokio::test]
    async fn test_move_note_fails_if_destination_exists() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "src".to_string(),
                content: "source".to_string(),
            }))
            .await
            .unwrap();
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "dst".to_string(),
                content: "destination".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .move_note(Parameters(MoveNoteParams {
                path: "src".to_string(),
                new_path: "dst".to_string(),
            }))
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(true));
    }

    #[tokio::test]
    async fn test_list_notes_filters_by_prefix() {
        let (handler, _dir) = make_handler().await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "projects/foo".to_string(),
                content: "foo".to_string(),
            }))
            .await
            .unwrap();
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "journal/2026-01-01".to_string(),
                content: "journal".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .list_notes(Parameters(ListNotesParams {
                path: Some("projects".to_string()),
            }))
            .await
            .unwrap();
        assert!(is_success(&result));
        let text = result_text(&result);
        assert!(
            text.contains("projects/foo"),
            "missing projects/foo: {}",
            text
        );
        assert!(
            !text.contains("journal/2026"),
            "should not include journal: {}",
            text
        );
    }

    // ---- wiki tools ----

    /// A handler over a vault with the test fetch policy. `declared` runs
    /// wiki_init first. `protected` turns source protection on.
    async fn wiki_handler(declared: bool, protected: bool) -> (KimunHandler, TempDir) {
        let dir = TempDir::new().unwrap();
        let vault = NoteVault::new(VaultConfig {
            origin: if protected {
                kimun_core::EditOrigin::Automated
            } else {
                kimun_core::EditOrigin::Person
            },
            ..crate::test_support::vault_config(crate::test_support::sys(dir.path()))
        })
        .await
        .unwrap();
        vault.validate_and_init().await.unwrap();
        let handler =
            KimunHandler::new(vault).with_fetch_policy(crate::clip::FetchPolicy::for_tests());
        if declared {
            let result = handler
                .wiki_init(Parameters(WikiInitParams::default()))
                .await
                .unwrap();
            assert!(is_success(&result), "{}", plain_text(&result));
        }
        (handler, dir)
    }

    fn destructive_of(tools: &[rmcp::model::Tool], name: &str) -> Option<bool> {
        tools
            .iter()
            .find(|t| t.name == name)
            .and_then(|t| t.annotations.as_ref())
            .and_then(|a| a.destructive_hint)
    }

    #[tokio::test]
    async fn wiki_tools_are_listed_with_descriptions_that_name_the_precondition() {
        let (handler, _dir) = make_handler().await;
        let tools = handler.tool_router.list_all();
        let find = |name: &str| {
            tools
                .iter()
                .find(|t| t.name == name)
                .unwrap_or_else(|| panic!("no tool {name}"))
        };
        let desc = |name: &str| find(name).description.as_ref().unwrap().to_string();
        assert!(desc("wiki_init").contains("Call it first"));
        for name in ["wiki_catalogue", "wiki_stamp", "wiki_clip"] {
            let d = desc(name);
            assert!(d.contains("Needs a declared wiki"), "{name}: {d}");
            assert!(d.contains("wiki_init"), "{name}: {d}");
        }
        assert!(desc("wiki_clip").contains("https"));
        assert_eq!(
            desc("wiki_index"),
            "Rewrite the index.md files of the wiki from its pages. Needs a wiki declaration."
        );
        assert_eq!(destructive_of(&tools, "wiki_index"), Some(false));
        assert!(desc("wiki_check").contains("succeeds even when it finds problems"));
        let open_world = |name: &str| {
            find(name)
                .annotations
                .as_ref()
                .and_then(|a| a.open_world_hint)
        };
        assert_eq!(open_world("wiki_clip"), Some(true));
        let destructive = |name: &str| {
            find(name)
                .annotations
                .as_ref()
                .and_then(|a| a.destructive_hint)
        };
        assert_eq!(destructive("wiki_init"), Some(false));
        assert_eq!(destructive("wiki_stamp"), Some(false));
    }

    #[tokio::test]
    async fn wiki_init_creates_the_structure_and_a_second_call_keeps_it() {
        let (handler, dir) = wiki_handler(false, false).await;
        let first = handler
            .wiki_init(Parameters(WikiInitParams {
                sources: Some("raw".to_string()),
                wiki: None,
            }))
            .await
            .unwrap();
        assert!(is_success(&first));
        let text = plain_text(&first);
        assert!(text.contains("created"), "{text}");
        assert!(dir.path().join("raw").is_dir());
        assert!(dir.path().join("wiki").is_dir());
        let second = handler
            .wiki_init(Parameters(WikiInitParams {
                sources: Some("raw".to_string()),
                wiki: None,
            }))
            .await
            .unwrap();
        let text = plain_text(&second);
        assert!(text.contains("kept") && !text.contains("created"), "{text}");
    }

    #[tokio::test]
    async fn wiki_check_reports_problems_as_success_with_the_cli_text() {
        let (handler, _dir) = wiki_handler(true, false).await;
        handler
            .vault
            .create_note(
                &VaultPath::note_path_from("/wiki/page"),
                "# Page\n\n[[no such note]]\n",
            )
            .await
            .unwrap();
        let result = handler.wiki_check().await.unwrap();
        assert!(is_success(&result));
        let text = plain_text(&result);
        assert!(text.contains("problem  unresolved_link  "), "{text}");
        let report = handler.vault.wiki_check().await.unwrap();
        assert_eq!(text, crate::cli::commands::wiki::check_text(&report));
    }

    #[tokio::test]
    async fn wiki_catalogue_gives_the_overview_over_the_limit_and_cuts_a_group() {
        let (handler, _dir) = wiki_handler(true, false).await;
        for n in ["a", "b", "c"] {
            handler
                .vault
                .create_note(
                    &VaultPath::note_path_from(format!("/wiki/{n}")),
                    &format!("---\ndescription: Page {n}\n---\n# Page {n}\n"),
                )
                .await
                .unwrap();
        }
        let call = |limit, group: Option<&str>| {
            handler.wiki_catalogue(Parameters(WikiCatalogueParams {
                limit: Some(limit),
                group: group.map(str::to_string),
            }))
        };
        // A flat wiki is one group: over the limit it gives the first pages.
        let flat = plain_text(&call(1, None).await.unwrap());
        assert!(
            flat.contains("Page a") && !flat.contains("Page b"),
            "{flat}"
        );
        assert!(flat.trim_end().ends_with("1 of 3 pages shown"), "{flat}");
        handler
            .vault
            .create_note(
                &VaultPath::note_path_from("/wiki/bees/d"),
                "---\ndescription: Page d\n---\n# Page d\n",
            )
            .await
            .unwrap();
        let overview = plain_text(&call(1, None).await.unwrap());
        assert!(overview.starts_with("group /wiki  3 pages"), "{overview}");
        assert!(!overview.contains("Page a  "), "{overview}");
        let cut = plain_text(&call(1, Some("wiki")).await.unwrap());
        assert!(cut.contains("Page a") && !cut.contains("Page b"), "{cut}");
        assert!(cut.trim_end().ends_with("1 of 3 pages shown"), "{cut}");
        let all = handler
            .wiki_catalogue(Parameters(WikiCatalogueParams::default()))
            .await
            .unwrap();
        assert!(plain_text(&all).contains("Page c"));
    }

    #[tokio::test]
    async fn wiki_catalogue_lists_one_group() {
        let (handler, _dir) = wiki_handler(true, false).await;
        for path in ["/wiki/top", "/wiki/bees/a", "/wiki/bees/b"] {
            handler
                .vault
                .create_note(
                    &VaultPath::note_path_from(path),
                    &format!("# Page {path}\n"),
                )
                .await
                .unwrap();
        }
        for group in ["wiki/bees", "/wiki/bees"] {
            let result = handler
                .wiki_catalogue(Parameters(WikiCatalogueParams {
                    limit: None,
                    group: Some(group.to_string()),
                }))
                .await
                .unwrap();
            let text = plain_text(&result);
            assert!(
                text.contains("/wiki/bees/a") && text.contains("/wiki/bees/b"),
                "{text}"
            );
            assert!(!text.contains("/wiki/top"), "{text}");
        }
    }

    #[tokio::test]
    async fn wiki_catalogue_of_an_empty_group_says_so() {
        let (handler, _dir) = wiki_handler(true, false).await;
        let result = handler
            .wiki_catalogue(Parameters(WikiCatalogueParams {
                limit: None,
                group: Some("wiki/nope".to_string()),
            }))
            .await
            .unwrap();
        assert_eq!(plain_text(&result), "No pages in group wiki/nope.\n");
    }

    #[tokio::test]
    async fn wiki_index_tool_writes_the_index() {
        let (handler, dir) = wiki_handler(true, false).await;
        std::fs::write(
            dir.path().join("wiki/a.md"),
            "---\ndescription: Page a\n---\n# Page a\n",
        )
        .unwrap();
        let result = handler.wiki_index().await.unwrap();
        assert!(is_success(&result), "{}", plain_text(&result));
        assert!(dir.path().join("wiki/index.md").exists());
        let again = handler.wiki_index().await.unwrap();
        assert_eq!(plain_text(&again), "The index notes are up to date.\n");
    }

    #[tokio::test]
    async fn create_note_in_the_wiki_refreshes_the_index() {
        let (handler, dir) = wiki_handler(true, false).await;
        let result = handler
            .create_note(Parameters(CreateNoteParams {
                path: "/wiki/topic".to_string(),
                content: "---\ndescription: A topic\n---\n# Topic\n".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "{}", plain_text(&result));
        let index = std::fs::read_to_string(dir.path().join("wiki/index.md")).unwrap();
        assert!(index.contains("(topic.md) - A topic"), "{index}");
    }

    #[tokio::test]
    async fn move_note_out_of_the_wiki_refreshes_the_index() {
        let (handler, dir) = wiki_handler(true, false).await;
        handler
            .create_note(Parameters(CreateNoteParams {
                path: "/wiki/topic".to_string(),
                content: "# Topic\n".to_string(),
            }))
            .await
            .unwrap();
        let result = handler
            .move_note(Parameters(MoveNoteParams {
                path: "/wiki/topic".to_string(),
                new_path: "/elsewhere/topic".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "{}", plain_text(&result));
        let index = std::fs::read_to_string(dir.path().join("wiki/index.md")).unwrap();
        assert!(!index.contains("topic.md"), "{index}");
    }

    #[tokio::test]
    async fn create_note_outside_the_wiki_writes_no_index() {
        let (handler, dir) = wiki_handler(true, false).await;
        // A page written behind the server's back is not in the index yet.
        std::fs::write(dir.path().join("wiki/late.md"), "# Late\n").unwrap();
        let before = std::fs::read_to_string(dir.path().join("wiki/index.md")).unwrap();
        let result = handler
            .create_note(Parameters(CreateNoteParams {
                path: "/elsewhere/n".to_string(),
                content: "# N\n".to_string(),
            }))
            .await
            .unwrap();
        assert!(is_success(&result));
        let after = std::fs::read_to_string(dir.path().join("wiki/index.md")).unwrap();
        assert_eq!(before, after, "a write outside the wiki must not refresh");
    }

    #[tokio::test]
    async fn wiki_stamp_stamps_and_reports_skipped_sources() {
        let (handler, dir) = wiki_handler(true, false).await;
        std::fs::write(dir.path().join("wiki/sources/a.md"), "# A\n\ntext\n").unwrap();
        std::fs::write(
            dir.path().join("wiki/sources/b.md"),
            "---\nkey: [unclosed\n---\nbody\n",
        )
        .unwrap();
        let result = handler.wiki_stamp().await.unwrap();
        assert!(
            is_success(&result),
            "a skipped source is not a tool failure"
        );
        let text = plain_text(&result);
        assert!(text.contains("/wiki/sources/a\n"), "{text}");
        assert!(text.contains("skipped  /wiki/sources/b  "), "{text}");
        let stamped = handler
            .vault
            .get_note_text(&VaultPath::note_path_from("/wiki/sources/a"))
            .await
            .unwrap();
        assert!(stamped.contains("content_hash:"), "{stamped}");
    }

    #[tokio::test]
    async fn wiki_clip_saves_a_source_from_a_local_page_with_the_test_policy() {
        use crate::clip::test_server::{ok_page, serve};
        let (handler, _dir) = wiki_handler(true, false).await;
        let server = serve(false, |_| {
            vec![ok_page(
                "<html><head><title>My Post</title></head><body><p>Hello there, this is a page.</p></body></html>",
            )]
        });
        let url = format!("{}/post", server.base);
        let result = handler
            .wiki_clip(Parameters(WikiClipParams { url: url.clone() }))
            .await
            .unwrap();
        assert!(is_success(&result), "{}", plain_text(&result));
        let text = plain_text(&result);
        assert!(text.starts_with("Saved /wiki/sources/"), "{text}");
        assert!(text.contains("Title: My Post"), "{text}");
        assert!(text.contains(" words)"), "{text}");
        let report = handler.vault.wiki_check().await.unwrap();
        assert_eq!(report.problems(), 0, "{:?}", report.findings);
    }

    #[tokio::test]
    async fn wiki_clip_refuses_http_with_a_recoverable_error() {
        let (handler, _dir) = wiki_handler(true, false).await;
        // The strict policy, as the server uses it.
        let handler = handler.with_fetch_policy(crate::clip::FetchPolicy::strict());
        let result = handler
            .wiki_clip(Parameters(WikiClipParams {
                url: "http://example.com/page".to_string(),
            }))
            .await
            .unwrap();
        assert!(!is_success(&result));
        assert!(
            plain_text(&result).contains("https"),
            "{}",
            plain_text(&result)
        );
    }

    #[tokio::test]
    async fn wiki_catalogue_and_stamp_without_a_declaration_are_recoverable_errors_with_the_message()
     {
        let (handler, _dir) = wiki_handler(false, false).await;
        let catalogue = handler
            .wiki_catalogue(Parameters(WikiCatalogueParams::default()))
            .await
            .unwrap();
        let stamp = handler.wiki_stamp().await.unwrap();
        let clip = handler
            .wiki_clip(Parameters(WikiClipParams {
                url: "https://example.com/".to_string(),
            }))
            .await
            .unwrap();
        for result in [catalogue, stamp, clip] {
            assert!(!is_success(&result));
            assert!(
                plain_text(&result).contains("wiki init"),
                "{}",
                plain_text(&result)
            );
        }
    }

    #[tokio::test]
    async fn wiki_tools_on_a_protected_vault_work() {
        use crate::clip::test_server::{ok_page, serve};
        let (handler, dir) = wiki_handler(true, true).await;
        // A source written outside the tools, as a person would add one.
        std::fs::write(dir.path().join("wiki/sources/a.md"), "# A\n\ntext\n").unwrap();
        let stamp = handler.wiki_stamp().await.unwrap();
        assert!(is_success(&stamp), "{}", plain_text(&stamp));
        let server = serve(false, |_| {
            vec![ok_page(
                "<html><body><p>Hello there, a page.</p></body></html>",
            )]
        });
        let clip = handler
            .wiki_clip(Parameters(WikiClipParams {
                url: format!("{}/x", server.base),
            }))
            .await
            .unwrap();
        assert!(is_success(&clip), "{}", plain_text(&clip));
        let again = handler
            .wiki_init(Parameters(WikiInitParams::default()))
            .await
            .unwrap();
        assert!(is_success(&again), "{}", plain_text(&again));
    }

    const PAGE: &str = "---\ntype: concept\ndescription: A page.\n---\n\n# Page\n\nBody text.\n";

    #[tokio::test]
    async fn overwrite_note_drops_the_source_hash_line_of_show_note() {
        let (handler, _dir) = make_handler().await;
        note_with(&handler, "a/page", "# Old\n").await;
        let hash = source_hash_of_note(&handler, "a/page").await;
        let result = handler
            .overwrite_note(Parameters(OverwriteNoteParams {
                path: "a/page".to_string(),
                content: format!("source_hash: {hash}\n\n{PAGE}"),
            }))
            .await
            .unwrap();
        assert!(is_success(&result), "{}", plain_text(&result));
        let text = handler
            .vault
            .get_note_text(&VaultPath::note_path_from("a/page"))
            .await
            .unwrap();
        assert_eq!(text, PAGE);
    }

    #[tokio::test]
    async fn create_note_drops_a_leading_source_hash_line() {
        let (handler, _dir) = make_handler().await;
        let content = format!("source_hash: 0123456789abcdef\n\n{PAGE}");
        note_with(&handler, "a/new", &content).await;
        let text = handler
            .vault
            .get_note_text(&VaultPath::note_path_from("a/new"))
            .await
            .unwrap();
        assert_eq!(text, PAGE);
    }

    #[test]
    fn only_a_real_source_hash_line_is_dropped() {
        assert_eq!(
            without_source_hash("source_hash: 0123456789abcdef\n\nx"),
            "x"
        );
        assert_eq!(
            without_source_hash("source_hash: 0123456789abcdef\r\n\r\nx"),
            "x"
        );
        assert_eq!(without_source_hash("source_hash: 0123456789abcdef\nx"), "x");
        for kept in [
            "source_hash: 0123\n\nx",
            "source_hash: 0123456789abcdeg\n\nx",
            "source_hash: 0123456789abcdef0\n\nx",
            "x\nsource_hash: 0123456789abcdef\n",
            "source_hash: 0123456789abcdef",
        ] {
            assert_eq!(without_source_hash(kept), kept);
        }
    }
}
