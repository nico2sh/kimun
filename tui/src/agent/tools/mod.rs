//! The tools the planner model calls during an ask, run on the local index:
//! `search`, `read`, `journal`, `related`, `list_date_keys`,
//! `wiki_catalogue`, `propose_action` and `write_card`.
//!
//! A tool never fails the loop: a problem comes back as a [`ToolOutput`]
//! whose text starts with `error:`, so the model can read it and change
//! course. A call over the turn's [`Budget`] gets a short budget text instead
//! of running.
//!
//! `runner.rs` is near 900 lines without its tests. The next split takes out
//! its text helpers (`cap_text`, the breadcrumb helpers, `heading_list`,
//! `snippet`, `journal_cut_note`) and the `Passage` type, into a module of
//! their own.

use chrono::NaiveDate;
use kimun_core::Card;
use kimun_core::nfs::VaultPath;

use super::proposal::Proposal;
use super::sources::AgentSource;

mod args;
mod runner;
mod specs;

pub use args::{check_queries, parse_call};
#[cfg(feature = "embeddings")]
pub use runner::set_embeddings;
pub use runner::{Budget, ToolRunner, card_error_text, fused_search, matched_label, weak_line};
pub use specs::tool_specs;

/// Longest tool result text, in characters. A longer result is cut and ends
/// with [`TRUNCATED_MARKER`].
pub const TOOL_RESULT_CAP: usize = 12_000;
pub const TRUNCATED_MARKER: &str = "[truncated]";
/// `read` calls one turn may make.
pub const MAX_READS: u8 = 8;
/// Characters of tool output one turn may gather.
pub const MAX_TOOL_CHARS: usize = 240_000;
/// Tool rounds one turn may take.
pub const MAX_TOOL_ROUNDS: u8 = 6;

pub const SEARCH_TOOL: &str = "search";
pub const READ_TOOL: &str = "read";
pub const JOURNAL_TOOL: &str = "journal";
pub const RELATED_TOOL: &str = "related";
pub const DATE_KEYS_TOOL: &str = "list_date_keys";
pub const PROPOSE_TOOL: &str = "propose_action";
pub const WRITE_CARD_TOOL: &str = "write_card";

/// The start of the text of every failed call.
const ERROR_PREFIX: &str = "error: ";
/// The result of a queued proposal.
pub const QUEUED_RESULT: &str = "queued for confirmation. You cannot see the outcome in this turn.";
/// The result of a `read` over [`MAX_READS`] in a chat turn.
pub const READS_SPENT: &str = "Budget reached: no more reads in this turn (8 per turn). Answer with what you have, or search for passages instead.";

/// The result of a `read` over the turn's `limit` of reads. For a chat turn
/// it is [`READS_SPENT`].
pub fn reads_spent(limit: usize) -> String {
    format!(
        "Budget reached: no more reads in this turn ({limit} per turn). Answer with what you have, or search for passages instead."
    )
}
/// The result of any call once [`MAX_TOOL_CHARS`] is gathered.
pub const OUTPUT_SPENT: &str =
    "Budget reached: no more tool output in this turn. Answer with what you have.";
/// The start of the result of a second `read` of the same text.
pub const ALREADY_READ: &str = "already read above";

/// Hits a `search` returns when the call names no limit.
const DEFAULT_SEARCH_LIMIT: usize = 10;
/// Query variants one `search` call takes. The one limit lives in core.
pub use kimun_core::MAX_QUERIES;
/// The fewest variants the prompt and the search tool ask for. One is still allowed.
pub const SUGGESTED_MIN_QUERIES: usize = 4;
/// Notes each list of `related` holds when the call names no limit.
const DEFAULT_RELATED_LIMIT: usize = 20;
const MAX_RELATED_LIMIT: usize = 50;
/// Characters of note text a search hit shows when the note has no card.
const SNIPPET_CHARS: usize = 200;
const DATE_FORMAT: &str = "%Y-%m-%d";

/// What a tool hands back to the loop.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolOutput {
    /// The text the model reads. Starts with `error:` when the call failed.
    pub text: String,
    /// The numbered passages the text shows, so the answer can cite them.
    pub sources: Vec<AgentSource>,
    /// One plain line describing the step, for the trail.
    pub trail: String,
    /// The variants of a `search` call, as given.
    pub search: Option<Vec<String>>,
    /// The notes a `read` or `journal` call served. Empty when it failed.
    pub reads: Vec<VaultPath>,
}

impl ToolOutput {
    fn plain(text: impl Into<String>, trail: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            sources: Vec::new(),
            trail: trail.into(),
            search: None,
            reads: Vec::new(),
        }
    }

    fn error(message: impl std::fmt::Display, trail: impl Into<String>) -> Self {
        Self::plain(format!("{ERROR_PREFIX}{message}"), trail)
    }

    /// Whether the call failed, so its text is an error and no result.
    pub fn is_error(&self) -> bool {
        self.text.starts_with(ERROR_PREFIX)
    }
}

/// A parsed, validated tool call.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolCall {
    Search {
        queries: Vec<String>,
        limit: usize,
    },
    Read {
        path: String,
        section: Option<String>,
        /// The whole file as written, for an overwrite; never with a section.
        raw: bool,
    },
    Journal {
        from: NaiveDate,
        to: NaiveDate,
        query: Option<String>,
    },
    Related {
        path: String,
        limit: usize,
    },
    ListDateKeys,
    /// The wiki catalogue: an overview, one group or a page of entries.
    WikiCatalogue {
        group: Option<String>,
        offset: usize,
    },
    /// A note action for the user to confirm. The agent never runs it.
    Propose(Proposal),
    WriteCard {
        path: String,
        card: Card,
    },
}
