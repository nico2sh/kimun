pub mod actions;
pub mod availability;
pub mod diff;
pub mod engine;
pub mod ingest;
pub mod jobs;
pub mod lint;
pub mod locate;
pub mod markdown;
pub mod paste;
pub mod role;
pub mod save;
pub mod session;
pub mod task;
pub mod vault_context;
pub mod wiki_check;

use std::sync::Arc;

use crate::agent::citations;
use crate::agent::context::{Coverage, SourcePart, VaultContext};
use crate::agent::llm::Usage;
use crate::agent::run::{ActionResult, Limits, MAX_CONTINUATIONS};
use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;
use kimun_core::note::BREADCRUMB_SEP;

pub use role::NoteRole;
pub use task::TurnMode;

/// How many trailing `Done` turns feed the conversation history sent to the
/// in-app agent.
const HISTORY_WINDOW: usize = 5;

/// Human-readable joiner for a chunk's nested heading segments, replacing core's
/// control-char [`BREADCRUMB_SEP`] for display (`"Chapter › Section"`).
const HEADING_JOINER: &str = " \u{203a} ";

/// A chunk title for display: core's breadcrumb with its control-char
/// [`BREADCRUMB_SEP`] replaced by `HEADING_JOINER` (`"Chapter › Section"`), so
/// the raw separator never reaches a row.
pub fn readable_heading(title: &str) -> String {
    title
        .split(BREADCRUMB_SEP)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(HEADING_JOINER)
}

/// A single retrieved chunk backing an answer — one row of a **Turn**'s
/// sources, shown in CONTEXT.md's **Sources view** / **Source reader**.
#[derive(Debug, Clone)]
pub struct AskSource {
    pub path: VaultPath,
    pub heading: String,
    pub text: String,
    /// The 1-based `[n]` citation number this source answers to — the explicit
    /// pairing every citation lookup keys on, never vec position.
    pub ordinal: usize,
    /// The role of the note in a wiki vault, for the Sources view. `None` in
    /// a plain vault and for a note with no role.
    pub role: Option<NoteRole>,
    /// Whether this is a review row of a lint answer, built by
    /// [`AskSource::review`]: it names a page the answer only explains.
    pub review: bool,
}

impl AskSource {
    /// A review row of a lint answer: it names a page the answer only
    /// explains, so it has no heading and no text.
    pub fn review(path: VaultPath, ordinal: usize) -> Self {
        Self {
            path,
            heading: String::new(),
            text: String::new(),
            ordinal,
            role: None,
            review: true,
        }
    }

    /// Whether this is a review row built by [`AskSource::review`].
    pub fn is_review(&self) -> bool {
        self.review
    }

    /// The title of the source's row in the Sources view: the heading, or
    /// the note's name for a review row, which has no heading.
    pub fn row_title(&self) -> String {
        if self.review {
            self.path.get_clean_name()
        } else {
            self.heading.clone()
        }
    }

    /// The innermost heading segment — the one that identifies the retrieved
    /// section within its note, for `locate::section_range`. `heading` is the
    /// full breadcrumb rejoined with `HEADING_JOINER` for display, so section
    /// matching takes only the last segment (`"Chapter › Section"` → `"Section"`).
    pub fn match_heading(&self) -> &str {
        self.heading
            .rsplit(HEADING_JOINER)
            .next()
            .unwrap_or(&self.heading)
    }
}

/// A turn's lifecycle.
pub enum TurnStatus {
    Thinking,
    Done,
    Error(String),
    /// A task shows its estimate and waits for the user's Approve or
    /// Cancel (CONTEXT.md: **Task mode**). Nothing was sent.
    AwaitingApproval,
}

/// One question/answer exchange (CONTEXT.md: **Turn**). Always knows its own sources.
pub struct Turn {
    pub id: u64,
    /// The typed question, without the pasted blocks.
    pub question: String,
    /// The full text of each pasted block that went with the question, in
    /// order (spec Q17). The model reads them after the question as data;
    /// the turn shows only their chips ([`Turn::title`]).
    pub pasted: Vec<String>,
    pub answer: String,
    pub sources: Vec<AskSource>,
    pub status: TurnStatus,
    /// The note actions the model proposed, awaiting or past the user's choice.
    pub actions: Option<actions::ActionGroup>,
    /// What the turn asks. A regenerate replays it ([`Turn::spec`]).
    pub kind: TurnKind,
    /// The first card of an ingest is open or running. The follow-up starts
    /// when it finishes well.
    pub pending_ingest: Option<PendingIngest>,
    /// The tokens of the answer, for the usage line under it. Only an answer
    /// of the in-app agent has them.
    pub usage: Option<crate::agent::llm::Usage>,
    /// The cut of a long ingest source, or the part of it that the turn
    /// read, for the line under the answer. `None` when the model read the
    /// whole source, or for any other turn.
    pub coverage: Option<String>,
    /// How many continuations led to this turn since the user's message: 0
    /// for a turn the user started, 1 for the first continuation, and so on
    /// up to [`MAX_CONTINUATIONS`].
    pub continuations: u8,
    /// A chat turn, or a task with the higher limits. The continuations of
    /// a task are tasks too: the user approved the job, and each change
    /// still needs its own confirm.
    pub mode: TurnMode,
}

/// What a turn asks. A regenerate replays it: the turn sends the same
/// request again ([`Turn::spec`]).
#[derive(Debug, Clone, PartialEq)]
pub enum TurnKind {
    /// A question the user typed, or a task.
    Question,
    /// A lint run. A regenerate runs the check again with this mode.
    Lint(lint::LintMode),
    /// The turn that starts an ingest: it has a first card, or it failed.
    /// It makes no model call, so it cannot be regenerated.
    IngestStart,
    /// An ingest follow-up that reads the note at `path`. A regenerate reads
    /// it again. A turn that [`Thread::ingest_now`] converted regenerates as
    /// this ingest read with chat limits, as its first run did.
    Ingest {
        path: VaultPath,
        /// The part of a long source that the turn reads, `None` for a
        /// source read in one piece. The first part learns it from its
        /// answer; a later part gets it when it starts. A regenerate reads
        /// the same part again.
        part: Option<SourcePart>,
    },
    /// A continuation: it asks the question of the chain again with the
    /// results of the group the user confirmed.
    Continuation(Continuation),
}

impl TurnKind {
    /// The lint mode the turn runs in: a lint run, and a continuation of
    /// one. `None` for any other turn.
    pub fn lint_mode(&self) -> Option<lint::LintMode> {
        match self {
            TurnKind::Lint(mode) => Some(*mode),
            TurnKind::Continuation(c) => c.lint,
            TurnKind::Question | TurnKind::IngestStart | TurnKind::Ingest { .. } => None,
        }
    }

    /// Whether the turn belongs to an ingest run: its start or a follow-up.
    pub fn is_ingest(&self) -> bool {
        matches!(self, TurnKind::IngestStart | TurnKind::Ingest { .. })
    }
}

/// What a continuation turn sends: the user's question and pasted blocks
/// again, with the results of the group the user confirmed, in the lint mode
/// of the turn it continues. A continuation turn shows
/// [`session::CONTINUATION_TITLE`], not the question, the way an ingest
/// follow-up shows its own title. A regenerate sends the same again.
#[derive(Debug, Clone, PartialEq)]
pub struct Continuation {
    pub question: String,
    pub pasted: Vec<String>,
    pub results: Vec<ActionResult>,
    /// The lint mode of the chain, `None` for the continuation of a question.
    pub lint: Option<lint::LintMode>,
}

/// What one turn sends to the model: the kind, the text, the history that
/// goes with it, the limits and the turn it belongs to. [`Turn::spec`] builds
/// it, for a new turn and for a regenerate alike.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnSpec {
    pub kind: TurnKind,
    /// The question the model reads: the typed question, the question of the
    /// chain for a continuation, and empty for an ingest follow-up (the
    /// engine asks with the source).
    pub question: String,
    /// The full text of each pasted block, in order (see [`Turn::pasted`]).
    pub pasted: Vec<String>,
    pub history: Vec<(String, String)>,
    /// The limits of the turn: [`Limits::TASK`] for an approved task and its
    /// continuations ([`TurnMode::limits`]), [`Limits::CHAT`] otherwise.
    pub limits: Limits,
    pub turn_id: u64,
}

/// What a turn with a first card remembers for the follow-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingIngest {
    /// The vault is a wiki: the follow-up proposes wiki changes.
    pub wiki: bool,
}

/// The follow-up of `group` when it is the first card of an ingest run: a
/// group whose first item is a client step. Only an ingest builds client
/// steps (CONTEXT.md: **Client-only action**). Saving a page or a file as a
/// plain note is the start of an ingest in a vault with no wiki.
fn ingest_follow_up(group: &actions::ActionGroup) -> Option<PendingIngest> {
    match &group.items.first()?.action {
        actions::ItemAction::Client(step) => Some(PendingIngest {
            wiki: !matches!(
                step,
                actions::ClientStep::ClipNote { .. } | actions::ClientStep::SaveFileNote { .. }
            ),
        }),
        actions::ItemAction::Vault(_) => None,
    }
}

impl Turn {
    /// What the turn shows: the typed question, then a chip for each pasted
    /// block ([`paste::title`]). The pasted text never shows.
    pub fn title(&self) -> String {
        paste::title(&self.question, &self.pasted)
    }

    /// The usage line under the answer: `<input> in · <output> out tokens`,
    /// or `None` for an answer that reports no usage.
    pub fn usage_line(&self) -> Option<String> {
        self.usage.as_ref().map(usage_line)
    }

    /// Resolve a `[n]` citation to the source it addresses — matched by the
    /// source's `ordinal`, NOT its position in `sources`. This is the single
    /// seam every citation lookup goes through, so the pairing survives any
    /// reorder of the sources vec. `None` for a citation with no matching
    /// source (a gap — e.g. the model cited `[2]` but ordinal 2 was dropped).
    pub fn source_for_citation(&self, n: usize) -> Option<&AskSource> {
        self.sources.iter().find(|s| s.ordinal == n)
    }

    /// The request this turn sends with `history`, the one place a request
    /// is built from a turn: a new turn, an approved task and a regenerate
    /// all come here. `None` for the turn that starts an ingest, which asks
    /// no model. An ingest follow-up always runs with [`Limits::CHAT`].
    pub fn spec(&self, history: Vec<(String, String)>) -> Option<TurnSpec> {
        let (question, pasted, limits) = match &self.kind {
            TurnKind::IngestStart => return None,
            TurnKind::Ingest { .. } => (String::new(), Vec::new(), Limits::CHAT),
            TurnKind::Continuation(c) => (c.question.clone(), c.pasted.clone(), self.mode.limits()),
            TurnKind::Question | TurnKind::Lint(_) => (
                self.question.clone(),
                self.pasted.clone(),
                self.mode.limits(),
            ),
        };
        Some(TurnSpec {
            kind: self.kind.clone(),
            question,
            pasted,
            history,
            limits,
            turn_id: self.id,
        })
    }
}

/// The usage line under an agent answer: `<input> in · <output> out tokens`.
/// The input counts the cached part too.
fn usage_line(usage: &Usage) -> String {
    format!(
        "{} in · {} out tokens",
        usage.input + usage.cached_input,
        usage.output
    )
}

/// The vault context of one thread. The first question builds it, and every
/// later question and regenerate of the thread reuses it. A vault that is no
/// wiki stores `None`, and that also holds for the thread. Two questions that
/// arrive at the same time build it once.
#[derive(Default)]
pub struct ContextSlot {
    built: std::sync::Mutex<Arc<tokio::sync::OnceCell<Option<Arc<VaultContext>>>>>,
}

impl ContextSlot {
    /// The stored context. The first call builds it from `vault`, with
    /// [`vault_context::CHECK_LIMIT`] for the wiki check.
    pub async fn get_or_build(&self, vault: &NoteVault) -> Option<Arc<VaultContext>> {
        let cell = self.built.lock().expect("context slot poisoned").clone();
        cell.get_or_init(|| async {
            vault_context::build(vault, vault_context::CHECK_LIMIT)
                .await
                .map(Arc::new)
        })
        .await
        .clone()
    }

    /// Whether the stored context names a wiki. False until the first
    /// question of the thread built it, and for a vault with no wiki
    /// declaration. It never waits.
    pub fn has_wiki(&self) -> bool {
        let cell = self.built.lock().expect("context slot poisoned").clone();
        cell.get().is_some_and(Option::is_some)
    }

    /// Forgets the stored context, so the next question builds it again. A
    /// regroup moves pages, so the catalogue the thread sent is out of date.
    pub fn reset(&self) {
        *self.built.lock().expect("context slot poisoned") = Arc::default();
    }
}

/// The running ask conversation (CONTEXT.md: **Thread**): an ordered list of
/// turns plus which one is selected for viewing.
#[derive(Default)]
pub struct Thread {
    turns: Vec<Turn>,
    next_id: u64,
    selected: usize,
    /// The vault context of this thread. Clearing the thread replaces it.
    context: Arc<ContextSlot>,
    /// The record of the last confirmed group and the turn it belongs to:
    /// the only group the thread can undo.
    undo: Option<(u64, kimun_core::UndoRecord)>,
    /// The turn of the last group confirmed in this thread. Only its record
    /// is kept, whatever order the running groups finish in.
    last_confirmed: Option<u64>,
}

impl Thread {
    /// Append a new `Thinking` turn for `question`, select it, and return its id.
    /// Only tests start a plain turn this way.
    #[cfg(test)]
    pub fn ask(&mut self, question: String) -> u64 {
        self.ask_pasted(question, Vec::new())
    }

    /// Append a `Thinking` turn for the lint run of the leader menu: the user
    /// sees [`lint::LINT_TITLE`], and the turn runs in `Command` mode.
    pub fn ask_lint(&mut self) -> u64 {
        self.ask_with(lint::LINT_TITLE.to_string(), lint::LintMode::Command)
    }

    /// Append a `Thinking` lint turn for `question` that runs in `lint` mode.
    pub fn ask_with(&mut self, question: String, lint: lint::LintMode) -> u64 {
        self.push(question, Vec::new(), TurnKind::Lint(lint))
    }

    /// Append a `Thinking` turn for `question` with its pasted blocks.
    pub fn ask_pasted(&mut self, question: String, pasted: Vec<String>) -> u64 {
        self.push(question, pasted, TurnKind::Question)
    }

    /// Append a `Thinking` chat turn of `kind` that shows `question`, select
    /// it, and return its id.
    fn push(&mut self, question: String, pasted: Vec<String>, kind: TurnKind) -> u64 {
        let id = self.bump();
        self.turns.push(Turn {
            id,
            question,
            pasted,
            answer: String::new(),
            sources: vec![],
            status: TurnStatus::Thinking,
            actions: None,
            kind,
            pending_ingest: None,
            usage: None,
            coverage: None,
            continuations: 0,
            mode: TurnMode::Chat,
        });
        self.selected = self.turns.len() - 1;
        id
    }

    /// The request of turn `id` with `history` ([`Turn::spec`]). `None` for
    /// an unknown turn and for the turn that starts an ingest.
    pub fn turn_spec(&self, id: u64, history: Vec<(String, String)>) -> Option<TurnSpec> {
        self.turns.iter().find(|t| t.id == id)?.spec(history)
    }

    /// Append a task turn for `task` that shows its estimate and waits for
    /// the user ([`TurnStatus::AwaitingApproval`]), select it, and return
    /// its id. Nothing is sent before [`Thread::approve_task`].
    pub fn ask_task(&mut self, task: String) -> u64 {
        let id = self.ask_pasted(task, Vec::new());
        if let Some(turn) = self.turns.last_mut() {
            turn.mode = TurnMode::Task;
            turn.status = TurnStatus::AwaitingApproval;
        }
        id
    }

    /// The user approved the estimate of task `id`: the turn waits for its
    /// answer. `false`, changing nothing, unless the turn waits for approval.
    pub fn approve_task(&mut self, id: u64) -> bool {
        let Some(turn) = self.awaiting_turn_mut(id) else {
            return false;
        };
        turn.status = TurnStatus::Thinking;
        true
    }

    /// The user cancelled task `id`: the estimate goes, and the turn keeps
    /// one line, [`task::TASK_CANCELLED`]. `false`, changing nothing, unless
    /// the turn waits for approval.
    pub fn cancel_task(&mut self, id: u64) -> bool {
        let Some(turn) = self.awaiting_turn_mut(id) else {
            return false;
        };
        turn.answer = task::TASK_CANCELLED.to_string();
        turn.sources.clear();
        turn.actions = None;
        turn.usage = None;
        turn.coverage = None;
        turn.status = TurnStatus::Done;
        true
    }

    /// The id of the selected turn when it is a task that waits for
    /// approval.
    pub fn selected_pending_task(&self) -> Option<u64> {
        self.selected()
            .filter(|t| matches!(t.status, TurnStatus::AwaitingApproval))
            .map(|t| t.id)
    }

    fn awaiting_turn_mut(&mut self, id: u64) -> Option<&mut Turn> {
        self.turns
            .iter_mut()
            .find(|t| t.id == id && matches!(t.status, TurnStatus::AwaitingApproval))
    }

    /// Append a `Thinking` turn titled `title` for the start of an ingest. The
    /// vault is asked what the first card is, and the answer settles the turn
    /// ([`Thread::ingest_card`], [`Thread::ingest_now`] or `fail`). No model call.
    pub fn ask_ingest_start(&mut self, title: String) -> u64 {
        self.push(title, Vec::new(), TurnKind::IngestStart)
    }

    /// Settle the start turn `id` with its first card: a finished turn with a
    /// short answer, `group` and the follow-up to come.
    pub fn ingest_card(
        &mut self,
        id: u64,
        answer: String,
        group: actions::ActionGroup,
        wiki: bool,
    ) -> bool {
        if !self.complete(id, answer, vec![], Some(group)) {
            return false;
        }
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == id) {
            turn.pending_ingest = Some(PendingIngest { wiki });
        }
        true
    }

    /// Turn the start turn `id` into the follow-up at once, for a note that
    /// needs no first card: it takes the follow-up title and reads `path`.
    pub fn ingest_now(&mut self, id: u64, title: String, path: VaultPath) -> bool {
        let Some(turn) = self.thinking_turn_mut(id) else {
            return false;
        };
        turn.question = title;
        turn.kind = TurnKind::Ingest { path, part: None };
        true
    }

    /// Append the `Thinking` follow-up turn of an ingest that reads `path`.
    pub fn ask_ingest(&mut self, title: String, path: VaultPath) -> u64 {
        self.push(title, Vec::new(), TurnKind::Ingest { path, part: None })
    }

    /// Append the `Thinking` follow-up turn that reads `part` of the long
    /// source at `path`.
    pub fn ask_ingest_part(&mut self, title: String, path: VaultPath, part: SourcePart) -> u64 {
        let part = Some(part);
        self.push(title, Vec::new(), TurnKind::Ingest { path, part })
    }

    /// Append the `Thinking` continuation turn of turn `parent`, whose
    /// confirmed group gave `results`: it asks the question of `parent`
    /// again (the first question of the chain) with the results, in the same
    /// lint mode. `None`, adding nothing, for an unknown turn or when
    /// `parent` is the last of [`MAX_CONTINUATIONS`] continuations.
    pub fn ask_continuation(&mut self, parent: u64, results: Vec<ActionResult>) -> Option<u64> {
        let turn = self.turns.iter().find(|t| t.id == parent)?;
        if turn.continuations >= MAX_CONTINUATIONS {
            return None;
        }
        let (question, pasted) = match &turn.kind {
            TurnKind::Continuation(c) => (c.question.clone(), c.pasted.clone()),
            _ => (turn.question.clone(), turn.pasted.clone()),
        };
        let lint = turn.kind.lint_mode();
        let mode = turn.mode;
        let continuations = turn.continuations + 1;
        let kind = TurnKind::Continuation(Continuation {
            question,
            pasted,
            results,
            lint,
        });
        let id = self.push(session::CONTINUATION_TITLE.to_string(), Vec::new(), kind);
        if let Some(turn) = self.turns.last_mut() {
            turn.mode = mode;
            turn.continuations = continuations;
        }
        Some(id)
    }

    /// Take the follow-up of turn `id` when its first card has finished: the
    /// saved note and whether it was saved before. A card that finished badly
    /// forgets the follow-up. While the card has not run yet, or still runs,
    /// the follow-up stays and this returns `None`.
    pub fn take_pending_ingest(&mut self, id: u64) -> Option<(PendingIngest, VaultPath, bool)> {
        let turn = self.turns.iter_mut().find(|t| t.id == id)?;
        turn.pending_ingest.as_ref()?;
        let item = turn.actions.as_ref()?.items.first()?;
        let done = match item.state {
            actions::ItemState::Done => Some((item.saved.clone(), false)),
            actions::ItemState::DoneAlready => Some((item.saved.clone(), true)),
            // Not run yet, or the group still runs.
            actions::ItemState::Pending => return None,
            actions::ItemState::Failed(_) | actions::ItemState::NotRun => None,
        };
        let pending = turn.pending_ingest.take()?;
        let (saved, already) = done?;
        Some((pending, saved?, already))
    }

    /// Drop the follow-up of turn `id`, for a card that was dismissed.
    pub fn clear_pending_ingest(&mut self, id: u64) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == id) {
            turn.pending_ingest = None;
        }
    }

    /// Resolve a `Thinking` turn into `Done`. Returns `false` (no-op) for an
    /// unknown id or a turn that isn't currently `Thinking` (stale completion).
    pub fn complete(
        &mut self,
        id: u64,
        answer: String,
        sources: Vec<AskSource>,
        actions: Option<actions::ActionGroup>,
    ) -> bool {
        self.complete_with_review(id, answer, sources, actions, &[], None)
    }

    /// [`Thread::complete`] for an answer that may explain notes without a fix
    /// card. For a lint turn with a non-empty `review` list, each note becomes a
    /// source numbered after the last one (a note that is a source already
    /// keeps its number), and a `Pages to review:` line with those numbers ends
    /// the answer. Any other turn ignores `review`. `usage` is the tokens of
    /// the answer, if the model reported them.
    pub fn complete_with_review(
        &mut self,
        id: u64,
        mut answer: String,
        mut sources: Vec<AskSource>,
        actions: Option<actions::ActionGroup>,
        review: &[VaultPath],
        usage: Option<crate::agent::llm::Usage>,
    ) -> bool {
        let Some(turn) = self.thinking_turn_mut(id) else {
            return false;
        };
        if turn.kind.lint_mode().is_some() && !review.is_empty() {
            let mut next = sources.iter().map(|s| s.ordinal).max().unwrap_or(0) + 1;
            let mut entries = Vec::with_capacity(review.len());
            for path in review {
                let ordinal = match sources.iter().find(|s| &s.path == path) {
                    Some(s) => s.ordinal,
                    None => {
                        let ordinal = next;
                        next += 1;
                        sources.push(AskSource::review(path.clone(), ordinal));
                        ordinal
                    }
                };
                entries.push(format!("{path} [{ordinal}]"));
            }
            answer.push_str(&format!("\n\nPages to review: {}", entries.join(", ")));
        }
        turn.answer = answer;
        turn.sources = sources;
        // A card of client steps is the first card of an ingest run (an
        // answer that proposed `ingest_note`): its follow-up waits for it.
        turn.pending_ingest = actions.as_ref().and_then(ingest_follow_up);
        turn.actions = actions;
        turn.usage = usage;
        turn.status = TurnStatus::Done;
        true
    }

    /// Record the coverage of turn `id`: the line under the answer, and the
    /// part of a long ingest source it read. A stale id changes nothing.
    pub fn set_coverage(&mut self, id: u64, coverage: Option<Coverage>) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == id) {
            if let TurnKind::Ingest { part, .. } = &mut turn.kind {
                *part = coverage.as_ref().and_then(|c| c.part);
            }
            turn.coverage = coverage.map(|c| c.line);
        }
    }

    /// Record the outcome of the action group of turn `id`. Returns `false`
    /// for a turn that no longer exists or has no group.
    pub fn finish_actions(
        &mut self,
        id: u64,
        results: Vec<(usize, Result<actions::ItemDone, String>)>,
    ) -> bool {
        let Some(group) = self
            .turns
            .iter_mut()
            .find(|t| t.id == id)
            .and_then(|t| t.actions.as_mut())
        else {
            return false;
        };
        group.finish(results);
        true
    }

    /// Keep `record` as the record of the last confirmed group, the one of
    /// turn `id`, and offer `Undo` on its card, in place of any earlier
    /// card. Nothing happens when the turn is gone, its group did not
    /// finish, or another group was confirmed after it (that group's record
    /// is the one to keep, even when this one finishes later).
    pub fn set_undo_record(&mut self, id: u64, record: kimun_core::UndoRecord) {
        if self.last_confirmed.is_some_and(|last| last != id) {
            return;
        }
        if self
            .group_mut(id)
            .is_none_or(|g| g.state != actions::GroupState::Finished)
        {
            return;
        }
        self.forget_undo();
        if let Some(group) = self.group_mut(id) {
            group.can_undo = true;
        }
        self.undo = Some((id, record));
    }

    /// Note that the group of turn `id` was confirmed: it is now the only
    /// group whose record the thread keeps, and the `Undo` of any earlier
    /// card goes.
    pub fn group_confirmed(&mut self, id: u64) {
        self.forget_undo();
        self.last_confirmed = Some(id);
    }

    /// Drop the record of the last confirmed group and the `Undo` of its
    /// card: a new group was confirmed.
    pub fn forget_undo(&mut self) {
        if let Some((id, _)) = self.undo.take()
            && let Some(group) = self.group_mut(id)
        {
            group.can_undo = false;
        }
    }

    /// Start the undo of the group of turn `id`: the group becomes
    /// `Undoing` and the record leaves the thread. `None` unless that group
    /// is the last confirmed one and offers `Undo`, and while the thread is
    /// [`Self::busy`].
    pub fn take_undo(&mut self, id: u64) -> Option<kimun_core::UndoRecord> {
        if self.busy() || self.undo.as_ref().is_none_or(|(owner, _)| *owner != id) {
            return None;
        }
        if !self.group_mut(id)?.begin_undo() {
            return None;
        }
        self.undo.take().map(|(_, record)| record)
    }

    /// Whether the group of turn `id` offers `Undo` now.
    pub fn can_undo(&self, id: u64) -> bool {
        self.turns
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.actions.as_ref())
            .is_some_and(|g| g.can_undo)
    }

    /// The action group of turn `id`, when it has one.
    pub fn group_mut(&mut self, id: u64) -> Option<&mut actions::ActionGroup> {
        self.turns
            .iter_mut()
            .find(|t| t.id == id)
            .and_then(|t| t.actions.as_mut())
    }

    /// Resolve a `Thinking` turn into `Error`. Same stale-completion rules as `complete`.
    pub fn fail(&mut self, id: u64, error: String) -> bool {
        let Some(turn) = self.thinking_turn_mut(id) else {
            return false;
        };
        turn.status = TurnStatus::Error(error);
        true
    }

    /// Whether a turn waits for its answer or an action group runs.
    pub fn busy(&self) -> bool {
        self.turns.iter().any(|t| {
            matches!(t.status, TurnStatus::Thinking)
                || t.actions.as_ref().is_some_and(|g| g.is_running())
        })
    }

    /// The id and action group of the selected turn, while the group is open.
    pub fn selected_open_group(&self) -> Option<(u64, &actions::ActionGroup)> {
        let turn = self.selected()?;
        let group = turn.actions.as_ref()?;
        group.is_open().then_some((turn.id, group))
    }

    /// [`Thread::regenerate_run`] that returns the question of the turn.
    /// Only tests call this.
    #[cfg(test)]
    pub fn regenerate(&mut self, id: u64) -> Option<String> {
        if !self.regenerate_run(id) {
            return None;
        }
        let turn = self.turns.iter().find(|t| t.id == id)?;
        Some(turn.question.clone())
    }

    /// Whether turn `id` can run again, or the plain message that says why
    /// not: it waits for its answer or its action group runs
    /// ([`session::BUSY`]), or it only starts an ingest
    /// ([`session::NO_REGENERATE_START`]). [`session::AskSession::regenerate`]
    /// asks this first, and [`Thread::regenerate_run`] applies it. An unknown turn
    /// is refused as busy: a frontend asks only for its selected turn.
    pub fn can_regenerate(&self, id: u64) -> Result<(), &'static str> {
        let Some(turn) = self.turns.iter().find(|t| t.id == id) else {
            return Err(session::BUSY);
        };
        let running = turn.actions.as_ref().is_some_and(|g| g.is_running());
        if matches!(turn.status, TurnStatus::Thinking) || running {
            return Err(session::BUSY);
        }
        if matches!(turn.status, TurnStatus::AwaitingApproval) {
            return Err(task::TASK_WAITS);
        }
        if turn.kind == TurnKind::IngestStart {
            return Err(session::NO_REGENERATE_START);
        }
        Ok(())
    }

    /// Rewind a `Done`/`Error` turn back to `Thinking`, keeping its sources
    /// and its kind, so [`Thread::turn_spec`] builds the same request again.
    /// `false`, changing nothing, when [`Thread::can_regenerate`] refuses:
    /// for example while the turn's action group runs, because the job still
    /// writes, its result would find no group, and the new answer could
    /// propose the same change.
    pub fn regenerate_run(&mut self, id: u64) -> bool {
        if self.can_regenerate(id).is_err() {
            return false;
        }
        // The card goes, and its `Undo` with it.
        if self.undo.as_ref().is_some_and(|(owner, _)| *owner == id) {
            self.undo = None;
        }
        let Some(turn) = self.turns.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        // A task asks for approval again: the estimate shows, and nothing
        // is sent before Approve.
        turn.status = match turn.mode {
            TurnMode::Chat => TurnStatus::Thinking,
            TurnMode::Task => TurnStatus::AwaitingApproval,
        };
        turn.actions = None;
        turn.usage = None;
        // The kind stays: a regenerate reads the same part again.
        turn.coverage = None;
        true
    }

    /// The last `HISTORY_WINDOW` `Done` turns before the newest in-flight
    /// (`Thinking`) turn, as `(question, answer)` pairs with
    /// citation markers stripped.
    pub fn history(&self) -> Vec<(String, String)> {
        let boundary = self
            .turns
            .iter()
            .rposition(|t| matches!(t.status, TurnStatus::Thinking))
            .unwrap_or(self.turns.len());
        // Want the LAST `HISTORY_WINDOW` Dones, not the first: `.rev()` needs
        // a `DoubleEndedIterator`, which `Filter` only gets because the slice
        // `.iter()` underneath it is one. `.rev().take(N)` then walks from
        // the end to grab those last N (in reverse order); the explicit
        // `.reverse()` below restores chronological order.
        let mut done: Vec<_> = self.turns[..boundary]
            .iter()
            .filter(|t| matches!(t.status, TurnStatus::Done))
            .rev()
            .take(HISTORY_WINDOW)
            .collect();
        done.reverse();
        done.into_iter()
            // The title, not the pasted text, and a plain note that the
            // pasted text is gone, so the model asks for it again.
            .map(|t| {
                (
                    paste::history_question(&t.question, &t.pasted),
                    citations::strip(&t.answer),
                )
            })
            .collect()
    }

    /// The currently selected turn, if any.
    pub fn selected(&self) -> Option<&Turn> {
        self.turns.get(self.selected)
    }

    /// Move the selection to the previous (older) turn, if any.
    pub fn select_prev(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Move the selection to the next (newer) turn, if any.
    pub fn select_next(&mut self) {
        if self.selected + 1 < self.turns.len() {
            self.selected += 1;
        }
    }

    /// Select the most recent turn.
    pub fn select_last(&mut self) {
        self.selected = self.turns.len().saturating_sub(1);
    }

    /// Select the turn at `idx` directly, clamped to the valid range.
    /// No-op on an empty thread — there is no turn to select.
    pub fn select_index(&mut self, idx: usize) {
        if self.turns.is_empty() {
            return;
        }
        self.selected = idx.min(self.turns.len() - 1);
    }

    /// Drop all turns and the vault context, resetting the thread.
    pub fn clear(&mut self) {
        self.turns.clear();
        self.selected = 0;
        self.context = Arc::default();
    }

    /// Whether this thread's vault has a wiki, as its vault context says.
    /// The save control offers a wiki page only then (spec Q25).
    pub fn has_wiki(&self) -> bool {
        self.context.has_wiki()
    }

    /// The vault context slot of this thread. An ask job holds it while it
    /// runs, so a job that started before a clear keeps the old slot.
    pub fn context_slot(&self) -> Arc<ContextSlot> {
        self.context.clone()
    }

    /// All turns, oldest first.
    pub fn turns(&self) -> &[Turn] {
        &self.turns
    }

    /// Whether the thread has no turns.
    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    fn bump(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn thinking_turn_mut(&mut self, id: u64) -> Option<&mut Turn> {
        self.turns
            .iter_mut()
            .find(|t| t.id == id && matches!(t.status, TurnStatus::Thinking))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_usage_line_counts_cached_input() {
        let usage = Usage {
            input: 1000,
            cached_input: 200,
            output: 50,
        };
        assert_eq!(usage_line(&usage), "1200 in · 50 out tokens");
    }

    #[test]
    fn regenerate_clears_the_group() {
        let mut t = Thread::default();
        let id = t.ask("q".into());
        let group = actions::ActionGroup::from_proposals(vec![], 1);
        assert!(group.is_some());
        assert!(t.complete(id, "a".into(), vec![], group));
        assert!(t.selected().unwrap().actions.is_some());
        assert!(t.regenerate(id).is_some());
        assert!(t.selected().unwrap().actions.is_none());
    }

    #[test]
    fn can_regenerate_names_why_a_turn_cannot_run_again() {
        let mut t = Thread::default();
        let id = t.ask("q".into());
        assert_eq!(t.can_regenerate(id), Err(session::BUSY), "still thinking");
        assert!(t.complete(id, "a".into(), vec![], None));
        assert_eq!(t.can_regenerate(id), Ok(()));
        let start = t.ask_ingest_start("Ingest x".into());
        let group = actions::ActionGroup::client(
            actions::ClientStep::ClipSource {
                url: "https://a.example/x".into(),
            },
            "Save".into(),
        );
        t.ingest_card(start, "Confirm".into(), group, true);
        assert_eq!(t.can_regenerate(start), Err(session::NO_REGENERATE_START));
        assert!(t.regenerate(start).is_none());
    }

    #[test]
    fn regenerate_is_refused_while_the_group_runs() {
        let mut t = Thread::default();
        let id = t.ask("q".into());
        let create = crate::agent::proposal::Proposal::CreateNote {
            path: "n".into(),
            text: "t".into(),
            zone: None,
            source: None,
            checked_for_duplicates: false,
        };
        let group = actions::ActionGroup::from_proposals(vec![create], 0);
        assert!(t.complete(id, "a".into(), vec![], group));
        assert!(t.group_mut(id).unwrap().begin().is_some());
        assert!(t.regenerate(id).is_none(), "the job is still writing");
        let turn = t.selected().unwrap();
        assert!(matches!(turn.status, TurnStatus::Done));
        assert_eq!(
            turn.actions.as_ref().unwrap().state,
            actions::GroupState::Running
        );
        t.group_mut(id)
            .unwrap()
            .finish(vec![(0, Ok(actions::ItemDone::default()))]);
        assert!(t.regenerate(id).is_some(), "a finished group allows it");
    }

    use super::*;

    fn ask_source(path: &str, ordinal: usize) -> AskSource {
        AskSource {
            path: VaultPath::new(path),
            heading: "h".into(),
            text: String::new(),
            ordinal,
            role: None,
            review: false,
        }
    }

    fn turn_with_sources(sources: Vec<AskSource>) -> Turn {
        Turn {
            id: 0,
            question: "q".into(),
            pasted: Vec::new(),
            answer: String::new(),
            sources,
            status: TurnStatus::Done,
            actions: None,
            kind: TurnKind::Question,
            pending_ingest: None,
            usage: None,
            coverage: None,
            continuations: 0,
            mode: Default::default(),
        }
    }

    #[test]
    fn source_for_citation_matches_by_ordinal_not_position() {
        // Sources deliberately shuffled: vec position 0 holds ordinal 3.
        let turn = turn_with_sources(vec![
            ask_source("c.md", 3),
            ask_source("a.md", 1),
            ask_source("b.md", 2),
        ]);
        // `[1]` resolves to the ordinal-1 source, wherever it sits in the vec.
        assert_eq!(
            turn.source_for_citation(1).unwrap().path.to_string(),
            "a.md"
        );
        assert_eq!(
            turn.source_for_citation(2).unwrap().path.to_string(),
            "b.md"
        );
        assert_eq!(
            turn.source_for_citation(3).unwrap().path.to_string(),
            "c.md"
        );
    }

    #[test]
    fn source_for_citation_returns_none_for_a_gap() {
        // Ordinal 2 was dropped: a `[2]` citation has no source to resolve to.
        let turn = turn_with_sources(vec![ask_source("a.md", 1), ask_source("c.md", 3)]);
        assert!(turn.source_for_citation(2).is_none());
    }

    #[test]
    fn nested_source_locates_via_the_innermost_heading() {
        use crate::ask::locate;
        // A note where the retrieved section sits under a nested heading. The
        // chunk text is absent verbatim, so resolution falls through to the
        // innermost-heading match — proving `match_heading` feeds `locate`.
        let src = AskSource {
            path: VaultPath::new("notes/book.md"),
            heading: readable_heading(&format!(
                "Chapter{}Section",
                kimun_core::note::BREADCRUMB_SEP
            )),
            text: "normalized, not verbatim".into(),
            ordinal: 1,
            role: None,
            review: false,
        };
        assert_eq!(src.heading, "Chapter \u{203a} Section");
        assert!(!src.heading.contains('\u{1f}'), "no control char leaks");
        let note = "# Chapter\nintro\n## Section\nthe real body\n";
        let r = locate::section_range(note, src.match_heading(), &src.text).unwrap();
        assert!(note[r].contains("the real body"));
    }

    fn done(thread: &mut Thread, q: &str, a: &str) {
        let id = thread.ask(q.to_string());
        assert!(thread.complete(id, a.to_string(), vec![], None));
    }

    #[test]
    fn ask_appends_a_thinking_turn_and_selects_it() {
        let mut t = Thread::default();
        let id = t.ask("q?".into());
        assert_eq!(t.turns().len(), 1);
        assert!(matches!(t.selected().unwrap().status, TurnStatus::Thinking));
        assert_eq!(t.selected().unwrap().id, id);
    }

    #[test]
    fn history_takes_last_five_done_turns_and_strips_citations() {
        let mut t = Thread::default();
        for i in 0..7 {
            done(&mut t, &format!("q{i}"), &format!("a{i} [1]"));
        }
        t.ask("new".into()); // the in-flight turn history is built for
        let h = t.history();
        assert_eq!(h.len(), 5);
        assert_eq!(h[0].0, "q2");
        assert_eq!(h[4].1, "a6"); // "[1]" stripped
    }

    #[test]
    fn stale_completion_is_dropped() {
        let mut t = Thread::default();
        let id = t.ask("q".into());
        t.clear();
        assert!(!t.complete(id, "late".into(), vec![], None));
        assert!(t.is_empty());
    }

    #[test]
    fn stale_fail_is_dropped() {
        let mut t = Thread::default();
        let id = t.ask("q".into());
        t.clear();
        assert!(!t.fail(id, "late error".into()));
        assert!(t.is_empty());
    }

    #[test]
    fn history_skips_error_turns_but_keeps_the_dones_around_them() {
        let mut t = Thread::default();
        done(&mut t, "q0", "a0");
        let err_id = t.ask("q1".into());
        t.fail(err_id, "boom".into());
        done(&mut t, "q2", "a2");
        let h = t.history();
        assert_eq!(h.len(), 2, "the Error turn itself is not in history");
        assert_eq!(h[0].0, "q0");
        assert_eq!(h[1].0, "q2");
    }

    #[test]
    fn regenerate_returns_none_for_unknown_id_or_a_thinking_turn() {
        let mut t = Thread::default();
        assert!(t.regenerate(999).is_none(), "unknown id");
        let id = t.ask("q".into()); // still Thinking
        assert!(
            t.regenerate(id).is_none(),
            "in-flight turn can't regenerate"
        );
    }

    #[test]
    fn select_prev_and_select_next_clamp_at_the_ends() {
        let mut t = Thread::default();
        done(&mut t, "q0", "a0");
        done(&mut t, "q1", "a1"); // selected == q1

        t.select_prev();
        assert_eq!(t.selected().unwrap().question, "q0");
        t.select_prev(); // already at 0: clamp, no panic
        assert_eq!(t.selected().unwrap().question, "q0");

        t.select_next();
        assert_eq!(t.selected().unwrap().question, "q1");
        t.select_next(); // already at the end: clamp
        assert_eq!(t.selected().unwrap().question, "q1");
    }

    #[test]
    fn select_index_clamps_to_valid_range_and_noops_on_empty() {
        let mut t = Thread::default();
        t.select_index(3); // empty thread: no-op, no panic
        assert!(t.selected().is_none());

        done(&mut t, "q0", "a0");
        done(&mut t, "q1", "a1");
        done(&mut t, "q2", "a2");
        t.select_index(1);
        assert_eq!(t.selected().unwrap().question, "q1");
        t.select_index(100);
        assert_eq!(
            t.selected().unwrap().question,
            "q2",
            "clamps to the last turn"
        );
    }

    #[test]
    fn regenerate_rewinds_a_done_turn_keeping_sources() {
        let mut t = Thread::default();
        let id = t.ask("q".into());
        let src = AskSource {
            path: kimun_core::nfs::VaultPath::new("a.md"),
            heading: "h".into(),
            text: "body".into(),
            ordinal: 1,
            role: None,
            review: false,
        };
        t.complete(id, "a".into(), vec![src], None);
        assert_eq!(t.regenerate(id).as_deref(), Some("q"));
        let turn = t.selected().unwrap();
        assert!(matches!(turn.status, TurnStatus::Thinking));
        assert_eq!(turn.sources.len(), 1, "regenerate reuses the same sources");
    }

    #[test]
    fn busy_and_selected_open_group_for_each_state() {
        let mut t = Thread::default();
        assert!(!t.busy());
        assert!(t.selected_open_group().is_none());
        let id = t.ask("q".into());
        assert!(t.busy(), "a pending turn");
        let create = crate::agent::proposal::Proposal::CreateNote {
            path: "n".into(),
            text: "t".into(),
            zone: None,
            source: None,
            checked_for_duplicates: false,
        };
        let group = actions::ActionGroup::from_proposals(vec![create], 0);
        assert!(t.complete(id, "a".into(), vec![], group));
        assert!(!t.busy(), "answered, group open");
        let (open_id, group) = t.selected_open_group().unwrap();
        assert_eq!(open_id, id);
        assert!(group.is_open());
        assert!(t.group_mut(id).unwrap().begin().is_some());
        assert!(t.busy(), "group running");
        assert!(t.selected_open_group().is_none());
        t.group_mut(id)
            .unwrap()
            .finish(vec![(0, Ok(actions::ItemDone::default()))]);
        assert!(!t.busy());
        assert!(t.selected_open_group().is_none());
    }

    #[test]
    fn a_review_source_round_trips() {
        let path = kimun_core::nfs::VaultPath::new("/wiki/a.md");
        let s = AskSource::review(path.clone(), 3);
        assert!(s.is_review());
        assert_eq!((s.path, s.ordinal), (path, 3));
        assert!(!review_src("/wiki/a.md", 1).is_review());
    }

    #[test]
    fn an_agent_passage_with_an_empty_heading_is_not_a_review_row() {
        let s = AskSource {
            path: kimun_core::nfs::VaultPath::new("/notes/a.md"),
            heading: String::new(),
            text: String::new(),
            ordinal: 1,
            role: None,
            review: false,
        };
        assert!(!s.is_review());
    }

    /// A review row shows its note's name, and a passage its heading.
    #[test]
    fn a_review_row_title_is_the_note_name() {
        let review = AskSource::review(kimun_core::nfs::VaultPath::new("wiki/honey-bees.md"), 3);
        assert_eq!(review.row_title(), "honey-bees");
        assert_eq!(review_src("/wiki/a.md", 1).row_title(), "h");
    }

    fn review_src(path: &str, ordinal: usize) -> AskSource {
        AskSource {
            path: kimun_core::nfs::VaultPath::new(path),
            heading: "h".into(),
            text: "body".into(),
            ordinal,
            role: None,
            review: false,
        }
    }

    fn paths(list: &[&str]) -> Vec<kimun_core::nfs::VaultPath> {
        list.iter().map(kimun_core::nfs::VaultPath::new).collect()
    }

    #[test]
    fn a_lint_answer_gets_a_pages_to_review_line_with_numbers_after_the_sources() {
        for mode in [lint::LintMode::Typed, lint::LintMode::Command] {
            let mut t = Thread::default();
            let id = t.ask_with("lint".into(), mode);
            let sources = vec![review_src("/wiki/x.md", 1), review_src("/wiki/y.md", 2)];
            let review = paths(&["/wiki/a.md", "/wiki/b.md"]);
            assert!(t.complete_with_review(
                id,
                "Two are stale [1].".into(),
                sources,
                None,
                &review,
                None
            ));
            let turn = t.selected().unwrap();
            assert_eq!(
                turn.answer,
                "Two are stale [1].\n\nPages to review: /wiki/a.md [3], /wiki/b.md [4]"
            );
            assert_eq!(turn.sources.len(), 4);
            assert_eq!(turn.source_for_citation(3).unwrap().path, review[0]);
            assert_eq!(turn.source_for_citation(4).unwrap().path, review[1]);
            assert_eq!(turn.source_for_citation(3).unwrap().text, "");
        }
    }

    #[test]
    fn a_review_path_that_is_already_a_source_reuses_its_number() {
        let mut t = Thread::default();
        let id = t.ask_lint();
        let sources = vec![review_src("/wiki/x.md", 1), review_src("/wiki/a.md", 2)];
        let review = paths(&["/wiki/a.md", "/wiki/b.md"]);
        t.complete_with_review(id, "Stale.".into(), sources, None, &review, None);
        let turn = t.selected().unwrap();
        assert_eq!(
            turn.answer,
            "Stale.\n\nPages to review: /wiki/a.md [2], /wiki/b.md [3]"
        );
        assert_eq!(turn.sources.len(), 3, "only b.md adds a row");
    }

    #[test]
    fn a_lint_answer_with_no_explain_only_findings_gets_no_line() {
        let mut t = Thread::default();
        let id = t.ask_lint();
        t.complete_with_review(id, "Clean.".into(), vec![], None, &[], None);
        let turn = t.selected().unwrap();
        assert_eq!(turn.answer, "Clean.");
        assert!(turn.sources.is_empty());
    }

    #[test]
    fn a_normal_answer_is_unchanged() {
        let mut t = Thread::default();
        let id = t.ask("q".into());
        // Even a stray review list changes nothing outside a lint turn.
        t.complete_with_review(
            id,
            "Plain [1].".into(),
            vec![review_src("/a.md", 1)],
            None,
            &paths(&["/wiki/a.md"]),
            None,
        );
        let turn = t.selected().unwrap();
        assert_eq!(turn.answer, "Plain [1].");
        assert_eq!(turn.sources.len(), 1);
    }

    #[test]
    fn ask_lint_creates_a_turn_titled_lint_wiki_with_command_mode() {
        let mut t = Thread::default();
        let id = t.ask_lint();
        let turn = t.selected().unwrap();
        assert_eq!(turn.id, id);
        assert_eq!(turn.question, "Lint wiki");
        assert_eq!(turn.kind, TurnKind::Lint(lint::LintMode::Command));
        assert!(matches!(turn.status, TurnStatus::Thinking));
        let plain = t.ask("q".into());
        assert_eq!(t.selected().unwrap().id, plain);
        assert_eq!(t.selected().unwrap().kind, TurnKind::Question);
    }

    #[test]
    fn regenerate_keeps_the_lint_mode() {
        let mut t = Thread::default();
        let id = t.ask_with("lint".into(), lint::LintMode::Typed);
        t.complete(id, "a".into(), vec![], None);
        assert_eq!(t.regenerate(id).as_deref(), Some("lint"));
        let turn = t.selected().unwrap();
        assert_eq!(turn.kind, TurnKind::Lint(lint::LintMode::Typed));
    }

    /// A regenerate replays the kind: for every kind of turn that asks the
    /// model, the request after the regenerate is the request the turn sent
    /// first. The turn that starts an ingest asks no model, so it has none.
    #[test]
    fn a_regenerate_rebuilds_the_spec_of_each_kind() {
        let path = VaultPath::note_path_from("sources/long");
        let part = SourcePart {
            number: 2,
            parts: 3,
            skipped_chars: 0,
        };
        let mut t = Thread::default();
        let question = t.ask_pasted("q".into(), vec!["pasted".into()]);
        let lint = t.ask_with("lint".into(), lint::LintMode::Typed);
        let menu_lint = t.ask_lint();
        let ingest = t.ask_ingest("Ingest long".into(), path.clone());
        let ingest_part = t.ask_ingest_part("Ingest long: part 2".into(), path.clone(), part);
        let results = vec![ActionResult {
            label: "Create n".into(),
            outcome: crate::agent::run::ActionOutcome::Done,
        }];
        let continuation = t.ask_continuation(question, results.clone()).unwrap();
        let lint_continuation = t.ask_continuation(lint, results).unwrap();
        let task = t.ask_task("a big job".into());
        assert!(t.approve_task(task));
        let history = vec![("h".to_string(), "a".to_string())];
        for id in [
            question,
            lint,
            menu_lint,
            ingest,
            ingest_part,
            continuation,
            lint_continuation,
            task,
        ] {
            let first = t.turn_spec(id, history.clone()).expect("a spec");
            assert!(t.complete(id, "a".into(), vec![], None));
            assert!(t.regenerate_run(id), "turn {id} runs again");
            assert_eq!(t.turn_spec(id, history.clone()), Some(first));
        }
        let spec = |t: &Thread, id| t.turn_spec(id, Vec::new()).unwrap();
        assert_eq!(spec(&t, question).question, "q");
        assert_eq!(spec(&t, question).pasted, vec!["pasted".to_string()]);
        assert_eq!(spec(&t, lint).kind, TurnKind::Lint(lint::LintMode::Typed));
        assert_eq!(
            spec(&t, ingest_part).kind,
            TurnKind::Ingest {
                path,
                part: Some(part)
            }
        );
        assert_eq!(spec(&t, continuation).question, "q");
        assert_eq!(spec(&t, task).limits, crate::agent::run::Limits::TASK);
        assert_eq!(spec(&t, question).limits, crate::agent::run::Limits::CHAT);
        assert_eq!(
            spec(&t, lint_continuation).kind.lint_mode(),
            Some(lint::LintMode::Typed),
            "a continuation of a lint turn runs the check again"
        );
        let TurnKind::Continuation(c) = spec(&t, lint_continuation).kind else {
            panic!("a continuation");
        };
        assert_eq!(c.lint, Some(lint::LintMode::Typed));

        let start = t.ask_ingest_start("Ingest x".into());
        assert_eq!(t.turn_spec(start, Vec::new()), None, "it asks no model");
        assert!(t.fail(start, "no such note".into()));
        assert!(!t.regenerate_run(start));
    }

    /// A turn that `ingest_now` turned into an ingest follow-up regenerates
    /// as an ingest read with chat limits, as its first run did: a task reads
    /// the source again, and so does a continuation (not the continuation).
    #[test]
    fn a_turn_converted_by_ingest_now_regenerates_as_an_ingest() {
        let path = VaultPath::note_path_from("sources/page");
        let ingest = TurnKind::Ingest {
            path: path.clone(),
            part: None,
        };
        let mut t = Thread::default();
        let task = t.ask_task("add the page to the wiki".into());
        assert!(t.approve_task(task));
        let parent = t.ask("q".into());
        assert!(t.complete(parent, "a".into(), vec![], None));
        let continuation = t.ask_continuation(parent, Vec::new()).unwrap();
        for id in [task, continuation] {
            assert!(t.ingest_now(id, "Ingest page".into(), path.clone()));
            let first = t.turn_spec(id, Vec::new()).unwrap();
            assert_eq!(first.kind, ingest);
            assert_eq!(first.limits, Limits::CHAT);
            assert!(t.complete(id, "a".into(), vec![], None));
            assert!(t.regenerate_run(id));
            assert_eq!(t.turn_spec(id, Vec::new()), Some(first));
        }
    }

    #[test]
    fn history_for_the_next_question_holds_no_report() {
        let mut t = Thread::default();
        let a = t.ask_lint();
        t.complete(a, "Found 2 orphans.".into(), vec![], None);
        let b = t.ask_with("lint".into(), lint::LintMode::Typed);
        t.complete(b, "Clean.".into(), vec![], None);
        t.ask("next".into());
        let history = t.history();
        assert_eq!(
            history,
            vec![
                ("Lint wiki".to_string(), "Found 2 orphans.".to_string()),
                ("lint".to_string(), "Clean.".to_string()),
            ]
        );
        for (q, a) in &history {
            assert_ne!(q, lint::LINT_QUESTION);
            assert!(!a.contains("notes_checked"));
        }
    }
}
