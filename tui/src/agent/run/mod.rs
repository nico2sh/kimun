//! The answer loop of an ask (design/adr/0065, design/adr/0071), on the
//! local index.
//!
//! The first search always runs on its own: one `search` call with the
//! question as its only variant. The model then reads the question with
//! those results and may call the tools of [`super::tools`] for at most
//! [`MAX_TOOL_ROUNDS`] rounds before it must answer. Every passage the model
//! reads gets one number in a single list, so each `[n]` citation points into
//! the sources of the answer. A model or endpoint that cannot call tools, or
//! a loop that fails, gets one `chat` call with no tools over what was
//! gathered.

use chrono::NaiveDate;
use kimun_core::nfs::VaultPath;
use kimun_core::{CardStamp, NoteVault, WikiDeclarationKey};
use serde_json::json;

use super::catalogue::{CATALOGUE_TOOL, Catalogue};
use super::citations;
use super::context::{VaultContext, group_thousands};
use super::llm::{
    CUT_CALL_ERROR, ChatMessage, LlmClient, LlmError, ModelReply, ModelToolCall, ToolSpec, Usage,
};
use super::prompt::{
    AskKind, FirstSearch, PromptParts, fallback_message, fallback_system, first_message,
    results_block, system_prompt_for, task_note,
};
use super::proposal::{self, Proposal};
use super::sources::AgentSource;
use super::text::first_line;
use super::tools::{
    Budget, PROPOSE_TOOL, SEARCH_TOOL, ToolCall, ToolOutput, ToolRunner, parse_call, tool_specs,
};

mod state;

use state::{LoopState, Offer};

pub use super::prompt::MODEL_ONLY_LABEL;
/// Tool rounds the model gets before it must answer with what it has.
pub use super::tools::MAX_TOOL_ROUNDS;

/// Tool calls run from one model turn. The extra calls get
/// an error result and do not run.
pub const MAX_CALLS_PER_ROUND: usize = 4;

/// The estimated prompt size, in tokens, at which the loop stops offering
/// tools and asks for the answer.
pub const MAX_PROMPT_TOKENS: usize = 90_000;

/// Continuations one user message can start: after a confirmed group runs,
/// Ask asks the model again with the results ([`AskInput::prior_results`]).
/// After this many, no further continuation starts on its own and the
/// answer is whatever the model said last. A turn limit, like the ones above.
pub const MAX_CONTINUATIONS: u8 = 3;

/// The limits of one turn: tool rounds, `read` calls, characters of tool
/// output, and the estimated prompt size at which the loop asks for the
/// answer. A chat turn has [`Limits::CHAT`]. A task (CONTEXT.md: **Task
/// mode**) has [`Limits::TASK`], once the user approved its estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub rounds: usize,
    pub reads: usize,
    pub tool_chars: usize,
    pub prompt_tokens: usize,
}

impl Limits {
    /// The limits of a chat turn: the constants Ask has always had.
    pub const CHAT: Limits = Limits {
        rounds: MAX_TOOL_ROUNDS as usize,
        reads: super::tools::MAX_READS as usize,
        tool_chars: super::tools::MAX_TOOL_CHARS,
        prompt_tokens: MAX_PROMPT_TOKENS,
    };

    /// The limits of a task the user approved.
    pub const TASK: Limits = Limits {
        rounds: 24,
        reads: 40,
        tool_chars: 960_000,
        prompt_tokens: 180_000,
    };

    /// Whether these limits are raised over [`Limits::CHAT`]: such a turn
    /// hears of its budget in the system prompt and says when a limit
    /// stopped it.
    pub fn raised(&self) -> bool {
        *self != Limits::CHAT
    }
}

/// A limit the turn reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitHit {
    /// The tool rounds were spent.
    Rounds,
    /// A `read` was refused: the reads were spent.
    Reads,
    /// A call was refused: the tool output was spent.
    ToolChars,
    /// The prompt grew to the size limit.
    PromptTokens,
}

impl LimitHit {
    /// The limit in plain words, with its number from `limits`.
    fn words(self, limits: &Limits) -> String {
        match self {
            LimitHit::Rounds => format!("{} tool rounds", limits.rounds),
            LimitHit::Reads => format!("{} read calls", limits.reads),
            LimitHit::ToolChars => format!(
                "{} characters of tool results",
                group_thousands(limits.tool_chars)
            ),
            LimitHit::PromptTokens => format!(
                "{} tokens in one request",
                group_thousands(limits.prompt_tokens)
            ),
        }
    }
}

/// `n` with the noun: `1 search`, `2 searches`.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What a task says after its answer when a limit stopped it: which limit,
/// what it did so far, and how to go on. Empty when no limit was reached.
pub fn task_stop_notice(
    hits: &[LimitHit],
    limits: &Limits,
    searches: usize,
    reads: usize,
) -> String {
    if hits.is_empty() {
        return String::new();
    }
    let names: Vec<String> = hits.iter().map(|h| h.words(limits)).collect();
    let which = match names.as_slice() {
        [one] => format!("its limit of {one}"),
        [rest @ .., last] => format!("its limits of {} and {last}", rest.join(", ")),
        [] => unreachable!("hits is not empty"),
    };
    format!(
        "This task stopped at {which}. So far it ran {} and read {}. To go on, start another task with what is left to do.",
        count(searches, "search", "searches"),
        count(reads, "note", "notes"),
    )
}

/// The result of one item of a confirmed Action group, as the next round of
/// the model reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionResult {
    /// The short label the card shows: the kind and the vault path of the
    /// note, never a path on the computer. It can hold note text, so the
    /// prompt gives it as data.
    pub label: String,
    pub outcome: ActionOutcome,
}

/// What happened to one item of a confirmed group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionOutcome {
    Done,
    /// The item found its work already done.
    DoneAlready,
    /// The item ran and failed, with the message.
    Failed(String),
    /// The item did not run: an earlier item failed (a group stops at its
    /// first failure), or the user unticked it.
    NotRun,
}

/// What the loop tells the model when a cap is reached.
pub const BUDGET_TEXT: &str = "Budget reached. Answer with what you have.";

/// Put before the answer when no note was gathered.
pub const NO_MATCH_NOTICE: &str =
    "No notes matched this question. The answer below comes from the model, not from your notes.";

/// Put before the answer when notes were gathered but the answer cites none
/// of them.
pub const NO_CITATION_NOTICE: &str =
    "This answer cites none of your notes. Treat it as coming from the model, not from your notes.";

const FIRST_SEARCH_STEP: &str = "Searching your notes";
const SKIPPED_STEP: &str = "Tool loop skipped: single-pass answer";
const PROVIDER_ERROR_STEP: &str = "Tool loop stopped: provider error";
const MALFORMED_STEP: &str = "Tool loop stopped: the model sent malformed tool calls";
const CAP_STEP: &str = "Tool loop stopped: step limit reached";
const PROMPT_CAP_STEP: &str = "Prompt size limit reached: answering with what was gathered";
const RETRY_FIRST_SEARCH_STEP: &str = "Single-pass answer retried with the first search only";

/// Malformed calls in a row that end the loop.
const MALFORMED_LIMIT: usize = 2;

/// The result of a call over [`MAX_CALLS_PER_ROUND`].
fn dropped_call_result() -> String {
    format!(
        "error: too many tool calls in one turn (limit {MAX_CALLS_PER_ROUND}); this call was not run"
    )
}

/// What the loop says to a model that answered an ingest or lint request with
/// text only. The model can still say that no change is needed.
const PROPOSE_AGAIN: &str = "You did not call propose_action. Call it now for each change that this request calls for, or say in one sentence that no change is needed. Do not describe a change that you did not queue.";

/// Rounds a lint or ingest run gets after [`MAX_TOOL_ROUNDS`], with
/// `propose_action` as the only tool.
const CLOSING_ROUNDS: usize = 4;
const CLOSED_READ_RESULT: &str = "error: reading is closed for this turn. Call propose_action for each fix, or write your answer.";

/// Who the cards of the in-app agent are stamped with.
const CARD_GENERATED_BY: &str = "kimun:app";

/// Most characters of a model error line that go to the log.
const ERROR_LOG_CHARS: usize = 200;

/// One ask: the question and what comes with it.
#[derive(Clone, Copy)]
pub struct AskInput<'a> {
    pub question: &'a str,
    /// The full text of each block pasted with the question, in order. The
    /// user message gives them after the question, as data.
    pub pasted: &'a [String],
    /// The earlier turns as `(question, answer)`, oldest first.
    pub history: &'a [(String, String)],
    pub today: NaiveDate,
    /// The model of the LLM settings, stamped on the cards this turn writes.
    pub model: &'a str,
    /// The wiki facts and the folder tree of the vault. Capped again here.
    pub vault_context: Option<&'a VaultContext>,
    /// The model may call `propose_action`.
    pub allow_actions: bool,
    /// A question, or a lint or ingest run with its report or source. The
    /// report and the source are capped again here.
    pub kind: AskKind<'a>,
    /// `None` reads the switch in `.kimun/retrieval.toml`; `Some(false)`
    /// offers no `write_card` whatever the file says (an evaluation run must
    /// not write into the vault under test).
    pub write_cards: Option<bool>,
    /// The results of the last confirmed group, for a continuation turn.
    /// The user message gives them after the question, as data. Empty for
    /// any other turn.
    pub prior_results: &'a [ActionResult],
    /// The limits of the turn: [`Limits::CHAT`], or [`Limits::TASK`] for a
    /// task the user approved.
    pub limits: Limits,
}

/// The result of [`run`].
#[derive(Debug)]
pub struct AgentOutcome {
    pub text: String,
    /// Every passage the model was shown, each with the `[n]` it saw.
    pub sources: Vec<AgentSource>,
    /// What the agent did, one plain line per step.
    pub trail: Vec<String>,
    /// The variants of each `search` call, in order, the forced first search
    /// included (its one variant is the question's plain terms).
    pub searches: Vec<Vec<String>>,
    /// Each note a `read` or `journal` call served, without duplicates, in
    /// order. A failed read is not listed.
    pub reads: Vec<VaultPath>,
    /// The actions the model proposed, after the filter. The agent never
    /// runs them.
    pub proposals: Vec<Proposal>,
    /// How many proposals the filter dropped (over the cap, or in the sources
    /// folder).
    pub proposals_dropped: usize,
    /// The tokens of every model call of the turn, summed.
    pub usage: Usage,
    /// The limits the turn reached, in the order of [`LimitHit`]. A task
    /// names them after its answer ([`task_stop_notice`]).
    pub limits_hit: Vec<LimitHit>,
}

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error(transparent)]
    Llm(#[from] LlmError),
}

/// The trail as it grows: every step goes to `on_step` the moment it exists.
struct Trail<'a> {
    steps: Vec<String>,
    on_step: &'a (dyn Fn(&str) + Send + Sync),
}

impl Trail<'_> {
    fn push(&mut self, text: impl Into<String>) {
        let step = text.into();
        (self.on_step)(&step);
        self.steps.push(step);
    }
}

/// Why the loop hands the answer to the fallback.
enum Fallback {
    Skipped,
    ProviderError,
    Malformed,
    Cap,
}

impl Fallback {
    fn step(&self) -> &'static str {
        match self {
            Fallback::Skipped => SKIPPED_STEP,
            Fallback::ProviderError => PROVIDER_ERROR_STEP,
            Fallback::Malformed => MALFORMED_STEP,
            Fallback::Cap => CAP_STEP,
        }
    }
}

fn add_usage(total: &mut Usage, more: Usage) {
    total.input += more.input;
    total.cached_input += more.cached_input;
    total.output += more.output;
}

/// The prompt size of a request, in tokens: characters / 4 over the system
/// prompt, the tool definitions as JSON and the messages.
fn estimate_tokens(system: &str, tools: &[ToolSpec], messages: &[ChatMessage]) -> usize {
    let mut chars = system.chars().count();
    for t in tools {
        chars += json!({"name": t.name, "description": t.description, "schema": t.schema})
            .to_string()
            .chars()
            .count();
    }
    for m in messages {
        chars += match m {
            ChatMessage::User(text) | ChatMessage::ToolResult { text, .. } => text.chars().count(),
            ChatMessage::Assistant { text, calls } => {
                text.chars().count()
                    + calls
                        .iter()
                        .map(|c| c.name.chars().count() + c.args.to_string().chars().count())
                        .sum::<usize>()
            }
        };
    }
    chars / 4
}

/// Whether this turn may write cards: the switch in `.kimun/retrieval.toml`.
/// A file that cannot be read turns it off.
async fn write_cards_on(vault: &NoteVault) -> bool {
    match vault.retrieval_settings().await {
        Ok(settings) => settings.write_cards,
        Err(e) => {
            log::warn!("The retrieval settings could not be read ({e}); no cards are written");
            false
        }
    }
}

/// Who the cards of this turn are stamped with: the model, and this machine.
/// No machine name: card files live in the vault, which syncs and can be
/// public.
fn card_stamp(model: &str) -> CardStamp {
    CardStamp {
        model: model.to_string(),
        generated_by: CARD_GENERATED_BY.to_string(),
    }
}

/// The words the first search drops from the question: they match nearly
/// every note, and every term of a Kimün query must match.
const STOPWORDS: &[&str] = &[
    "what", "did", "i", "the", "a", "an", "of", "to", "in", "on", "about", "my", "how", "when",
    "why", "is", "was", "que", "de", "la", "el", "los", "las", "un", "una", "en", "mi", "como",
    "cuando", "por", "para", "sobre", // Words that name the vault itself, not a topic.
    "notes", "note", "thoughts", "thought", // The accented forms a Spanish question writes.
    "qué", "cómo", "cuándo",
];

/// The question as the plain terms of the first search: quotes and the
/// operator characters around each word are stripped, so the question is
/// never read as query syntax, and stopwords are dropped. `None` when no
/// term is left.
pub fn first_search_query(question: &str) -> Option<String> {
    let terms: Vec<String> = question
        .split_whitespace()
        .filter_map(|word| {
            let word = word.replace('"', "");
            let word = word.trim_matches(|c: char| !c.is_alphanumeric());
            let lower = word.to_lowercase();
            (!word.is_empty() && !STOPWORDS.contains(&lower.as_str())).then(|| word.to_string())
        })
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// Answers the question with the bounded tool loop.
///
/// The first search runs before the model is asked anything. The model then
/// gets at most the turn's [`Limits::rounds`] tool rounds
/// ([`MAX_TOOL_ROUNDS`] for a chat turn), and one last request with no tools
/// and [`BUDGET_TEXT`]. Before each request the prompt size is estimated; at
/// or over [`Limits::prompt_tokens`] ([`MAX_PROMPT_TOKENS`] for a chat turn)
/// the request also goes with no tools and [`BUDGET_TEXT`]. A task
/// ([`Limits::raised`]) gets a note on its budget in the system prompt, and
/// [`task_stop_notice`] after its answer when a limit stopped it. A lint or ingest run with `allow_actions` keeps
/// `propose_action` as the only tool for up to `CLOSING_ROUNDS` more rounds,
/// after the read rounds or at the prompt cap, so that its fixes can still be
/// queued.
///
/// A `ToolsUnsupported` on the first request, any model error in a later
/// round, two malformed calls in a row, or tool calls after the caps, end the
/// loop in the fallback: one `chat` call with no tools over the passages
/// gathered so far, with today's date in the message. If that call fails and
/// the loop gathered more than the first search, it is retried once on the
/// first-search passages only. Any other error on the first request fails the
/// ask. The fallback proposes nothing itself. After a cap it keeps the
/// proposals already queued; after any other stop it drops them.
///
/// An answer gets [`NO_MATCH_NOTICE`] when no passage was gathered and
/// [`NO_CITATION_NOTICE`] when it cites none of them. An answer after a
/// `wiki_catalogue` call that returned its list gets neither, because the
/// list comes from the notes but has no `[n]` numbers. Lint and ingest runs,
/// and a continuation (with `prior_results`), skip both notices.
///
/// `write_card` is offered when `.kimun/retrieval.toml` allows it (read once
/// per turn), and `wiki_catalogue` only when the context has a catalogue.
/// The usage of every call of the turn is summed.
pub async fn run(
    vault: &NoteVault,
    llm: &dyn LlmClient,
    input: AskInput<'_>,
    on_step: &(dyn Fn(&str) + Send + Sync),
) -> Result<AgentOutcome, AgentError> {
    let AskInput {
        question,
        pasted,
        history,
        today,
        model,
        vault_context,
        allow_actions,
        kind,
        write_cards: write_cards_override,
        prior_results,
        limits,
    } = input;
    // The `[n]` of an earlier answer pointed at that turn's sources. This
    // turn numbers its own, so the old markers go before the model sees them.
    let history: Vec<(String, String)> = history
        .iter()
        .map(|(q, a)| (q.clone(), citations::strip(a)))
        .collect();
    let history = history.as_slice();
    let mut trail = Trail {
        steps: Vec::new(),
        on_step,
    };
    let mut usage = Usage::default();

    // Cap again: the sizes of the input are not trusted.
    let (mut capped_lint, mut capped_ingest) = (None, None);
    let kind = match kind {
        AskKind::Question => AskKind::Question,
        AskKind::Lint(l) => AskKind::Lint(capped_lint.insert(l.clone().capped())),
        AskKind::Ingest(i) => AskKind::Ingest(capped_ingest.insert(i.clone().capped())),
    };
    let linting = matches!(kind, AskKind::Lint(_));
    let (vault_context, catalogue) = prompt_context(vault_context, linting);
    // An empty context adds no block.
    let vault_context = vault_context.as_ref().filter(|c| !c.is_empty());
    let write_cards = write_cards_override != Some(false) && write_cards_on(vault).await;
    let parts = PromptParts {
        mid_conversation: !history.is_empty(),
        vault_context,
        allow_actions,
        write_cards,
        kind,
        after_actions: !prior_results.is_empty(),
    };
    let mut system = system_prompt_for(&parts, limits.reads);
    // A chat turn's prompt stays as it was; a task hears of its budget.
    if limits.raised() {
        system.push_str(&task_note(&limits));
    }
    let ingest_note = parts.offers_ingest_note();
    let wiki = parts.has_wiki();

    let mut specs = tool_specs(allow_actions, write_cards, ingest_note, wiki);
    if catalogue.is_none() {
        specs.retain(|s| s.name != CATALOGUE_TOOL);
    }
    let closing_tools = closing_tools(&specs, !kind.is_question());
    let sources_folder = vault_context
        .map(|c| c.declared(WikiDeclarationKey::Sources))
        .filter(|s| !s.is_empty());
    let mut runner = ToolRunner::new(vault, allow_actions, write_cards)
        .with_sources_folder(sources_folder)
        .with_catalogue(catalogue.as_ref())
        .with_card_stamp(card_stamp(model))
        .with_ingest_note(ingest_note)
        .with_wiki(wiki)
        .with_duplicate_check(parts.checks_duplicates())
        .with_limits(limits);
    let expects_proposals = allow_actions
        && match kind {
            AskKind::Question => false,
            AskKind::Lint(l) => !l.findings.is_empty(),
            AskKind::Ingest(_) => true,
        };
    let mut state = LoopState::new(!closing_tools.is_empty(), expects_proposals, limits.rounds);

    // The first search: the question's plain terms as the only variant.
    let first_query = first_search_query(question);
    let first = match &first_query {
        Some(query) => Some(first_search(&mut runner, query, &mut state, &mut trail).await),
        None => None,
    };
    let first_count = runner.sources().list().len();
    let first_results = match (&first, &first_query) {
        (Some(out), _) if !out.sources.is_empty() => FirstSearch::Found(out.text.as_str()),
        (Some(_), Some(query)) => FirstSearch::Empty(query),
        _ => FirstSearch::NotRun,
    };
    let mut messages = history_messages(history);
    messages.push(ChatMessage::User(format!(
        "{}{}",
        first_message(question, pasted, history, today, first_results),
        results_block(prior_results)
    )));

    let answer = ToolLoop {
        llm,
        system: &system,
        specs: &specs,
        closing_tools: &closing_tools,
        runner: &mut runner,
        state: &mut state,
        trail: &mut trail,
        usage: &mut usage,
        messages,
        prompt_tokens: limits.prompt_tokens,
    }
    .answer()
    .await?;

    let tool_rounds = runner.budget().rounds();
    let limits_hit = limits_hit(runner.budget(), &state, &limits);
    // A create the duplicate check refused, and the model never proposed
    // again after a search, counts as dropped.
    let refused = runner.duplicate_refusals();
    let (mut sources, queued) = runner.finish();
    // The fallback never sees the catalogue.
    let answered_from_catalogue = state.read_catalogue() && answer.is_ok();
    let request = SinglePass {
        question,
        pasted,
        history,
        today,
        parts: &parts,
        first_count,
        prior_results,
    };
    let (text, queued) = request
        .settle(answer, queued, llm, &mut sources, &mut usage, &mut trail)
        .await?;
    // A lint or ingest answer comes from the report or the source, an answer
    // from the catalogue names pages without [n], and a continuation reports
    // on the confirmed changes: none of them needs a citation.
    let needs_citation = kind.is_question() && !answered_from_catalogue && prior_results.is_empty();
    let text = with_notice(text, needs_citation, sources.len());
    let queued_count = queued.len();
    let (proposals, filtered) = proposal::filter(queued);
    let proposals_dropped = filtered + refused;
    log::info!(
        "Ask answered: lint={}, ingest={}, allow_actions={allow_actions}, \
         tool_rounds={tool_rounds}, closing_rounds={}, tool_calls=[{}], \
         proposals_queued={queued_count}, proposals_kept={}, \
         proposals_dropped={proposals_dropped}, passages={}, tokens_in={}, \
         tokens_cached={}, tokens_out={}",
        linting,
        matches!(kind, AskKind::Ingest(_)),
        state.closing_rounds(),
        state.call_summary(),
        proposals.len(),
        sources.len(),
        usage.input,
        usage.cached_input,
        usage.output,
    );
    let (searches, reads) = state.into_lists();
    // A task says which limit stopped it; a chat turn's answer stays as it was.
    let text = if limits.raised() && !limits_hit.is_empty() {
        format!(
            "{}\n\n{}",
            text.trim_end(),
            task_stop_notice(&limits_hit, &limits, searches.len(), reads.len())
        )
    } else {
        text
    };
    Ok(AgentOutcome {
        text,
        sources,
        trail: trail.steps,
        searches,
        reads,
        proposals,
        proposals_dropped,
        usage,
        limits_hit,
    })
}

/// The limits the turn reached: the rounds spent, a read or a call refused
/// for the budget, the prompt at its size limit.
fn limits_hit(budget: &Budget, state: &LoopState, limits: &Limits) -> Vec<LimitHit> {
    let mut hits = Vec::new();
    if usize::from(budget.rounds()) >= limits.rounds {
        hits.push(LimitHit::Rounds);
    }
    if budget.refused_read() {
        hits.push(LimitHit::Reads);
    }
    if budget.refused_output() {
        hits.push(LimitHit::ToolChars);
    }
    if state.reached_prompt_cap() {
        hits.push(LimitHit::PromptTokens);
    }
    hits
}

/// The vault context as the prompt gets it, capped, and the catalogue apart.
/// The catalogue is for the `wiki_catalogue` tool alone: it never goes in the
/// prompt, and an otherwise empty context still carries it. A lint run drops
/// the cached check summary, because the run is fresher.
fn prompt_context(
    vault_context: Option<&VaultContext>,
    linting: bool,
) -> (Option<VaultContext>, Option<Catalogue>) {
    let mut vault_context = vault_context.map(|c| {
        let mut c = c.clone().capped();
        if linting {
            c.check = None;
        }
        c
    });
    let catalogue = vault_context.as_mut().and_then(|c| c.catalogue.take());
    (vault_context, catalogue)
}

/// The tools a lint or ingest run keeps after the read rounds:
/// `propose_action` alone, so that the model can still queue its fixes. Empty
/// for any other run, or when `propose_action` is not offered.
fn closing_tools(specs: &[ToolSpec], lint_or_ingest: bool) -> Vec<ToolSpec> {
    if lint_or_ingest {
        specs
            .iter()
            .filter(|s| s.name == PROPOSE_TOOL)
            .cloned()
            .collect()
    } else {
        Vec::new()
    }
}

/// Runs the first search, before the model is asked anything.
async fn first_search(
    runner: &mut ToolRunner<'_>,
    query: &str,
    state: &mut LoopState,
    trail: &mut Trail<'_>,
) -> ToolOutput {
    let out = runner
        .run(&ModelToolCall::new(
            "first-search",
            SEARCH_TOOL,
            json!({"queries": [query]}),
        ))
        .await;
    trail.push(FIRST_SEARCH_STEP);
    state.record(&out);
    out
}

/// Where a failed model request leaves the turn: in a fallback, or, for any
/// other error on the first request, a failed ask.
fn request_failed(e: LlmError, rounds: u8, tools_withheld: bool) -> Result<Fallback, AgentError> {
    match e {
        // The tool-less request was refused (Anthropic rejects tool_use
        // blocks sent without `tools`): that is the cap, not a provider
        // failure.
        LlmError::ToolsUnsupported if tools_withheld => Ok(Fallback::Cap),
        LlmError::ToolsUnsupported if rounds == 0 => Ok(Fallback::Skipped),
        e if rounds > 0 => {
            // A later round failed: keep the gathered work. Only the error's
            // first line is logged, never note text.
            log::warn!(
                "The model request failed after {rounds} tool round(s) ({}); \
                 answering in a single pass from what was gathered",
                first_line(&e.to_string(), ERROR_LOG_CHARS)
            );
            Ok(Fallback::ProviderError)
        }
        e => Err(e.into()),
    }
}

/// The tool rounds of one turn, up to the answer or a fallback.
struct ToolLoop<'a, 'v, 't> {
    llm: &'a dyn LlmClient,
    system: &'a str,
    specs: &'a [ToolSpec],
    closing_tools: &'a [ToolSpec],
    runner: &'a mut ToolRunner<'v>,
    state: &'a mut LoopState,
    trail: &'a mut Trail<'t>,
    usage: &'a mut Usage,
    messages: Vec<ChatMessage>,
    /// The estimated prompt size at which the loop asks for the answer.
    prompt_tokens: usize,
}

impl<'a> ToolLoop<'a, '_, '_> {
    /// The tools a request offers.
    fn tools(&self, offer: Offer) -> &'a [ToolSpec] {
        match offer {
            Offer::All => self.specs,
            Offer::Closing => self.closing_tools,
            Offer::Nothing => &[],
        }
    }

    /// Asks the model, round after round, until it answers or the loop falls
    /// back. `Err` for a model error on the first request that is not
    /// `ToolsUnsupported`: that fails the ask.
    async fn answer(&mut self) -> Result<Result<String, Fallback>, AgentError> {
        let answer = loop {
            let rounds = self.runner.budget().rounds();
            if self.state.must_force_answer(rounds) {
                self.state.force_answer(&mut self.messages);
            }
            if self.state.must_check_prompt_size()
                && estimate_tokens(
                    self.system,
                    self.tools(self.state.offer(rounds)),
                    &self.messages,
                ) >= self.prompt_tokens
            {
                self.trail.push(PROMPT_CAP_STEP);
                self.state.close_for_prompt_cap(&mut self.messages);
            }
            let past_cap = self.state.past_cap(rounds);
            let reply = match self
                .llm
                .chat(
                    self.system,
                    &self.messages,
                    self.tools(self.state.offer(rounds)),
                )
                .await
            {
                Ok((reply, used)) => {
                    add_usage(self.usage, used);
                    reply
                }
                Err(e) => {
                    break Err(request_failed(
                        e,
                        rounds,
                        self.state.tools_withheld(rounds),
                    )?);
                }
            };
            let (text, calls) = match reply {
                ModelReply::Text(text) => {
                    let no_proposals = self.runner.proposals().is_empty();
                    if self.state.must_ask_again(no_proposals) {
                        log::info!(
                            "Ask asked the model again: it answered without calling propose_action \
                             (tool_rounds={rounds}, tool_calls=[{}])",
                            self.state.call_summary()
                        );
                        self.state.ask_again(&text);
                        self.messages.push(ChatMessage::Assistant {
                            text,
                            calls: Vec::new(),
                        });
                        self.messages
                            .push(ChatMessage::User(PROPOSE_AGAIN.to_string()));
                        continue;
                    }
                    break Ok(self.state.final_answer(text, no_proposals));
                }
                ModelReply::Calls { text, calls } => (text, calls),
            };
            let names: Vec<String> = calls.iter().map(|c| c.name.clone()).collect();
            log::debug!(
                "Ask round {}: the model called {}",
                self.state.round_number(rounds),
                call_summary(&names)
            );
            self.state.note_calls(names);
            if self.state.answer_forced() {
                // No tool was offered, yet the model asked for one. Any text with
                // the calls is a preamble, not an answer.
                break Err(Fallback::Cap);
            }
            if past_cap {
                if !self.state.closing_round_left() {
                    break Err(Fallback::Cap);
                }
                self.state.take_closing_round();
            } else {
                self.runner.budget_mut().start_round();
            }
            self.messages.push(ChatMessage::Assistant {
                text,
                calls: calls.clone(),
            });
            if let Err(fallback) = self.run_calls(&calls, past_cap).await {
                break Err(fallback);
            }
        };
        Ok(answer)
    }

    /// Runs the calls of one model turn, at most [`MAX_CALLS_PER_ROUND`], and
    /// gives every call id a result. After the caps only `propose_action`
    /// runs. `Err` when malformed calls in a row end the loop.
    async fn run_calls(&mut self, calls: &[ModelToolCall], past_cap: bool) -> Result<(), Fallback> {
        let (run_now, dropped) = calls.split_at(calls.len().min(MAX_CALLS_PER_ROUND));
        for call in run_now {
            if call.cut {
                // Its arguments may be incomplete, so it does not run. It is
                // not malformed either: counting it could end the loop and
                // drop the proposals already queued.
                self.messages.push(ChatMessage::ToolResult {
                    call_id: call.id.clone(),
                    text: CUT_CALL_ERROR.to_string(),
                });
                continue;
            }
            let result = match parse_call(&call.name, &call.args) {
                Ok(ToolCall::Propose(p)) => {
                    self.state.call_parsed();
                    let out = self.runner.run_parsed(&ToolCall::Propose(p)).await;
                    if !out.is_error() {
                        self.trail.push(out.trail);
                    }
                    out.text
                }
                Ok(_) if past_cap => {
                    // Only `propose_action` is offered after the read rounds.
                    self.state.call_parsed();
                    CLOSED_READ_RESULT.to_string()
                }
                Ok(parsed) => {
                    self.state.call_parsed();
                    let out = self.runner.run_parsed(&parsed).await;
                    // Only a call that returned the list counts.
                    if matches!(parsed, ToolCall::WikiCatalogue { .. }) && !out.is_error() {
                        self.state.note_catalogue_read();
                    }
                    self.state.record(&out);
                    self.trail.push(out.trail);
                    out.text
                }
                Err(message) if call.name == PROPOSE_TOOL => {
                    // A proposal of the wrong shape is not a broken call: the
                    // model reads the error and can try again. Counting it
                    // would fall back, which drops every queued proposal.
                    format!("error: {message}")
                }
                Err(message) => {
                    if self.state.count_malformed_call() {
                        return Err(Fallback::Malformed);
                    }
                    format!("error: {message}")
                }
            };
            self.messages.push(ChatMessage::ToolResult {
                call_id: call.id.clone(),
                text: result,
            });
        }
        if !dropped.is_empty() {
            // Every call id needs a result, or the next request is invalid on
            // every wire. A dropped call is not malformed.
            for call in dropped {
                self.messages.push(ChatMessage::ToolResult {
                    call_id: call.id.clone(),
                    text: dropped_call_result(),
                });
            }
            self.trail.push(format!(
                "Ran {MAX_CALLS_PER_ROUND} of {} tool calls (the limit per turn)",
                calls.len()
            ));
        }
        Ok(())
    }
}

/// The single-pass answer of the fallback: one `chat` call with no tools over
/// the passages gathered.
struct SinglePass<'a> {
    question: &'a str,
    pasted: &'a [String],
    prior_results: &'a [ActionResult],
    history: &'a [(String, String)],
    today: NaiveDate,
    parts: &'a PromptParts<'a>,
    /// The passages of the first search, numbered 1..k.
    first_count: usize,
}

impl SinglePass<'_> {
    /// The answer of the turn and the proposals it keeps. A loop that fell
    /// back gets the single-pass answer. After a cap the proposals already
    /// queued stay; after any other stop they go.
    async fn settle(
        &self,
        answer: Result<String, Fallback>,
        queued: Vec<Proposal>,
        llm: &dyn LlmClient,
        sources: &mut Vec<AgentSource>,
        usage: &mut Usage,
        trail: &mut Trail<'_>,
    ) -> Result<(String, Vec<Proposal>), AgentError> {
        let fallback = match answer {
            Ok(text) => return Ok((text, queued)),
            Err(fallback) => fallback,
        };
        trail.push(fallback.step());
        // At a cap the model already heard "queued for confirmation", so its
        // proposals stay. Any other fallback stopped the loop early, and its
        // proposals go.
        let keep = matches!(fallback, Fallback::Cap);
        log::info!(
            "Ask fell back to the single-pass answer ({}); {} queued proposal(s) are {}",
            fallback.step(),
            queued.len(),
            if keep { "kept" } else { "dropped" }
        );
        let text = self.answer(llm, sources, usage, trail).await?;
        // The fallback has no tools, so it proposes nothing itself.
        Ok((text, if keep { queued } else { Vec::new() }))
    }

    /// Asks for the answer over `sources`. If that fails and the loop gathered
    /// more than the first search, asks once more over the first-search
    /// passages only, and cuts `sources` to them.
    async fn answer(
        &self,
        llm: &dyn LlmClient,
        sources: &mut Vec<AgentSource>,
        usage: &mut Usage,
        trail: &mut Trail<'_>,
    ) -> Result<String, AgentError> {
        let first_count = self.first_count;
        let system = fallback_system(!self.history.is_empty());
        let ask = |sources: &[AgentSource]| {
            let mut messages = history_messages(self.history);
            messages.push(ChatMessage::User(format!(
                "{}{}",
                fallback_message(
                    self.question,
                    self.pasted,
                    self.history,
                    self.today,
                    self.parts,
                    sources,
                ),
                results_block(self.prior_results)
            )));
            messages
        };
        match llm.chat(&system, &ask(sources), &[]).await {
            Ok((reply, used)) => {
                add_usage(usage, used);
                Ok(reply_text(reply))
            }
            Err(e) if sources.len() > first_count => {
                // The usual cause is a context that is too long. The
                // first-search passages keep their numbers 1..k, so the
                // citations stay right.
                log::warn!(
                    "The single-pass answer failed on {} passages ({}); retrying with the \
                     {first_count} passages of the first search",
                    sources.len(),
                    first_line(&e.to_string(), ERROR_LOG_CHARS)
                );
                trail.push(RETRY_FIRST_SEARCH_STEP);
                sources.truncate(first_count);
                let (reply, used) = llm.chat(&system, &ask(sources), &[]).await?;
                add_usage(usage, used);
                Ok(reply_text(reply))
            }
            Err(e) => Err(e.into()),
        }
    }
}

/// The answer with the notice it needs: [`NO_MATCH_NOTICE`] when no passage
/// was gathered, [`NO_CITATION_NOTICE`] when it cites none of them. An answer
/// that `needs_citation` is false for gets neither.
fn with_notice(text: String, needs_citation: bool, source_count: usize) -> String {
    if !needs_citation {
        text
    } else if source_count == 0 {
        format!("{NO_MATCH_NOTICE}\n\n{text}")
    } else if !citations::cites_any(&text, source_count) {
        format!("{NO_CITATION_NOTICE}\n\n{text}")
    } else {
        text
    }
}

/// The answer text of a fallback reply. A model that asks for tools with
/// none offered still gives its text.
fn reply_text(reply: ModelReply) -> String {
    match reply {
        ModelReply::Text(text) | ModelReply::Calls { text, .. } => text,
    }
}

/// The tool calls of one answer as counts, in the order of first use, for the
/// log: `search=2, read=1`. Names only: no argument and no note text ever
/// reach the log.
fn call_summary(names: &[String]) -> String {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for name in names {
        match counts.iter_mut().find(|(n, _)| *n == name.as_str()) {
            Some((_, count)) => *count += 1,
            None => counts.push((name.as_str(), 1)),
        }
    }
    if counts.is_empty() {
        return "none".to_string();
    }
    counts
        .iter()
        .map(|(name, count)| format!("{name}={count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The earlier turns as chat messages. A turn whose answer is blank is left
/// out whole: providers reject an empty assistant message.
fn history_messages(history: &[(String, String)]) -> Vec<ChatMessage> {
    history
        .iter()
        .filter(|(_, a)| !a.trim().is_empty())
        .flat_map(|(q, a)| {
            [
                ChatMessage::User(q.clone()),
                ChatMessage::Assistant {
                    text: a.clone(),
                    calls: Vec::new(),
                },
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests;
