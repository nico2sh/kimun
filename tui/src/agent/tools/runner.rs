//! Running the tool calls of one turn: the [`ToolRunner`], the turn's
//! [`Budget`], and the body of each tool.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::NaiveDate;
use kimun_core::error::VaultError;
use kimun_core::nfs::VaultPath;
use kimun_core::note::{
    BREADCRUMB_SEP, LinkType, NoteTarget, section_path_parts, text_below_frontmatter,
};
use kimun_core::{
    Card, CardError, CardStamp, DateFilter, DateSource, LinkResolution, MatchedBy, NoteVault,
};

use super::*;
use crate::agent::catalogue::{self, Catalogue};
use crate::agent::llm::{CUT_CALL_ERROR, ModelToolCall};
use crate::agent::proposal::{Proposal, zone_hint};
use crate::agent::run::Limits;
use crate::agent::sources::{AgentSource, Sources};
use crate::agent::text::{collapse_whitespace, first_chars};

/// What one turn may still spend: tool rounds, `read` calls and characters
/// of tool output, within the turn's [`Limits`] ([`Limits::CHAT`] unless
/// [`ToolRunner::with_limits`] says otherwise).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Budget {
    limits: Limits,
    rounds: u8,
    reads: u8,
    tool_chars: usize,
    /// A `read` was refused because the reads were spent.
    refused_read: bool,
    /// A call was refused because the tool output was spent.
    refused_output: bool,
}

impl Default for Budget {
    fn default() -> Self {
        Self::new(Limits::CHAT)
    }
}

impl Budget {
    /// An unspent budget within `limits`.
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            rounds: 0,
            reads: 0,
            tool_chars: 0,
            refused_read: false,
            refused_output: false,
        }
    }

    /// Counts one tool round. `false` when the turn has used all its
    /// rounds ([`MAX_TOOL_ROUNDS`] for a chat turn), and then nothing is
    /// counted.
    pub fn start_round(&mut self) -> bool {
        if usize::from(self.rounds) >= self.limits.rounds {
            return false;
        }
        self.rounds += 1;
        true
    }

    /// Whether a `read` was refused because the reads were spent.
    pub fn refused_read(&self) -> bool {
        self.refused_read
    }

    /// Whether a call was refused because the tool output was spent.
    pub fn refused_output(&self) -> bool {
        self.refused_output
    }

    pub fn rounds(&self) -> u8 {
        self.rounds
    }

    pub fn reads(&self) -> u8 {
        self.reads
    }

    pub fn tool_chars(&self) -> usize {
        self.tool_chars
    }

    /// The budget text for a call, or `None` when the call may run.
    fn refusal(&self, call: &ToolCall) -> Option<String> {
        match call {
            // Queuing a proposal or saving a card shows the model nothing new.
            ToolCall::Propose(_) | ToolCall::WriteCard { .. } => None,
            _ if self.tool_chars >= self.limits.tool_chars => Some(OUTPUT_SPENT.to_string()),
            ToolCall::Read { .. } if usize::from(self.reads) >= self.limits.reads => {
                Some(reads_spent(self.limits.reads))
            }
            _ => None,
        }
    }

    /// [`Self::refusal`], noting which limit refused the call.
    fn refuse(&mut self, call: &ToolCall) -> Option<String> {
        let text = self.refusal(call)?;
        if text == OUTPUT_SPENT {
            self.refused_output = true;
        } else {
            self.refused_read = true;
        }
        Some(text)
    }

    fn charge(&mut self, call: &ToolCall, out: &ToolOutput) {
        self.tool_chars += out.text.chars().count();
        if matches!(call, ToolCall::Read { .. }) && !out.is_error() {
            self.reads += 1;
        }
    }
}

// ── Text helpers ───────────────────────────────────────────────────────────

/// Cuts `text` to the cap on a char boundary and appends the marker.
fn cap_text(text: String) -> String {
    match text.char_indices().nth(TOOL_RESULT_CAP) {
        None => text,
        Some((cut, _)) => format!("{}\n{TRUNCATED_MARKER}", &text[..cut]),
    }
}

/// A heading path as the model sees it: parts joined with ` › `.
fn breadcrumb_text(breadcrumb: &str) -> String {
    breadcrumb
        .split(BREADCRUMB_SEP)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{203a} ")
}

/// A vault error as the model reads it.
fn vault_message(e: &VaultError) -> String {
    e.user_message().unwrap_or_else(|| e.to_string())
}

/// The note path a model wrote, in index form: note extension added,
/// flattened, vault-absolute.
fn note_path(path: &str) -> VaultPath {
    VaultPath::note_path_from(path.trim()).flatten().absolute()
}

/// One passage to show: its source fields and its rendered header.
struct Passage {
    path: VaultPath,
    title: String,
    section: Option<String>,
    header_tail: String,
    body: String,
}

/// Room each passage needs beyond its header and body.
const PASSAGE_GAP: usize = 2;

// ── Optional embeddings ────────────────────────────────────────────────────

/// The section vectors the agent's search adds as one more ranked list. Set
/// once per process, by the program that loaded them (the evaluation runner);
/// a global so the loop's inputs stay the same with and without the feature.
#[cfg(feature = "embeddings")]
static EMBEDDINGS: std::sync::OnceLock<std::sync::Arc<kimun_core::embeddings::SectionVectors>> =
    std::sync::OnceLock::new();

/// Makes the agent's search use `vectors`. Only the first call has an effect.
///
/// `pub` because the evaluation runner (an example) calls it. The cell is
/// process-wide, first write wins, and the vectors are not keyed by vault: the
/// Ask screen must not use it until they are.
#[cfg(feature = "embeddings")]
pub fn set_embeddings(vectors: kimun_core::embeddings::SectionVectors) {
    let _ = EMBEDDINGS.set(std::sync::Arc::new(vectors));
}

/// The fused search the agent runs, with the embedding list when vectors are set.
pub async fn fused_search(
    vault: &NoteVault,
    queries: &[String],
    limit: usize,
) -> Result<kimun_core::FusedResults, VaultError> {
    #[cfg(feature = "embeddings")]
    {
        let vectors = EMBEDDINGS.get().map(|v| v.as_ref());
        vault.search_fused_with(queries, limit, vectors).await
    }
    #[cfg(not(feature = "embeddings"))]
    {
        vault.search_fused(queries, limit).await
    }
}

/// The room a journal result keeps for [`journal_cut_note`].
const JOURNAL_CUT_ROOM: usize = 160;

/// The line a cut journal range ends with: how many entries it showed, the
/// last day shown, and where the next call starts.
fn journal_cut_note(shown: usize, total: usize, last: NaiveDate) -> String {
    let next = last.succ_opt().unwrap_or(last);
    format!(
        "Shown {shown} of {total} entries, through {last}. \
         Call journal again with from = {next} for the rest."
    )
}

/// Whether a search's `weak` flag means anything: one query is always weak
/// by the rule, so the flag says nothing then. The one home of that rule,
/// for the agent's search header and for [`weak_line`].
fn weak_flag_applies(query_count: usize) -> bool {
    query_count > 1
}

/// The `weak: true` line of an MCP search result, or `None` when the search
/// is not weak or the flag says nothing (`weak_flag_applies`).
pub fn weak_line(weak: bool, query_count: usize) -> Option<&'static str> {
    (weak && weak_flag_applies(query_count)).then_some("weak: true")
}

/// What the model reads when a card write is refused. The agent and the MCP
/// server give the same text.
pub fn card_error_text(err: &CardError) -> String {
    match err {
        CardError::Stale => "The note changed since you read it; read it again and retry.".into(),
        CardError::Disabled => "Card writing is turned off in .kimun/retrieval.toml.".into(),
        CardError::NoSuchNote => "No such note.".into(),
        CardError::Invalid(m) => m.clone(),
        CardError::Io(e) => format!("Could not write the card: {e}"),
    }
}

/// The label of one list in a hit's `matched_by`: `q1` for the first query,
/// and `e1` for the embedding list of the first query.
pub fn matched_label(m: &MatchedBy) -> String {
    match m {
        MatchedBy::Query(i) => format!("q{}", i + 1),
        MatchedBy::Embedding(i) => format!("e{}", i + 1),
    }
}

// ── The duplicate check (spec Q9) ──────────────────────────────────────────

/// The error a create from a source gets when no search for that source ran
/// earlier in the turn. The model can search and propose it again.
pub const DUPLICATE_CHECK_ERROR: &str = "Search for this source first: no search for it ran in \
     this turn. Search for its title or its address, then propose the note again. If a note \
     from this source exists, propose append_note or revise_note on it instead, or ask the user.";

/// The shortest query that counts when the title or the source contains it.
const MIN_CHECK_QUERY: usize = 3;

/// The words of `text`, lowercase, joined by one space: `Bee-Facts` and
/// `https://a.com/bees` become `bee facts` and `https a com bees`, so a
/// query and a title compare whatever their punctuation.
fn plain_words(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

// ── The runner ─────────────────────────────────────────────────────────────

/// Runs the tool calls of one turn against one vault, and keeps the turn's
/// budget and numbered sources.
pub struct ToolRunner<'a> {
    vault: &'a NoteVault,
    budget: Budget,
    sources: Sources,
    catalogue: Option<&'a Catalogue>,
    allow_actions: bool,
    write_cards: bool,
    /// `ingest_note` is offered this turn ([`Self::with_ingest_note`]).
    ingest_note: bool,
    /// The vault has a wiki ([`Self::with_wiki`]): the kinds that need one
    /// are offered.
    wiki: bool,
    /// The declared sources folder ([`Self::with_sources_folder`]): a
    /// proposal that changes a note in it is refused.
    sources_folder: Option<String>,
    stamp: CardStamp,
    /// The content hash of each note `read` served, by index path.
    read_hashes: HashMap<String, String>,
    /// The `(note, section)` reads served; `None` is the whole note.
    reads_served: HashSet<(String, Option<String>)>,
    /// The notes served whole and uncut, so every section of them is read.
    read_whole: HashSet<String>,
    /// The notes served by a raw read, whole and uncut: the only notes an
    /// overwrite may name this turn.
    read_raw: HashSet<String>,
    /// A create from a source needs a search for it first
    /// ([`Self::with_duplicate_check`]).
    duplicate_check: bool,
    /// The queries of every search this turn, as [`plain_words`].
    searched: Vec<String>,
    /// The creates refused for want of a search, by their `source` value,
    /// each with the number of search queries run before the refusal. A
    /// refusal is cleared when any proposal is queued after a search that
    /// ran after it (the model searched, then retried the create, or
    /// proposed an append or a revise on the note it found). What is left
    /// counts as dropped.
    refused_creates: Vec<(String, usize)>,
    proposals: Vec<Proposal>,
}

impl<'a> ToolRunner<'a> {
    /// A runner for one turn. `allow_actions` and `write_cards` must match
    /// the [`tool_specs`] offered: a call to a tool not offered is refused.
    pub fn new(vault: &'a NoteVault, allow_actions: bool, write_cards: bool) -> Self {
        Self {
            vault,
            budget: Budget::default(),
            sources: Sources::default(),
            catalogue: None,
            allow_actions,
            write_cards,
            ingest_note: false,
            wiki: false,
            sources_folder: None,
            stamp: CardStamp {
                model: String::new(),
                generated_by: "kimun".to_string(),
            },
            read_hashes: HashMap::new(),
            reads_served: HashSet::new(),
            read_whole: HashSet::new(),
            read_raw: HashSet::new(),
            duplicate_check: false,
            searched: Vec::new(),
            refused_creates: Vec::new(),
            proposals: Vec::new(),
        }
    }

    /// Gives the `wiki_catalogue` tool the vault's catalogue.
    pub fn with_catalogue(mut self, catalogue: Option<&'a Catalogue>) -> Self {
        self.catalogue = catalogue;
        self
    }

    /// Whether the model may propose `ingest_note` this turn: a question in
    /// a vault with a wiki. Without it the kind is refused at call time.
    pub fn with_ingest_note(mut self, ingest_note: bool) -> Self {
        self.ingest_note = ingest_note;
        self
    }

    /// Whether the vault has a wiki. Without one, a kind of
    /// [`Proposal::WIKI_ONLY_KINDS`] is refused at call time, as the tool
    /// list does not offer it.
    pub fn with_wiki(mut self, wiki: bool) -> Self {
        self.wiki = wiki;
        self
    }

    /// The sources folder the wiki declares, if any. A proposal that changes
    /// a note inside it is refused at call time: sources are never edited.
    pub fn with_sources_folder(mut self, folder: Option<String>) -> Self {
        self.sources_folder = folder;
        self
    }

    /// Whether a create from a source (a `create_note` with `source`) must
    /// follow a search for that source in the same turn: on for a question
    /// that may propose actions, off for an ingest or a lint run. A create
    /// in the wiki is never checked.
    pub fn with_duplicate_check(mut self, on: bool) -> Self {
        self.duplicate_check = on;
        self
    }

    /// How many sources the duplicate check refused a create for, with no
    /// proposal queued after a later search: they count in
    /// `proposals_dropped`.
    pub fn duplicate_refusals(&self) -> usize {
        self.refused_creates.len()
    }

    /// Who the cards this turn writes are stamped with.
    pub fn with_card_stamp(mut self, stamp: CardStamp) -> Self {
        self.stamp = stamp;
        self
    }

    /// The limits of this turn ([`Limits::CHAT`] by default).
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.budget = Budget::new(limits);
        self
    }

    pub fn budget(&self) -> &Budget {
        &self.budget
    }

    pub fn budget_mut(&mut self) -> &mut Budget {
        &mut self.budget
    }

    /// Every passage shown so far, numbered.
    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    /// The proposals queued so far, in call order and unfiltered.
    pub fn proposals(&self) -> &[Proposal] {
        &self.proposals
    }

    /// The sources and the queued proposals, when the turn ends.
    pub fn finish(self) -> (Vec<AgentSource>, Vec<Proposal>) {
        (self.sources.into_vec(), self.proposals)
    }

    /// Runs one model call. A malformed call, a tool not offered, or a
    /// failure comes back as an `error:` text; a call over the budget gets
    /// the budget text and does not run.
    pub async fn run(&mut self, call: &ModelToolCall) -> ToolOutput {
        if call.cut {
            let message = CUT_CALL_ERROR.trim_start_matches("error: ");
            return ToolOutput::error(message.to_string(), format!("Called {}", call.name));
        }
        match parse_call(&call.name, &call.args) {
            Ok(parsed) => self.run_parsed(&parsed).await,
            Err(message) => ToolOutput::error(message, format!("Called {}", call.name)),
        }
    }

    /// Runs one parsed call. See [`run`](Self::run).
    pub async fn run_parsed(&mut self, call: &ToolCall) -> ToolOutput {
        match call {
            ToolCall::Propose(_) if !self.allow_actions => {
                return ToolOutput::error(
                    format!("unknown tool `{PROPOSE_TOOL}`"),
                    "Proposed an action",
                );
            }
            ToolCall::WriteCard { .. } if !self.write_cards => {
                return ToolOutput::error(
                    format!("unknown tool `{WRITE_CARD_TOOL}`"),
                    "Wrote a card",
                );
            }
            // A raw read shows what a normal read hides, so an earlier
            // normal read does not stand in for it.
            ToolCall::Read {
                path,
                section,
                raw: false,
            } => {
                if let Some(out) = self.already_read(path, section.as_deref()) {
                    return out;
                }
            }
            ToolCall::Propose(p) => {
                if let Some(message) = self.proposal_problem(p).await {
                    return ToolOutput::error(message, "Proposed an action");
                }
                if let Some(source) = self.unchecked_create(p).await {
                    let key = source.trim().to_string();
                    if !self.refused_creates.iter().any(|(k, _)| *k == key) {
                        self.refused_creates.push((key, self.searched.len()));
                    }
                    return ToolOutput::error(DUPLICATE_CHECK_ERROR, "Proposed an action");
                }
            }
            _ => {}
        }
        if let Some(text) = self.budget.refuse(call) {
            return ToolOutput::plain(text, "Tool budget reached");
        }
        let mut out = match call {
            ToolCall::Search { queries, limit } => self.search(queries, *limit).await,
            ToolCall::Read {
                path, raw: true, ..
            } => self.read_raw_note(path).await,
            ToolCall::Read { path, section, .. } => self.read(path, section.as_deref()).await,
            ToolCall::Journal { from, to, query } => {
                self.journal(*from, *to, query.as_deref()).await
            }
            ToolCall::Related { path, limit } => self.related(path, *limit).await,
            ToolCall::ListDateKeys => self.list_date_keys().await,
            ToolCall::WikiCatalogue { group, offset } => {
                self.wiki_catalogue(group.as_deref(), *offset)
            }
            ToolCall::Propose(p) => {
                let mut p = self.with_found_path(p).await;
                // It passed the duplicate check, or the check does not apply.
                if let Proposal::CreateNote {
                    checked_for_duplicates,
                    ..
                } = &mut p
                {
                    *checked_for_duplicates = true;
                }
                // A proposal after a search that followed a refusal is the
                // model's recovery from it: that refusal lost nothing.
                let searched = self.searched.len();
                self.refused_creates.retain(|(_, seen)| *seen == searched);
                self.proposals.push(p);
                ToolOutput::plain(QUEUED_RESULT, "Proposed an action")
            }
            ToolCall::WriteCard { path, card } => self.write_card(path, card.clone()).await,
        };
        if let ToolCall::Search { queries, .. } = call {
            out.search = Some(queries.clone());
            if !out.is_error() {
                self.searched.extend(queries.iter().map(|q| plain_words(q)));
            }
        }
        out.text = cap_text(out.text);
        self.budget.charge(call, &out);
        out
    }

    /// Why a proposal cannot be queued, as the error the model gets back so
    /// it can fix the call in the same turn. `None` when it can be queued.
    /// A kind that needs a wiki is refused in a vault without one.
    /// A path that does not parse, an empty `old` or text, and a change
    /// inside the sources folder are refused ([`Proposal::problem`]).
    /// An overwrite or a delete needs the hash line of a read; an overwrite
    /// also needs a raw read of the whole note this turn, because the
    /// normal read hides the properties and the link markup.
    /// An ingest names a note that must exist, and is offered only for a
    /// question in a vault with a wiki.
    async fn proposal_problem(&self, p: &Proposal) -> Option<String> {
        if !self.wiki && p.needs_wiki() {
            return Some(format!(
                "{} needs a wiki, and this vault has none: nothing was queued. Use the kinds the tool lists.",
                p.kind()
            ));
        }
        if matches!(p, Proposal::IngestNote { .. }) && !self.ingest_note {
            return Some(
                "ingest_note is not available here: it is only for a question in a vault with a wiki"
                    .to_string(),
            );
        }
        if let Some(reason) = p.problem(self.sources_folder.as_deref()) {
            return Some(reason);
        }
        if p.lacks_hash() {
            return Some(
                "expected_hash missing: read the note and pass the 16 hex digits of its hash line"
                    .to_string(),
            );
        }
        if let Proposal::IngestNote { path } = p {
            return self.find_note(path).await.err().map(|e| {
                format!("{e}. Search for the note and pass its path as the results show it.")
            });
        }
        let Proposal::OverwriteNote { path, .. } = p else {
            return None;
        };
        let read_raw = match self.find_note(path).await {
            Ok((found, _)) => self.read_raw.contains(&found.to_string()),
            Err(e) => return Some(e),
        };
        (!read_raw).then(|| {
            format!(
                "{path} was not read with raw: true in this answer. Read the note with raw: true first, then propose the overwrite. For a small change, use revise_note."
            )
        })
    }

    /// The `source` of `p` when it is a create from a source that the duplicate
    /// check refuses: the check is on, the create is outside the wiki, and no
    /// search this turn names the source or the title. `None` otherwise.
    ///
    /// The rule: a search counts when one of its queries contains the
    /// `source` value (unless it is `pasted`), the file name of the new note
    /// or its first heading at any level (found by core's `note_headings`),
    /// or when one of those contains the query (of at least
    /// [`MIN_CHECK_QUERY`] characters), all compared as [`plain_words`].
    async fn unchecked_create(&self, p: &Proposal) -> Option<String> {
        let Proposal::CreateNote {
            path,
            text,
            zone,
            source: Some(source),
            ..
        } = p
        else {
            return None;
        };
        if !self.duplicate_check || source.trim().is_empty() {
            return None;
        }
        if self.wiki {
            // A `zone_of` error reads as "not in the wiki", so the check
            // applies.
            let in_wiki = match zone_hint(zone.as_deref()) {
                Some(hint) => hint == kimun_core::Zone::Wiki,
                None => matches!(
                    self.vault.zone_of(&note_path(path)).await,
                    Ok(kimun_core::Zone::Wiki)
                ),
            };
            if in_wiki {
                return None;
            }
        }
        let mut wanted = vec![plain_words(&note_path(path).get_clean_name())];
        if !source.trim().eq_ignore_ascii_case("pasted") {
            wanted.push(plain_words(source));
        }
        wanted.extend(
            kimun_core::note::note_headings(text)
                .first()
                .map(|h| plain_words(&h.text)),
        );
        wanted.retain(|w| !w.is_empty());
        let checked = self.searched.iter().any(|query| {
            wanted.iter().any(|w| {
                query.contains(w.as_str())
                    || (query.chars().count() >= MIN_CHECK_QUERY && w.contains(query.as_str()))
            })
        });
        (!checked).then(|| source.clone())
    }

    /// `p` as it is queued. An ingest whose path found another note (a
    /// name, as `read` accepts) names the note the index found, so the app
    /// copies the note the model meant. Any other proposal stays as the
    /// model wrote it.
    async fn with_found_path(&self, p: &Proposal) -> Proposal {
        let Proposal::IngestNote { path } = p else {
            return p.clone();
        };
        match self.find_note(path).await {
            Ok((found, _)) if !note_path(path).is_like(&found) => Proposal::IngestNote {
                path: found.to_string(),
            },
            _ => p.clone(),
        }
    }

    /// The `already read above` result when this read was served before.
    fn already_read(&self, path: &str, section: Option<&str>) -> Option<ToolOutput> {
        let key = note_path(path).to_string();
        let section = section.map(|s| section_path_parts(s).join(" > "));
        let served = self.read_whole.contains(&key) || self.reads_served.contains(&(key, section));
        served.then(|| {
            ToolOutput::plain(
                format!(
                    "{ALREADY_READ}: {path}. Its text is in an earlier result; cite the [n] given there."
                ),
                format!("Reading {path}"),
            )
        })
    }

    /// The index entry of the note the model meant, as `(path, title)`.
    async fn find_note(&self, path: &str) -> Result<(VaultPath, String), String> {
        let wanted = note_path(path);
        match self
            .vault
            .resolve_note_target(&NoteTarget::Path(wanted))
            .await
        {
            Ok(LinkResolution::Note(entry, content)) => Ok((entry.path, content.title)),
            Ok(LinkResolution::Ambiguous(mut hits)) if !hits.is_empty() => {
                let (entry, content) = hits.remove(0);
                Ok((entry.path, content.title))
            }
            Ok(_) => Err(format!("no note at `{path}` in this vault")),
            Err(e) => Err(vault_message(&e)),
        }
    }

    /// Lists passages under `head` while they fit in the cap, numbering each
    /// one shown. A first passage too long for the cap is cut. Returns the
    /// text and the sources shown.
    fn show_passages(
        &mut self,
        head: String,
        passages: Vec<Passage>,
        reserve: usize,
    ) -> (String, Vec<AgentSource>) {
        let mut text = head;
        let mut used = text.chars().count();
        let mut shown = Vec::new();
        for p in passages {
            // The room is measured with the widest number the passage can
            // get; its real number comes from the body as it is shown, so the
            // header and the source list always agree.
            let widest = self.sources.list().len() + 1;
            let header_len = format!("[{widest}] {}{}\n", p.path, p.header_tail)
                .chars()
                .count();
            let room = TOOL_RESULT_CAP.saturating_sub(used + header_len + PASSAGE_GAP + reserve);
            let body_len = p.body.chars().count();
            let body = if body_len <= room {
                p.body
            } else if shown.is_empty() && room > 0 {
                first_chars(&p.body, room.saturating_sub(TRUNCATED_MARKER.len() + 1)).to_string()
            } else {
                text.push_str(TRUNCATED_MARKER);
                return (text, shown);
            };
            let cut = body.chars().count() < body_len;
            let source = self
                .sources
                .add(&p.path, &p.title, p.section.as_deref(), &body);
            let header = format!("[{}] {}{}\n", source.n, p.path, p.header_tail);
            text.push_str(&header);
            text.push_str(&body);
            text.push_str("\n\n");
            used += header.chars().count() + body.chars().count() + PASSAGE_GAP;
            shown.push(source);
            if cut {
                text.push_str(TRUNCATED_MARKER);
                return (text, shown);
            }
        }
        (text.trim_end().to_string(), shown)
    }

    // ── search ──

    async fn search(&mut self, queries: &[String], limit: usize) -> ToolOutput {
        let trail = format!(
            "Searching: {}",
            queries
                .iter()
                .map(|q| format!("\"{q}\""))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let found = match fused_search(self.vault, queries, limit).await {
            Ok(found) => found,
            Err(e) => return ToolOutput::error(vault_message(&e), trail),
        };
        if found.hits.is_empty() {
            return ToolOutput::plain("No matching notes. total_hits: 0", trail);
        }
        let header = |shown: usize| {
            let mut header = format!("total_hits: {}, shown: {shown}", found.total_hits);
            if weak_flag_applies(queries.len()) {
                header.push_str(&format!(", weak: {}", found.weak));
                if found.weak {
                    header.push_str(
                        " (the top notes match few of the queries or score alike: search again with other words)",
                    );
                }
            }
            header.push('\n');
            header
        };
        // Room for the header with the most hits it can count; the count
        // shown is filled in after the cap has cut the list.
        let mut used = header(found.hits.len()).chars().count();
        let mut text = String::new();
        let mut sources = Vec::new();
        for hit in &found.hits {
            let path = hit.entry.path.clone();
            let (excerpt, has_card) = self.hit_excerpt(&path).await;
            let n = self.sources.peek(&path, None, &excerpt);
            let mut line = format!("[{n}] {path}  {}", collapse_whitespace(&hit.content.title));
            if let Ok(dates) = self.vault.note_dates(&path).await
                && !dates.is_empty()
            {
                let dates: Vec<String> = dates
                    .iter()
                    .map(|d| format!("{} {}", d.source, d.day))
                    .collect();
                line.push_str(&format!("  {}", dates.join(", ")));
            }
            let matched: Vec<String> = hit.matched_by.iter().map(matched_label).collect();
            line.push_str(&format!("  matched_by: {}", matched.join(", ")));
            // The label tells the model which notes still need a card. A
            // note that core takes no card file for (a wiki page, or the
            // wiki's index and log notes) shows its snippet without it.
            if has_card {
                line.push_str("  — card: ");
                line.push_str(&excerpt);
            } else if self.vault.takes_card_file(&path) {
                line.push_str("  — no card");
                if !excerpt.is_empty() {
                    line.push_str(", snippet: ");
                    line.push_str(&excerpt);
                }
            } else if !excerpt.is_empty() {
                line.push_str("  — snippet: ");
                line.push_str(&excerpt);
            }
            let len = line.chars().count() + 1;
            if used + len > TOOL_RESULT_CAP {
                text.push_str(TRUNCATED_MARKER);
                break;
            }
            sources.push(self.sources.add(&path, &hit.content.title, None, &excerpt));
            text.push_str(&line);
            text.push('\n');
            used += len;
        }
        let text = format!("{}{text}", header(sources.len()));
        ToolOutput {
            text: text.trim_end().to_string(),
            sources,
            trail,
            search: None,
            reads: Vec::new(),
        }
    }

    /// What a search hit shows of a note: its card summary (core's
    /// [`NoteVault::card_summary`]), or the start of its text. The flag is
    /// `true` when the text is a card.
    async fn hit_excerpt(&self, path: &VaultPath) -> (String, bool) {
        if let Some(summary) = self.vault.card_summary(path).await {
            return (summary, true);
        }
        let Ok(text) = self.vault.get_note_text(path).await else {
            return (String::new(), false);
        };
        (snippet(&text), false)
    }

    // ── read ──

    async fn read(&mut self, path: &str, section: Option<&str>) -> ToolOutput {
        let trail = format!("Reading {path}");
        let (found, title) = match self.find_note(path).await {
            Ok(found) => found,
            Err(e) => return ToolOutput::error(e, trail),
        };
        let note = match self.vault.load_note(&found).await {
            Ok(note) => note,
            Err(e) => return ToolOutput::error(vault_message(&e), trail),
        };
        let chunks = note.get_content_chunks();
        let chosen: Vec<_> = chunks
            .iter()
            .filter(|c| section.is_none_or(|s| c.is_in_section(s)))
            .filter(|c| !c.text.trim().is_empty())
            .collect();
        if chosen.is_empty() {
            return match section {
                Some(s) => ToolOutput::error(
                    format!(
                        "no section `{s}` in `{found}`. Its sections: {}",
                        heading_list(&chunks).join("; ")
                    ),
                    trail,
                ),
                None => ToolOutput::error(format!("`{found}` has no text"), trail),
            };
        }
        let length = note.raw_text.chars().count();
        // The hash of the whole text, for an overwrite or a delete, and the
        // hand-edit mark of a wiki page, which neither may touch.
        let mut stamp = format!("hash: {}\n", kimun_core::note_text_hash(&note.raw_text));
        if self.vault.is_hand_edited(&found).await.unwrap_or(false) {
            stamp.push_str("hand_edited: true\n");
        }
        stamp.push('\n');
        let sections = match section {
            None if length > TOOL_RESULT_CAP => {
                let headings = heading_list(&chunks);
                if headings.is_empty() {
                    format!("This note is long ({length} characters) and has no sections.\n\n")
                } else {
                    format!(
                        "This note is long ({length} characters). Its sections:\n{}\nTo read one, call {READ_TOOL} with section set to its heading.\n\n",
                        headings
                            .iter()
                            .map(|h| format!("- {h}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    )
                }
            }
            _ => String::new(),
        };
        let head = format!("{stamp}{sections}");
        let passages = chosen
            .into_iter()
            .map(|c| {
                let crumb = breadcrumb_text(&c.breadcrumb);
                Passage {
                    path: found.clone(),
                    title: title.clone(),
                    header_tail: if crumb.is_empty() {
                        String::new()
                    } else {
                        format!(" — \"{crumb}\"")
                    },
                    section: (!crumb.is_empty()).then_some(crumb),
                    body: c.text.trim().to_string(),
                }
            })
            .collect();
        let (text, sources) = self.show_passages(head, passages, 0);
        let key = found.to_string();
        if let Ok(hash) = self.vault.note_source_hash(&found).await {
            // The hash of the first read stays: a note edited since then
            // makes write_card refuse the card as stale.
            self.read_hashes.entry(key.clone()).or_insert(hash);
        }
        if section.is_none() && !text.ends_with(TRUNCATED_MARKER) {
            self.read_whole.insert(key.clone());
        }
        self.reads_served
            .insert((key, section.map(|s| section_path_parts(s).join(" > "))));
        ToolOutput {
            text,
            sources,
            trail,
            search: None,
            reads: vec![found],
        }
    }

    /// The whole file of a note as written, frontmatter and link markup
    /// included, after its hash line (and the hand-edit line). It adds no
    /// numbered source: it is for an overwrite, not for citing. A note too
    /// long for one tool result is an error, never a cut text, so an
    /// overwrite is always written from the whole note.
    async fn read_raw_note(&mut self, path: &str) -> ToolOutput {
        let trail = format!("Reading {path}");
        let (found, _) = match self.find_note(path).await {
            Ok(found) => found,
            Err(e) => return ToolOutput::error(e, trail),
        };
        let text = match self.vault.get_note_text(&found).await {
            Ok(text) => text,
            Err(e) => return ToolOutput::error(vault_message(&e), trail),
        };
        let mut out = format!("hash: {}\n", kimun_core::note_text_hash(&text));
        if self.vault.is_hand_edited(&found).await.unwrap_or(false) {
            out.push_str("hand_edited: true\n");
        }
        out.push('\n');
        out.push_str(&text);
        let length = out.chars().count();
        if length > TOOL_RESULT_CAP {
            return ToolOutput::error(
                format!(
                    "`{found}` is too long to read raw ({length} characters), so it cannot be overwritten. Use revise_note instead."
                ),
                trail,
            );
        }
        self.read_raw.insert(found.to_string());
        ToolOutput {
            text: out.trim_end().to_string(),
            sources: Vec::new(),
            trail,
            search: None,
            reads: vec![found],
        }
    }

    // ── journal ──

    async fn journal(&mut self, from: NaiveDate, to: NaiveDate, query: Option<&str>) -> ToolOutput {
        let trail = format!("Reading journal entries from {from} to {to}");
        let filter = DateFilter {
            source: DateSource::Journal,
            from,
            to,
        };
        let found = match self
            .vault
            .search_notes_dated(query.unwrap_or(""), &filter)
            .await
        {
            Ok(found) => found,
            Err(e) => return ToolOutput::error(vault_message(&e), trail),
        };
        let mut dated: Vec<(NaiveDate, VaultPath, String)> = found
            .into_iter()
            .filter_map(|(entry, content)| {
                let day = self.vault.journal_date(&entry.path)?;
                Some((day, entry.path, content.title))
            })
            .collect();
        dated.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        if dated.is_empty() {
            return ToolOutput::plain(format!("No journal entries from {from} to {to}."), trail);
        }
        let mut passages = Vec::with_capacity(dated.len());
        let mut days = Vec::with_capacity(dated.len());
        for (day, path, title) in dated {
            let body = match self.vault.get_note_text(&path).await {
                Ok(text) => text_below_frontmatter(&text).trim().to_string(),
                Err(e) if e.is_not_found() => continue,
                Err(e) => return ToolOutput::error(vault_message(&e), trail),
            };
            if body.is_empty() {
                continue;
            }
            passages.push(Passage {
                path,
                title,
                section: None,
                header_tail: format!(" — {day}"),
                body,
            });
            days.push(day);
        }
        let total = passages.len();
        // Room for the line that says where the rest starts.
        let (mut text, sources) = self.show_passages(String::new(), passages, JOURNAL_CUT_ROOM);
        // A cut inside the only entry left is not a cut range: `read` gives
        // the rest of that entry.
        if text.ends_with(TRUNCATED_MARKER)
            && sources.len() < total
            && let Some(last) = sources.len().checked_sub(1).map(|i| days[i])
        {
            text.push('\n');
            text.push_str(&journal_cut_note(sources.len(), total, last));
        }
        let mut reads: Vec<VaultPath> = Vec::new();
        for source in &sources {
            if !reads.contains(&source.path) {
                reads.push(source.path.clone());
            }
        }
        ToolOutput {
            text,
            sources,
            trail,
            search: None,
            reads,
        }
    }

    // ── related ──

    async fn related(&self, path: &str, limit: usize) -> ToolOutput {
        let trail = format!("Finding notes related to {path}");
        let (found, _) = match self.find_note(path).await {
            Ok(found) => found,
            Err(e) => return ToolOutput::error(e, trail),
        };
        let note = match self.vault.load_note(&found).await {
            Ok(note) => note,
            Err(e) => return ToolOutput::error(vault_message(&e), trail),
        };
        let (_, links) = note.get_chunks_and_links();
        let mut to: BTreeMap<String, String> = BTreeMap::new();
        let mut missing: BTreeSet<String> = BTreeSet::new();
        let mut seen = HashSet::new();
        for link in links {
            let LinkType::Note(target) = link.ltype else {
                continue;
            };
            if !seen.insert(target.clone()) {
                continue;
            }
            match self.vault.resolve_note_target(&target).await {
                Ok(LinkResolution::Note(e, c)) => {
                    to.insert(e.path.to_string(), c.title);
                }
                Ok(LinkResolution::Ambiguous(hits)) => {
                    for (e, c) in hits {
                        to.insert(e.path.to_string(), c.title);
                    }
                }
                Ok(LinkResolution::Missing(p)) => {
                    missing.insert(p.to_string());
                }
                Err(e) => return ToolOutput::error(vault_message(&e), trail),
            }
        }
        to.remove(&found.to_string());

        let from: BTreeMap<String, String> = match self.vault.get_backlinks(&found).await {
            Ok(hits) => hits
                .into_iter()
                .filter(|(e, _)| !e.path.is_like(&found))
                .map(|(e, c)| (e.path.to_string(), c.title))
                .collect(),
            Err(e) => return ToolOutput::error(vault_message(&e), trail),
        };

        let tags = match self.vault.get_tags(&found).await {
            Ok(tags) => tags,
            Err(e) => return ToolOutput::error(vault_message(&e), trail),
        };
        let mut shared: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for tag in &tags {
            match self.vault.notes_with_label(tag).await {
                Ok(paths) => {
                    for p in paths.into_iter().filter(|p| !p.is_like(&found)) {
                        shared
                            .entry(p.to_string())
                            .or_default()
                            .push(format!("#{tag}"));
                    }
                }
                Err(e) => return ToolOutput::error(vault_message(&e), trail),
            }
        }
        let mut shared: Vec<(String, Vec<String>)> = shared.into_iter().collect();
        shared.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));

        let list = |heading: &str, items: Vec<String>| {
            let total = items.len();
            let mut body: Vec<String> = items.into_iter().take(limit).collect();
            if body.is_empty() {
                body.push("(none)".to_string());
            } else if total > limit {
                body.push(format!("({} more)", total - limit));
            }
            format!("{heading}:\n{}", body.join("\n"))
        };
        let titled = |items: BTreeMap<String, String>| {
            items
                .into_iter()
                .map(|(p, t)| format!("{p}  {}", collapse_whitespace(&t)))
                .collect::<Vec<_>>()
        };
        let text = [
            list("Links to", titled(to)),
            list("Linked from", titled(from)),
            list(
                "Shares tags",
                shared
                    .into_iter()
                    .map(|(p, t)| format!("{p}  {}", t.join(" ")))
                    .collect(),
            ),
            list("Missing", missing.into_iter().collect()),
        ]
        .join("\n\n");
        ToolOutput::plain(text, trail)
    }

    // ── the rest ──

    async fn list_date_keys(&self) -> ToolOutput {
        let trail = "Listing date properties";
        match self.vault.date_keys().await {
            Ok(keys) if keys.is_empty() => ToolOutput::plain("No notes have a date.", trail),
            Ok(keys) => ToolOutput::plain(keys.join("\n"), trail),
            Err(e) => ToolOutput::error(vault_message(&e), trail),
        }
    }

    fn wiki_catalogue(&self, group: Option<&str>, offset: usize) -> ToolOutput {
        let trail = match group {
            Some(g) => format!("Read the wiki catalogue: {g}"),
            None => "Read the wiki catalogue".to_string(),
        };
        let Some(c) = self.catalogue else {
            return ToolOutput::error("this vault has no wiki catalogue", trail);
        };
        match catalogue::render(c, group, offset, TOOL_RESULT_CAP) {
            Ok(text) => ToolOutput::plain(text, trail),
            Err(e) => ToolOutput::error(e, trail),
        }
    }

    async fn write_card(&self, path: &str, card: Card) -> ToolOutput {
        let trail = format!("Wrote a card for {path}");
        let wanted = note_path(path);
        let Some(hash) = self.read_hashes.get(&wanted.to_string()) else {
            return ToolOutput::error(
                format!(
                    "`{path}` was not read in this turn. Read it with {READ_TOOL} first, then write its card."
                ),
                trail,
            );
        };
        match self
            .vault
            .write_card(&wanted, hash, card, self.stamp.clone())
            .await
        {
            Ok(()) => ToolOutput::plain(format!("Card saved for {wanted}."), trail),
            Err(e) => ToolOutput::error(card_error_text(&e), trail),
        }
    }
}

/// The heading paths of a note's sections, in order, each once.
fn heading_list(chunks: &[kimun_core::note::ContentChunk]) -> Vec<String> {
    let mut seen = HashSet::new();
    chunks
        .iter()
        .map(|c| breadcrumb_text(&c.breadcrumb))
        .filter(|h| !h.is_empty() && seen.insert(h.clone()))
        .collect()
}

/// The start of a note's text on one line, without frontmatter and title,
/// at most [`SNIPPET_CHARS`] characters.
fn snippet(text: &str) -> String {
    let body = text_below_frontmatter(text);
    let title = kimun_core::note::NoteDetails::get_title_from_text(text);
    // Heading marks say nothing on one line.
    let mut lines = body
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim())
        .filter(|l| !l.is_empty())
        .peekable();
    if lines.peek().is_some_and(|l| *l == title.trim()) {
        lines.next();
    }
    let flat = collapse_whitespace(&lines.collect::<Vec<_>>().join(" "));
    if flat.chars().count() > SNIPPET_CHARS {
        format!("{}…", first_chars(&flat, SNIPPET_CHARS))
    } else {
        flat
    }
}

#[cfg(test)]
mod tests {

    /// A person-edited test vault config with its index inside the folder (these
    /// modules cannot name `crate::test_support`).
    fn test_config(root: kimun_core::SystemPath) -> kimun_core::VaultConfig {
        let index = kimun_core::IndexFile::at(root.join("kimun.sqlite"));
        kimun_core::VaultConfig::new(root, index, kimun_core::EditOrigin::Person)
    }
    use super::*;
    use crate::agent::catalogue::CATALOGUE_TOOL;
    use kimun_core::{EntityKind, NoteType, SystemPath};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    async fn vault() -> (TempDir, NoteVault) {
        let dir = TempDir::new().unwrap();
        let root = SystemPath::try_absolute(dir.path()).unwrap();
        let vault = NoteVault::new(test_config(root)).await.unwrap();
        (dir, vault)
    }

    async fn note(vault: &NoteVault, path: &str, text: &str) {
        vault
            .create_note(&VaultPath::new(path), text)
            .await
            .unwrap();
    }

    fn call(name: &str, args: Value) -> ModelToolCall {
        ModelToolCall::new("id", name, args)
    }

    fn short_card() -> Value {
        json!({
            "summary": "A note about queues.",
            "keywords": ["queue", "backpressure"],
            "questions": ["Why do queues fill up?"],
            "entities": [{"name": "Kafka", "type": "technology"}],
            "note_type": "reference",
            "dates": [],
            "language": "en"
        })
    }

    #[tokio::test]
    async fn write_card_call_is_refused_when_switched_off() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\nqueues fill up\n").await;
        let mut runner = ToolRunner::new(&vault, false, false);
        runner.run(&call(READ_TOOL, json!({"path": "a"}))).await;
        let out = runner
            .run(&call(
                WRITE_CARD_TOOL,
                json!({"path": "a", "card": short_card()}),
            ))
            .await;
        assert!(out.is_error(), "{}", out.text);
        assert!(out.text.contains("unknown tool"), "{}", out.text);
    }

    /// A read result without its leading `hash:` line and the blank line
    /// after it.
    fn after_hash(text: &str) -> &str {
        let (first, rest) = text.split_once("\n\n").unwrap();
        assert!(first.starts_with("hash: "), "{text}");
        rest
    }

    #[tokio::test]
    async fn read_starts_with_the_hash_of_the_whole_text() {
        let (_d, vault) = vault().await;
        let text = "# A\nqueues fill up\n";
        note(&vault, "a.md", text).await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner.run(&call(READ_TOOL, json!({"path": "a"}))).await;
        assert!(!out.is_error(), "{}", out.text);
        let first = out.text.lines().next().unwrap();
        assert_eq!(first, format!("hash: {}", kimun_core::note_text_hash(text)));
        assert_eq!(first.len(), "hash: ".len() + 16);
        assert!(!out.text.contains("hand_edited"), "{}", out.text);
    }

    #[tokio::test]
    async fn a_raw_read_returns_the_whole_file_with_its_hash() {
        let (_d, vault) = vault().await;
        let text = "---\nstatus: draft\n---\n# A\nsee [[b]] and *this*\n";
        note(&vault, "a.md", text).await;
        let mut runner = ToolRunner::new(&vault, false, true);
        // A normal read first: the raw read is not refused as read before.
        runner.run(&call(READ_TOOL, json!({"path": "a"}))).await;
        let out = runner
            .run(&call(READ_TOOL, json!({"path": "a", "raw": true})))
            .await;
        assert!(!out.is_error(), "{}", out.text);
        assert_eq!(
            out.text,
            format!("hash: {}\n\n{text}", kimun_core::note_text_hash(text)).trim_end()
        );
        assert!(out.sources.is_empty(), "a raw read adds no [n]");
    }

    #[tokio::test]
    async fn a_raw_read_takes_no_section_and_refuses_a_long_note() {
        let (_d, vault) = vault().await;
        let filler = "word ".repeat(TOOL_RESULT_CAP / 4);
        note(&vault, "long.md", &format!("# Long\n{filler}\n")).await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(
                READ_TOOL,
                json!({"path": "long", "raw": true, "section": "Long"}),
            ))
            .await;
        assert!(out.is_error(), "{}", out.text);
        let out = runner
            .run(&call(READ_TOOL, json!({"path": "long", "raw": true})))
            .await;
        assert!(out.is_error(), "{}", out.text);
        assert!(out.text.contains("revise_note"), "{}", out.text);
    }

    fn propose_call(args: Value) -> ModelToolCall {
        call(PROPOSE_TOOL, args)
    }

    #[tokio::test]
    async fn an_overwrite_is_refused_until_the_note_was_read_raw_and_whole() {
        let (_d, vault) = vault().await;
        let text = "# A\nold\n";
        note(&vault, "a.md", text).await;
        let hash = kimun_core::note_text_hash(text);
        let args = json!({"kind": "overwrite_note", "path": "a", "text": "# A\nnew\n", "expected_hash": hash});
        let mut runner = ToolRunner::new(&vault, true, true);
        runner.run(&call(READ_TOOL, json!({"path": "a"}))).await;
        let out = runner.run(&propose_call(args.clone())).await;
        assert!(out.is_error(), "{}", out.text);
        assert!(out.text.contains("raw: true"), "{}", out.text);
        assert!(runner.proposals().is_empty());

        runner
            .run(&call(READ_TOOL, json!({"path": "/A.md", "raw": true})))
            .await;
        let out = runner.run(&propose_call(args)).await;
        assert_eq!(out.text, QUEUED_RESULT);
        assert_eq!(runner.proposals().len(), 1);
    }

    #[tokio::test]
    async fn an_overwrite_or_a_delete_without_a_hash_is_an_error_not_queued() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\nold\n").await;
        let mut runner = ToolRunner::new(&vault, true, true);
        runner
            .run(&call(READ_TOOL, json!({"path": "a", "raw": true})))
            .await;
        for args in [
            json!({"kind": "overwrite_note", "path": "a", "text": "# A\nnew\n"}),
            json!({"kind": "delete_note", "path": "a"}),
            json!({"kind": "delete_note", "path": "a", "expected_hash": "abc"}),
        ] {
            let out = runner.run(&propose_call(args.clone())).await;
            assert!(out.is_error(), "{args}: {}", out.text);
            assert!(out.text.contains("expected_hash missing"), "{}", out.text);
        }
        assert!(runner.proposals().is_empty());
        // A delete with a hash needs no raw read.
        let mut fresh = ToolRunner::new(&vault, true, true);
        let hash = kimun_core::note_text_hash("# A\nold\n");
        let out = fresh
            .run(&propose_call(
                json!({"kind": "delete_note", "path": "a", "expected_hash": hash}),
            ))
            .await;
        assert_eq!(out.text, QUEUED_RESULT);
    }

    #[tokio::test]
    async fn read_marks_a_wiki_page_edited_by_hand() {
        let (d, vault) = vault().await;
        vault.validate_and_init().await.unwrap();
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        drop(vault);
        let root = SystemPath::try_absolute(d.path()).unwrap();
        let vault = NoteVault::new(test_config(root)).await.unwrap();
        let page = VaultPath::new("wiki/w.md");
        note(&vault, "wiki/w.md", "---\ntype: Topic\n---\n# W\nbees\n").await;
        // An Ask action stamps the page with the hash of its body.
        vault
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
        let stamped = vault.get_note_text(&page).await.unwrap();
        vault
            .save_note(&page, format!("{stamped}Added by hand.\n"))
            .await
            .unwrap();
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(READ_TOOL, json!({"path": "wiki/w"})))
            .await;
        let second = out.text.lines().nth(1).unwrap();
        assert_eq!(second, "hand_edited: true", "{}", out.text);
    }

    #[test]
    fn a_failed_card_file_write_says_the_card_was_not_written() {
        let err = CardError::Io(kimun_core::error::FSError::ReadFileError(
            std::io::Error::other("disk full"),
        ));
        assert_eq!(
            card_error_text(&err),
            "Could not write the card: IO Error: disk full"
        );
    }

    #[tokio::test]
    async fn search_tool_reports_matched_by_and_weak() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# Alpha\nkafka flow control\n").await;
        note(&vault, "b.md", "# Beta\nkafka only\n").await;
        note(&vault, "c.md", "# Gamma\nflow only\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(SEARCH_TOOL, json!({"queries": ["kafka", "flow"]})))
            .await;
        assert!(!out.is_error(), "{}", out.text);
        let mut lines = out.text.lines();
        let header = lines.next().unwrap();
        assert!(header.contains("total_hits: 3"), "{header}");
        assert!(header.contains("weak: "), "{header}");
        let first = lines.next().unwrap();
        assert!(first.starts_with("[1] /a.md  Alpha"), "{first}");
        assert!(first.contains("matched_by: q1, q2"), "{first}");
        assert!(
            first.contains("— no card, snippet: ") && first.contains("kafka flow control"),
            "snippet: {first}"
        );
        assert_eq!(out.sources.len(), 3);
        assert_eq!(out.sources[0].n, 1);

        // One query: the weak flag is left out, and a hit shown before keeps its number.
        let out = runner
            .run(&call(SEARCH_TOOL, json!({"queries": ["gamma"]})))
            .await;
        assert!(
            !out.text.lines().next().unwrap().contains("weak"),
            "{}",
            out.text
        );
        let c = runner
            .sources()
            .list()
            .iter()
            .find(|s| s.path.to_string() == "/c.md")
            .unwrap()
            .n;
        assert_eq!(out.sources[0].n, c);
        assert!(out.text.contains(&format!("[{c}] /c.md")), "{}", out.text);
        assert_eq!(runner.sources().list().len(), 3);
    }

    #[tokio::test]
    async fn search_hit_shows_the_card_summary() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# Alpha\nkafka flow control\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        runner.run(&call(READ_TOOL, json!({"path": "a"}))).await;
        let out = runner
            .run(&call(
                WRITE_CARD_TOOL,
                json!({"path": "a", "card": short_card()}),
            ))
            .await;
        assert!(!out.is_error(), "{}", out.text);
        let out = runner
            .run(&call(SEARCH_TOOL, json!({"queries": ["kafka"]})))
            .await;
        assert!(
            out.text.contains("— card: A note about queues."),
            "{}",
            out.text
        );
        assert!(!out.text.contains("no card"), "{}", out.text);
    }

    #[tokio::test]
    async fn search_hit_of_an_edited_note_says_no_card() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# Alpha\nkafka flow control\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        runner.run(&call(READ_TOOL, json!({"path": "a"}))).await;
        let out = runner
            .run(&call(
                WRITE_CARD_TOOL,
                json!({"path": "a", "card": short_card()}),
            ))
            .await;
        assert!(!out.is_error(), "{}", out.text);
        vault
            .save_note(
                &VaultPath::new("a.md"),
                "# Alpha\nkafka flow control, edited\n",
            )
            .await
            .unwrap();
        let out = runner
            .run(&call(SEARCH_TOOL, json!({"queries": ["kafka"]})))
            .await;
        assert!(out.text.contains("— no card"), "{}", out.text);
        assert!(!out.text.contains("card: How the service"), "{}", out.text);
    }

    #[tokio::test]
    async fn search_hit_of_a_plain_note_with_a_description_says_no_card() {
        let (d, vault) = vault().await;
        note(
            &vault,
            "w.md",
            "---\ndescription: Page summary\n---\n# W\nkafka flow control\n",
        )
        .await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(SEARCH_TOOL, json!({"queries": ["kafka"]})))
            .await;
        assert!(out.text.contains("— no card"), "{}", out.text);
        assert!(!out.text.contains("card: Page summary"), "{}", out.text);

        // A stale card file does not bring the description back.
        let mut card = short_card();
        card["summary"] = json!("Stale card summary.");
        let file = serde_json::json!({
            "source_path": "/w.md",
            "source_hash": "0000000000000000",
            "prompt_version": kimun_core::CARD_PROMPT_VERSION,
            "model": "m",
            "generated_at": "2026-12-01T10:00:00Z",
            "generated_by": "t",
            "card": card,
        });
        let file_path = d.path().join(".kimun").join("cards").join("w.md.json");
        std::fs::create_dir_all(file_path.parent().unwrap()).unwrap();
        std::fs::write(&file_path, file.to_string()).unwrap();
        assert!(matches!(
            vault
                .card_status(&VaultPath::note_path_from("/w"))
                .await
                .unwrap(),
            kimun_core::CardStatus::Stale(_)
        ));
        let out = runner
            .run(&call(SEARCH_TOOL, json!({"queries": ["kafka"]})))
            .await;
        assert!(out.text.contains("— no card"), "{}", out.text);
        assert!(!out.text.contains("card: Page summary"), "{}", out.text);
    }

    #[tokio::test]
    async fn search_hit_of_a_wiki_page_shows_its_description() {
        let (d, vault) = vault().await;
        vault.validate_and_init().await.unwrap();
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        // The index learns the wiki layout when the vault opens.
        drop(vault);
        let root = SystemPath::try_absolute(d.path()).unwrap();
        let vault = NoteVault::new(test_config(root)).await.unwrap();
        note(
            &vault,
            "wiki/w.md",
            "---\ndescription: The wiki  gist.\n---\n# W\nkafka flow control\n",
        )
        .await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(SEARCH_TOOL, json!({"queries": ["kafka"]})))
            .await;
        assert!(out.text.contains("— card: The wiki gist."), "{}", out.text);
        assert!(!out.text.contains("no card"), "{}", out.text);
    }

    #[tokio::test]
    async fn search_hit_says_no_card_only_for_notes_that_take_a_card_file() {
        let (d, vault) = vault().await;
        vault.validate_and_init().await.unwrap();
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        // The index learns the wiki layout when the vault opens.
        drop(vault);
        let root = SystemPath::try_absolute(d.path()).unwrap();
        let vault = NoteVault::new(test_config(root)).await.unwrap();
        // Wiki init made the index and log notes, so the test overwrites them.
        for (path, text) in [
            ("wiki/index.md", "# Index\nkafka index entry\n"),
            ("wiki/log.md", "# Log\nkafka log entry\n"),
        ] {
            vault.save_note(&VaultPath::new(path), text).await.unwrap();
        }
        note(&vault, "wiki/bare.md", "# Bare\nkafka bare page\n").await;
        note(
            &vault,
            "wiki/described.md",
            "---\ndescription: The wiki gist.\n---\n# Described\nkafka described page\n",
        )
        .await;
        note(&vault, "plain.md", "# Plain\nkafka plain note\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(SEARCH_TOOL, json!({"queries": ["kafka"]})))
            .await;
        let line_of = |path: &str| -> String {
            out.text
                .lines()
                .find(|l| l.contains(&format!("] {path}  ")))
                .unwrap_or_else(|| panic!("no hit for {path}: {}", out.text))
                .to_string()
        };
        // Core refuses a card file for the reserved notes and for wiki
        // pages, so the label must not ask for one. The snippet stays.
        for (path, words) in [
            ("/wiki/index.md", "kafka index entry"),
            ("/wiki/log.md", "kafka log entry"),
            ("/wiki/bare.md", "kafka bare page"),
        ] {
            let line = line_of(path);
            assert!(!line.contains("no card"), "{line}");
            assert!(line.contains("— snippet: "), "{line}");
            assert!(line.contains(words), "{line}");
        }
        let line = line_of("/wiki/described.md");
        assert!(line.contains("— card: The wiki gist."), "{line}");
        let line = line_of("/plain.md");
        assert!(line.contains("— no card, snippet: "), "{line}");
        assert!(line.contains("kafka plain note"), "{line}");
    }

    #[tokio::test]
    async fn ninth_read_is_refused_with_budget_text() {
        let (_d, vault) = vault().await;
        for i in 0..9 {
            note(
                &vault,
                &format!("n{i}.md"),
                &format!("# Note {i}\nbody {i}\n"),
            )
            .await;
        }
        let mut runner = ToolRunner::new(&vault, false, true);
        for i in 0..8 {
            let out = runner
                .run(&call(READ_TOOL, json!({"path": format!("n{i}")})))
                .await;
            assert!(!out.is_error(), "{}", out.text);
            assert!(out.text.contains(&format!("body {i}")), "{}", out.text);
        }
        let out = runner.run(&call(READ_TOOL, json!({"path": "n8"}))).await;
        assert_eq!(out.text, READS_SPENT);
        assert!(!out.is_error());
        assert_eq!(runner.budget().reads(), 8);
        // Searching still works.
        let out = runner
            .run(&call(SEARCH_TOOL, json!({"queries": ["body"]})))
            .await;
        assert!(out.text.starts_with("total_hits"), "{}", out.text);
    }

    #[test]
    fn tool_char_budget_refuses_every_reading_call() {
        let mut budget = Budget::default();
        let search = ToolCall::Search {
            queries: vec!["x".into()],
            limit: 10,
        };
        assert_eq!(budget.refusal(&search), None);
        budget.charge(&search, &ToolOutput::plain("x".repeat(MAX_TOOL_CHARS), ""));
        assert_eq!(budget.refusal(&search).as_deref(), Some(OUTPUT_SPENT));
        assert_eq!(
            budget.refusal(&ToolCall::ListDateKeys).as_deref(),
            Some(OUTPUT_SPENT)
        );
        assert_eq!(
            budget.refusal(&ToolCall::Propose(Proposal::StampSources)),
            None
        );
    }

    #[test]
    fn the_read_refusal_names_the_turns_limit() {
        assert_eq!(reads_spent(usize::from(MAX_READS)), READS_SPENT);
        assert!(reads_spent(40).contains("(40 per turn)"));
        let mut budget = Budget::new(Limits::TASK);
        for _ in 0..Limits::TASK.rounds {
            assert!(budget.start_round());
        }
        assert!(!budget.start_round());
    }

    #[test]
    fn rounds_stop_at_the_cap() {
        let mut budget = Budget::default();
        for _ in 0..MAX_TOOL_ROUNDS {
            assert!(budget.start_round());
        }
        assert!(!budget.start_round());
        assert_eq!(budget.rounds(), MAX_TOOL_ROUNDS);
    }

    #[tokio::test]
    async fn tool_output_cap_truncates() {
        let (_d, vault) = vault().await;
        let body = "word ".repeat(5_000);
        note(&vault, "big.md", &format!("# Big\n{body}\n")).await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner.run(&call(READ_TOOL, json!({"path": "big"}))).await;
        assert!(!out.is_error(), "{}", out.text);
        assert!(
            out.text.ends_with(TRUNCATED_MARKER),
            "{}",
            &out.text[out.text.len() - 50..]
        );
        assert!(out.text.chars().count() <= TOOL_RESULT_CAP + TRUNCATED_MARKER.len() + 1);
        assert_eq!(out.sources.len(), 1);
        assert!(out.sources[0].excerpt.chars().count() < body.len());
        assert_eq!(runner.budget().tool_chars(), out.text.chars().count());
    }

    #[tokio::test]
    async fn second_read_says_already_read() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\n## One\nfirst\n## Two\nsecond\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let first = runner.run(&call(READ_TOOL, json!({"path": "a"}))).await;
        assert!(first.text.contains("second"), "{}", first.text);
        let again = runner.run(&call(READ_TOOL, json!({"path": "/A.md"}))).await;
        assert!(again.text.starts_with(ALREADY_READ), "{}", again.text);
        assert!(!again.is_error());
        // A section of a note read whole is read too.
        let part = runner
            .run(&call(READ_TOOL, json!({"path": "a", "section": "Two"})))
            .await;
        assert!(part.text.starts_with(ALREADY_READ), "{}", part.text);
        assert_eq!(runner.budget().reads(), 1);
    }

    #[tokio::test]
    async fn a_section_read_shows_only_that_section() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\n## One\nfirst\n## Two\nsecond\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(READ_TOOL, json!({"path": "a", "section": "two"})))
            .await;
        assert!(
            out.text.contains("second") && !out.text.contains("first"),
            "{}",
            out.text
        );
        assert!(
            after_hash(&out.text).starts_with("[1] /a.md — \"A › Two\""),
            "{}",
            out.text
        );
        assert_eq!(out.sources[0].section.as_deref(), Some("A › Two"));
        let missing = runner
            .run(&call(READ_TOOL, json!({"path": "a", "section": "three"})))
            .await;
        assert!(missing.is_error(), "{}", missing.text);
        assert!(missing.text.contains("A › One"), "{}", missing.text);
    }

    #[tokio::test]
    async fn a_parent_section_read_takes_its_subsections_as_mcp_does() {
        let (_d, vault) = vault().await;
        note(
            &vault,
            "a.md",
            "# Title\n\n## Alpha\n\ntext of alpha\n\n## Beta\n\ntext of beta\n",
        )
        .await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(READ_TOOL, json!({"path": "a", "section": "Title"})))
            .await;
        assert!(!out.is_error(), "{}", out.text);
        assert!(out.text.contains("text of alpha"), "{}", out.text);
        assert!(out.text.contains("text of beta"), "{}", out.text);
        let out = runner
            .run(&call(
                READ_TOOL,
                json!({"path": "a", "section": "title > ALPHA"}),
            ))
            .await;
        assert!(!out.is_error(), "{}", out.text);
        assert!(out.text.contains("text of alpha"), "{}", out.text);
        assert!(!out.text.contains("text of beta"), "{}", out.text);
        let out = runner
            .run(&call(
                READ_TOOL,
                json!({"path": "a", "section": "Alpha > Beta"}),
            ))
            .await;
        assert!(out.is_error(), "{}", out.text);
    }

    #[tokio::test]
    async fn write_card_without_read_is_refused() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\nqueues fill up\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(
                WRITE_CARD_TOOL,
                json!({"path": "a", "card": short_card()}),
            ))
            .await;
        assert!(out.is_error(), "{}", out.text);
        assert!(out.text.contains("was not read"), "{}", out.text);
        assert!(
            vault
                .read_card(&VaultPath::new("a.md"))
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn write_card_after_read_writes_the_file() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\nqueues fill up\n").await;
        let mut runner = ToolRunner::new(&vault, false, true).with_card_stamp(CardStamp {
            model: "test-model".into(),
            generated_by: "kimun-test".into(),
        });
        runner.run(&call(READ_TOOL, json!({"path": "A"}))).await;
        let out = runner
            .run(&call(
                WRITE_CARD_TOOL,
                json!({"path": "a.md", "card": short_card()}),
            ))
            .await;
        assert!(!out.is_error(), "{}", out.text);
        let file = vault
            .read_card(&VaultPath::new("a.md"))
            .await
            .unwrap()
            .expect("the card file");
        assert_eq!(file.card.summary, "A note about queues.");
        assert_eq!(file.card.note_type, NoteType::Reference);
        assert_eq!(file.card.entities[0].kind, EntityKind::Technology);
        assert_eq!(file.model, "test-model");
    }

    #[tokio::test]
    async fn agent_write_card_stale_text_matches_mcp() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\nqueues fill up\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        runner.run(&call(READ_TOOL, json!({"path": "a"}))).await;
        vault
            .save_note(&VaultPath::new("a.md"), "# A\nchanged\n")
            .await
            .unwrap();
        let out = runner
            .run(&call(
                WRITE_CARD_TOOL,
                json!({"path": "a", "card": short_card()}),
            ))
            .await;
        assert!(out.is_error(), "{}", out.text);
        assert!(
            out.text
                .ends_with("The note changed since you read it; read it again and retry."),
            "{}",
            out.text
        );
    }

    #[tokio::test]
    async fn write_card_after_the_note_changed_is_stale() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\nqueues fill up\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        runner.run(&call(READ_TOOL, json!({"path": "a"}))).await;
        vault
            .save_note(&VaultPath::new("a.md"), "# A\nchanged\n")
            .await
            .unwrap();
        let out = runner
            .run(&call(
                WRITE_CARD_TOOL,
                json!({"path": "a", "card": short_card()}),
            ))
            .await;
        assert!(
            out.is_error() && out.text.contains("changed"),
            "{}",
            out.text
        );
    }

    #[tokio::test]
    async fn duplicate_check_takes_the_first_heading_by_the_core_rule() {
        let (_d, vault) = vault().await;
        let create = Proposal::CreateNote {
            path: "zebra".to_string(),
            text: "#beekeeping\n# Hive notes\nbody\n".to_string(),
            zone: None,
            source: Some("interview".to_string()),
            checked_for_duplicates: false,
        };
        // `#beekeeping` is no heading, so the first heading is `Hive notes`.
        let mut runner = ToolRunner::new(&vault, false, true).with_duplicate_check(true);
        runner.searched = vec![plain_words("beekeeping")];
        assert!(runner.unchecked_create(&create).await.is_some());
        runner.searched = vec![plain_words("hive notes")];
        assert!(runner.unchecked_create(&create).await.is_none());
    }

    #[tokio::test]
    async fn long_note_read_returns_headings_first() {
        let (_d, vault) = vault().await;
        let filler = "lorem ipsum ".repeat(600);
        let text = format!("# Guide\nintro\n## Setup\n{filler}\n## Usage\n{filler}\n");
        note(&vault, "guide.md", &text).await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner.run(&call(READ_TOOL, json!({"path": "guide"}))).await;
        assert!(!out.is_error(), "{}", out.text);
        let headings_at = out.text.find("- Guide › Setup").expect("heading list");
        assert!(out.text.contains("- Guide › Usage"), "{}", &out.text[..400]);
        let first_passage = out.text.find("[1] ").expect("a passage");
        assert!(headings_at < first_passage, "{}", &out.text[..400]);
        assert!(
            after_hash(&out.text).starts_with("This note is long"),
            "{}",
            &out.text[..200]
        );
        // The section a long note offers can then be read.
        let part = runner
            .run(&call(
                READ_TOOL,
                json!({"path": "guide", "section": "Usage"}),
            ))
            .await;
        assert!(!part.text.starts_with(ALREADY_READ), "{}", part.text);
        assert!(
            after_hash(&part.text).starts_with("[3] /guide.md — \"Guide › Usage\""),
            "{}",
            &part.text[..80]
        );
    }

    #[tokio::test]
    async fn journal_lists_entries_oldest_first() {
        let (_d, vault) = vault().await;
        note(
            &vault,
            "/journal/2026-11-21.md",
            "# 2026-11-21\nsecond day\n",
        )
        .await;
        note(
            &vault,
            "/journal/2026-11-20.md",
            "# 2026-11-20\nfirst day\n",
        )
        .await;
        note(
            &vault,
            "/journal/2026-10-01.md",
            "# 2026-10-01\nout of range\n",
        )
        .await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(
                JOURNAL_TOOL,
                json!({"from": "2026-11-01", "to": "2026-11-30"}),
            ))
            .await;
        assert!(!out.is_error(), "{}", out.text);
        let first = out.text.find("first day").unwrap();
        let second = out.text.find("second day").unwrap();
        assert!(first < second, "{}", out.text);
        assert!(!out.text.contains("out of range"));
        assert!(
            out.text
                .starts_with("[1] /journal/2026-11-20.md — 2026-11-20"),
            "{}",
            out.text
        );
        let swapped = runner
            .run(&call(
                JOURNAL_TOOL,
                json!({"from": "2026-11-30", "to": "2026-11-01"}),
            ))
            .await;
        assert!(swapped.is_error());
    }

    #[tokio::test]
    async fn a_cut_journal_range_says_where_to_continue() {
        let (_d, vault) = vault().await;
        // Each entry fills about a third of the result, so three days fit
        // and the rest is cut.
        let body = "word ".repeat(TOOL_RESULT_CAP / 15);
        for day in 1..=6 {
            note(
                &vault,
                &format!("/journal/2026-11-0{day}.md"),
                &format!(
                    "# 2026-11-0{day}
{body}
"
                ),
            )
            .await;
        }
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(
                JOURNAL_TOOL,
                json!({"from": "2026-11-01", "to": "2026-11-30"}),
            ))
            .await;
        assert!(!out.is_error(), "{}", out.text);
        let shown = out.sources.len();
        assert!((1..6).contains(&shown), "{shown}");
        let expected = format!(
            "Shown {shown} of 6 entries, through 2026-11-0{shown}. \
             Call journal again with from = 2026-11-0{} for the rest.",
            shown + 1
        );
        assert!(out.text.ends_with(&expected), "{}", out.text);
    }

    #[test]
    fn a_cut_note_at_the_end_of_a_month_names_the_next_day() {
        let last = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let widest = journal_cut_note(usize::MAX, usize::MAX, last);
        assert!(widest.chars().count() < JOURNAL_CUT_ROOM, "{widest}");
        assert_eq!(
            journal_cut_note(2, 9, last),
            "Shown 2 of 9 entries, through 2026-11-30. \
             Call journal again with from = 2026-12-01 for the rest."
        );
    }

    #[test]
    fn embedding_lists_are_labelled_apart_from_the_queries() {
        assert_eq!(matched_label(&MatchedBy::Query(0)), "q1");
        assert_eq!(matched_label(&MatchedBy::Query(1)), "q2");
        assert_eq!(matched_label(&MatchedBy::Embedding(0)), "e1");
        assert_eq!(matched_label(&MatchedBy::Embedding(1)), "e2");
    }

    #[tokio::test]
    async fn related_lists_links_backlinks_and_shared_tags() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\nsee [[b]] and [[nowhere]] #queue\n").await;
        note(&vault, "b.md", "# B\nnothing\n").await;
        note(&vault, "c.md", "# C\nback to [[a]]\n").await;
        note(&vault, "d.md", "# D\nalso #queue\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner.run(&call(RELATED_TOOL, json!({"path": "a"}))).await;
        assert!(!out.is_error(), "{}", out.text);
        assert!(out.text.contains("Links to:\n/b.md  B"), "{}", out.text);
        assert!(out.text.contains("Linked from:\n/c.md  C"), "{}", out.text);
        assert!(
            out.text.contains("Shares tags:\n/d.md  #queue"),
            "{}",
            out.text
        );
        assert!(out.text.contains("Missing:\n/nowhere.md"), "{}", out.text);
    }

    #[tokio::test]
    async fn propose_action_is_queued_only_when_offered() {
        let (_d, vault) = vault().await;
        let args = json!({"kind": "create_note", "path": "x.md", "text": "hi"});
        let mut off = ToolRunner::new(&vault, false, true);
        assert!(off.run(&call(PROPOSE_TOOL, args.clone())).await.is_error());
        let mut on = ToolRunner::new(&vault, true, true);
        let out = on.run(&call(PROPOSE_TOOL, args)).await;
        assert_eq!(out.text, QUEUED_RESULT);
        assert_eq!(on.proposals().len(), 1);
    }

    #[tokio::test]
    async fn a_zone_hint_is_kept_and_an_empty_or_unknown_one_is_not_an_error() {
        let (_d, vault) = vault().await;
        let mut runner = ToolRunner::new(&vault, true, true);
        for zone in ["wiki", "general", "", "attic"] {
            let path = format!("x-{zone}.md");
            let args = json!({"kind": "create_note", "path": path, "text": "hi", "zone": zone});
            let out = runner.run(&call(PROPOSE_TOOL, args)).await;
            assert_eq!(out.text, QUEUED_RESULT, "{zone}");
        }
        let zones: Vec<Option<String>> = runner
            .proposals()
            .iter()
            .map(|p| match p {
                Proposal::CreateNote { zone, .. } => zone.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(zones[0].as_deref(), Some("wiki"));
        assert_eq!(zones[1].as_deref(), Some("general"));
    }

    #[tokio::test]
    async fn malformed_calls_come_back_as_errors() {
        let (_d, vault) = vault().await;
        let mut runner = ToolRunner::new(&vault, false, true);
        for (name, args) in [
            (SEARCH_TOOL, json!({})),
            (SEARCH_TOOL, json!({"queries": []})),
            (READ_TOOL, Value::String("{not json".into())),
            ("nope", json!({})),
            (WRITE_CARD_TOOL, json!({"path": "a"})),
        ] {
            let out = runner.run(&call(name, args)).await;
            assert!(out.is_error(), "{name}: {}", out.text);
        }
        let many: Vec<String> = (0..11).map(|i| format!("q{i}")).collect();
        assert!(parse_call(SEARCH_TOOL, &json!({"queries": many})).is_err());
    }

    #[tokio::test]
    async fn wiki_catalogue_needs_a_catalogue() {
        let (_d, vault) = vault().await;
        let mut runner = ToolRunner::new(&vault, false, true);
        assert!(
            runner
                .run(&call(CATALOGUE_TOOL, json!({})))
                .await
                .is_error()
        );
        let c = Catalogue {
            entries: vec![kimun_core::CatalogueEntry {
                path: VaultPath::new("wiki/bees"),
                group: VaultPath::new("wiki"),
                title: "Bees".into(),
                description: None,
                page_type: None,
            }],
            groups: vec![],
            total: 1,
        };
        let mut runner = ToolRunner::new(&vault, false, true).with_catalogue(Some(&c));
        let out = runner.run(&call(CATALOGUE_TOOL, json!({}))).await;
        assert_eq!(out.text, "wiki/bees  Bees");
    }

    #[tokio::test]
    async fn repeated_journal_call_keeps_citation_numbers() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\nalpha\n").await;
        let long = "day words ".repeat(2_000);
        note(
            &vault,
            "/journal/2026-11-20.md",
            &format!("# 2026-11-20\n{long}\n"),
        )
        .await;
        let mut runner = ToolRunner::new(&vault, false, true);
        // One source first, so a wrong number would be 2 or 3, not 1.
        runner
            .run(&call(SEARCH_TOOL, json!({"queries": ["alpha"]})))
            .await;
        let args = json!({"from": "2026-11-01", "to": "2026-11-30"});
        let first = runner.run(&call(JOURNAL_TOOL, args.clone())).await;
        let again = runner.run(&call(JOURNAL_TOOL, args)).await;
        assert!(first.text.ends_with(TRUNCATED_MARKER), "the entry is cut");
        assert_eq!(first.sources.len(), 1);
        assert_eq!(first.sources[0].n, 2);
        assert_eq!(again.sources[0].n, 2);
        assert!(
            again.text.starts_with("[2] /journal/2026-11-20.md"),
            "{}",
            &again.text[..60]
        );
        assert_eq!(runner.sources().list().len(), 2);
    }

    #[tokio::test]
    async fn search_header_counts_the_lines_shown() {
        let (_d, vault) = vault().await;
        let title = "t".repeat(1_500);
        for i in 0..12 {
            note(
                &vault,
                &format!("n{i}.md"),
                &format!("# {title}{i}\nshared word\n"),
            )
            .await;
        }
        let mut runner = ToolRunner::new(&vault, false, true);
        let out = runner
            .run(&call(
                SEARCH_TOOL,
                json!({"queries": ["shared"], "limit": 12}),
            ))
            .await;
        assert!(
            out.text.ends_with(TRUNCATED_MARKER),
            "the cap cuts the list"
        );
        let shown = out.sources.len();
        assert!(shown < 12);
        assert!(
            out.text
                .starts_with(&format!("total_hits: 12, shown: {shown}\n")),
            "{}",
            &out.text[..40]
        );
        assert!(out.text.chars().count() <= TOOL_RESULT_CAP + TRUNCATED_MARKER.len() + 1);
    }

    #[tokio::test]
    async fn a_note_edited_after_the_first_read_gets_a_stale_card() {
        let (_d, vault) = vault().await;
        note(&vault, "a.md", "# A\n## One\nfirst\n## Two\nsecond\n").await;
        let mut runner = ToolRunner::new(&vault, false, true);
        runner
            .run(&call(READ_TOOL, json!({"path": "a", "section": "One"})))
            .await;
        vault
            .save_note(
                &VaultPath::new("a.md"),
                "# A\n## One\nfirst\n## Two\nchanged\n",
            )
            .await
            .unwrap();
        runner
            .run(&call(READ_TOOL, json!({"path": "a", "section": "Two"})))
            .await;
        let out = runner
            .run(&call(
                WRITE_CARD_TOOL,
                json!({"path": "a", "card": short_card()}),
            ))
            .await;
        assert!(
            out.is_error() && out.text.contains("changed"),
            "{}",
            out.text
        );
    }
}
