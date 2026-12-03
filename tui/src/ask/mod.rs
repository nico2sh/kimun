pub mod actions;
pub mod agent_input;
pub mod agent_output;
pub mod availability;
pub mod citations;
pub mod engine;
pub mod ingest;
pub mod jobs;
pub mod lint;
pub mod locate;
pub mod markdown;
pub mod role;
pub mod save;
pub mod server_request;
pub mod session;
pub mod vault_context;
pub mod wiki_check;

use std::sync::Arc;

use crate::agent::context::VaultContext;
use crate::server_client::dto::ChunkResult;
use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;
use kimun_core::note::BREADCRUMB_SEP;

pub use role::NoteRole;

/// How many trailing `Done` turns feed the conversation history sent to the
/// Ask engine (the in-app agent or the server).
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
    /// The chunk's journal date (`YYYY-MM-DD`), when the note is a dated journal
    /// entry — carried separately from `heading` so the two render as distinct,
    /// spaced elements. `None` for a non-journal note.
    pub date: Option<String>,
    pub score: f64,
    pub text: String,
    /// The 1-based `[n]` citation number this source answers to — the explicit
    /// pairing every citation lookup keys on, never vec position. Normalized to
    /// be non-zero at construction (see [`AskSource::from_chunk`]), so no
    /// downstream lookup ever sees the wire's `0` "absent" sentinel.
    pub ordinal: usize,
    /// The role of the note in a wiki vault, for the Sources view. `None` in
    /// a plain vault and for a note with no role.
    pub role: Option<NoteRole>,
}

impl AskSource {
    /// A review row of a lint answer: it names a page the answer only
    /// explains, so it has no heading, no text and no score.
    pub fn review(path: VaultPath, ordinal: usize) -> Self {
        Self {
            path,
            heading: String::new(),
            date: None,
            score: 0.0,
            text: String::new(),
            ordinal,
            role: None,
        }
    }

    /// Whether this is a review row built by [`AskSource::review`].
    pub fn is_review(&self) -> bool {
        self.heading.is_empty() && self.text.is_empty() && self.score == 0.0
    }

    /// Whether the row shows a similarity score. A review row has none, and
    /// neither has a passage of the in-app agent, which ranks by no
    /// similarity (its score is 0).
    pub fn shows_score(&self) -> bool {
        !self.is_review() && self.score > 0.0
    }

    /// Build from a wire chunk at 0-based `position` in its list. The ordinal is
    /// normalized ONCE, here: a server that sends it wins; a `0` (older server
    /// that omits the field) falls back to `position + 1`, which reproduces the
    /// old vec-order convention. Every consumer downstream sees a real ordinal.
    ///
    /// For a journal chunk the wire `title` arrives date-prefixed (e.g.
    /// `2026-04-08Afternoon` — the date stem glued to the section heading with
    /// no separator). We strip that prefix here, keeping `date` and `heading`
    /// separate, mirroring the prompt builder's title handling
    /// (`llmclients::build_prompt`) so both surfaces agree.
    ///
    /// A nested-section chunk's title is core's breadcrumb — the heading path
    /// joined with the control-char [`BREADCRUMB_SEP`] (`"Chapter\x1fSection"`).
    /// We split it and re-join with a readable `HEADING_JOINER` so the raw
    /// separator never reaches a Sources row or the reader title; the innermost
    /// segment (which drives section matching in `locate`) is recovered by
    /// [`AskSource::match_heading`].
    pub fn from_chunk(position: usize, c: ChunkResult) -> Self {
        let stripped = strip_date_prefix(&c.title, c.date.as_deref());
        let heading = readable_heading(&stripped);
        Self {
            path: VaultPath::new(&c.path),
            heading,
            date: c.date,
            score: c.similarity_score,
            text: c.content,
            ordinal: if c.ordinal == 0 {
                position + 1
            } else {
                c.ordinal
            },
            role: None,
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

    /// The heading with its date rejoined for a single-line title (the source
    /// reader's panel title): `"2026-04-08 · Afternoon"` for a journal entry,
    /// the bare heading otherwise.
    pub fn display_heading(&self) -> String {
        match &self.date {
            Some(date) if !self.heading.is_empty() => format!("{date} · {}", self.heading),
            Some(date) => date.clone(),
            None => self.heading.clone(),
        }
    }
}

/// Strip a leading journal `date` prefix from a wire `title`, mirroring the
/// server prompt builder's logic (`llmclients::build_prompt`): trim, drop the
/// date prefix if present, trim again. With no date, or a title that doesn't
/// start with it, the (trimmed) title is returned unchanged.
fn strip_date_prefix(title: &str, date: Option<&str>) -> String {
    let trimmed = title.trim();
    match date {
        Some(date) => trimmed
            .strip_prefix(date)
            .map(|rest| rest.trim().to_string())
            .unwrap_or_else(|| trimmed.to_string()),
        None => trimmed.to_string(),
    }
}

/// A turn's lifecycle.
pub enum TurnStatus {
    Thinking,
    Done,
    Error(String),
}

/// One question/answer exchange (CONTEXT.md: **Turn**). Always knows its own sources.
pub struct Turn {
    pub id: u64,
    pub question: String,
    pub answer: String,
    pub sources: Vec<AskSource>,
    pub status: TurnStatus,
    /// The note actions the model proposed, awaiting or past the user's choice.
    pub actions: Option<actions::ActionGroup>,
    /// How the turn relates to the wiki lint report. A regenerate runs the
    /// check again with this mode.
    pub lint: jobs::LintMode,
    /// Set on the turn that starts an ingest: it has a first card, or it
    /// failed. It makes no server call, so it cannot be regenerated.
    pub ingest_start: bool,
    /// The first card of an ingest is open or running. The follow-up starts
    /// when it finishes well.
    pub pending_ingest: Option<PendingIngest>,
    /// The note an ingest follow-up reads. A regenerate reads it again.
    pub ingest_path: Option<VaultPath>,
    /// The tokens of the answer, for the usage line under it. Only an answer
    /// of the in-app agent has them.
    pub usage: Option<crate::agent::llm::Usage>,
}

/// What a turn with a first card remembers for the follow-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingIngest {
    /// The vault is a wiki: the follow-up proposes wiki changes.
    pub wiki: bool,
}

impl Turn {
    /// The usage line under the answer: `<input> in · <output> out tokens`,
    /// or `None` for an answer that reports no usage (the server's).
    pub fn usage_line(&self) -> Option<String> {
        self.usage.as_ref().map(agent_output::usage_line)
    }

    /// Resolve a `[n]` citation to the source it addresses — matched by the
    /// source's `ordinal`, NOT its position in `sources`. This is the single
    /// seam every citation lookup goes through, so the pairing survives any
    /// reorder of the sources vec. `None` for a citation with no matching
    /// source (a gap — e.g. the model cited `[2]` but ordinal 2 was dropped).
    pub fn source_for_citation(&self, n: usize) -> Option<&AskSource> {
        self.sources.iter().find(|s| s.ordinal == n)
    }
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
}

impl Thread {
    /// Append a new `Thinking` turn for `question`, select it, and return its id.
    /// Only tests start a plain turn this way.
    #[cfg(test)]
    pub fn ask(&mut self, question: String) -> u64 {
        self.ask_with(question, jobs::LintMode::Off)
    }

    /// Append a `Thinking` turn for the lint run of the leader menu: the user
    /// sees [`lint::LINT_TITLE`], and the turn runs in `Command` mode.
    pub fn ask_lint(&mut self) -> u64 {
        self.ask_with(lint::LINT_TITLE.to_string(), jobs::LintMode::Command)
    }

    /// Append a `Thinking` turn for `question` that runs in `lint` mode.
    pub fn ask_with(&mut self, question: String, lint: jobs::LintMode) -> u64 {
        let id = self.bump();
        self.turns.push(Turn {
            id,
            question,
            answer: String::new(),
            sources: vec![],
            status: TurnStatus::Thinking,
            actions: None,
            lint,
            ingest_start: false,
            pending_ingest: None,
            ingest_path: None,
            usage: None,
        });
        self.selected = self.turns.len() - 1;
        id
    }

    /// Append a `Thinking` turn titled `title` for the start of an ingest. The
    /// vault is asked what the first card is, and the answer settles the turn
    /// ([`Thread::ingest_card`], [`Thread::ingest_now`] or `fail`). No server call.
    pub fn ask_ingest_start(&mut self, title: String) -> u64 {
        let id = self.ask_with(title, jobs::LintMode::Off);
        if let Some(turn) = self.turns.last_mut() {
            turn.ingest_start = true;
        }
        id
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
        turn.ingest_start = false;
        turn.ingest_path = Some(path);
        true
    }

    /// Append the `Thinking` follow-up turn of an ingest that reads `path`.
    pub fn ask_ingest(&mut self, title: String, path: VaultPath) -> u64 {
        let id = self.ask_with(title, jobs::LintMode::Off);
        if let Some(turn) = self.turns.last_mut() {
            turn.ingest_path = Some(path);
        }
        id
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
        self.complete_with_review(id, answer, sources, actions, &[])
    }

    /// [`Thread::complete`] for an answer that may explain notes without a fix
    /// card. For a lint turn with a non-empty `review` list, each note becomes a
    /// source numbered after the last one (a note that is a source already
    /// keeps its number), and a `Pages to review:` line with those numbers ends
    /// the answer. Any other turn ignores `review`.
    pub fn complete_with_review(
        &mut self,
        id: u64,
        mut answer: String,
        mut sources: Vec<AskSource>,
        actions: Option<actions::ActionGroup>,
        review: &[VaultPath],
    ) -> bool {
        let Some(turn) = self.thinking_turn_mut(id) else {
            return false;
        };
        if turn.lint != jobs::LintMode::Off && !review.is_empty() {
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
        turn.actions = actions;
        turn.status = TurnStatus::Done;
        true
    }

    /// Record the tokens of the answer of turn `id`, once it is `Done`.
    /// Returns `false` for a turn that is gone or not done.
    pub fn set_usage(&mut self, id: u64, usage: Option<crate::agent::llm::Usage>) -> bool {
        match self.turns.iter_mut().find(|t| t.id == id) {
            Some(turn) if matches!(turn.status, TurnStatus::Done) => {
                turn.usage = usage;
                true
            }
            _ => false,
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

    /// Rewind a `Done`/`Error` turn back to `Thinking`, keeping its sources, and
    /// return its question so the caller can re-issue the request. Refused
    /// while the turn's action group runs: the job still writes, its result
    /// would find no group, and the new answer could propose the same change.
    /// Only tests call this; production uses [`Thread::regenerate_run`].
    #[cfg(test)]
    pub fn regenerate(&mut self, id: u64) -> Option<String> {
        self.regenerate_run(id).map(|(question, _)| question)
    }

    /// Whether turn `id` can run again, or the plain message that says why
    /// not: it waits for its answer or its action group runs
    /// ([`session::BUSY`]), or it only starts an ingest
    /// ([`session::NO_REGENERATE_START`]). Both frontends ask this before a
    /// regenerate, and [`Thread::regenerate_run`] applies it. An unknown turn
    /// is refused as busy: a frontend asks only for its selected turn.
    pub fn can_regenerate(&self, id: u64) -> Result<(), &'static str> {
        let Some(turn) = self.turns.iter().find(|t| t.id == id) else {
            return Err(session::BUSY);
        };
        let running = turn.actions.as_ref().is_some_and(|g| g.is_running());
        if matches!(turn.status, TurnStatus::Thinking) || running {
            return Err(session::BUSY);
        }
        if turn.ingest_start {
            return Err(session::NO_REGENERATE_START);
        }
        Ok(())
    }

    /// `Thread::regenerate` (test-only) that also returns the lint mode of the turn, so
    /// the caller starts the job in the same mode.
    pub fn regenerate_run(&mut self, id: u64) -> Option<(String, jobs::LintMode)> {
        self.can_regenerate(id).ok()?;
        let turn = self.turns.iter_mut().find(|t| t.id == id)?;
        turn.status = TurnStatus::Thinking;
        turn.actions = None;
        turn.usage = None;
        Some((turn.question.clone(), turn.lint))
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
            .map(|t| (t.question.clone(), citations::strip(&t.answer)))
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
        let create = crate::server_client::ProposedAction::CreateNote {
            path: "n".into(),
            text: "t".into(),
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
    use crate::server_client::dto::ChunkResult;

    fn ask_source(path: &str, ordinal: usize) -> AskSource {
        AskSource {
            path: VaultPath::new(path),
            heading: "h".into(),
            date: None,
            score: 1.0,
            text: String::new(),
            ordinal,
            role: None,
        }
    }

    fn turn_with_sources(sources: Vec<AskSource>) -> Turn {
        Turn {
            id: 0,
            question: "q".into(),
            answer: String::new(),
            sources,
            status: TurnStatus::Done,
            actions: None,
            lint: jobs::LintMode::Off,
            ingest_start: false,
            pending_ingest: None,
            ingest_path: None,
            usage: None,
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
    fn from_chunk_falls_back_to_position_when_ordinal_absent() {
        let wire = ChunkResult {
            path: "a.md".into(),
            title: "t".into(),
            date: None,
            content: String::new(),
            hash: String::new(),
            similarity_score: 0.9,
            ordinal: 0, // older server: field absent → 0
        };
        // 0-based position 4 → 1-based ordinal 5.
        assert_eq!(AskSource::from_chunk(4, wire).ordinal, 5);
    }

    #[test]
    fn from_chunk_honors_a_server_assigned_ordinal() {
        let wire = ChunkResult {
            path: "a.md".into(),
            title: "t".into(),
            date: None,
            content: String::new(),
            hash: String::new(),
            similarity_score: 0.9,
            ordinal: 7,
        };
        // Server ordinal wins over position.
        assert_eq!(AskSource::from_chunk(0, wire).ordinal, 7);
    }

    #[test]
    fn from_chunk_splits_a_date_prefixed_journal_title() {
        // The server glues the date stem onto the section heading with no
        // separator ("2026-04-08Afternoon"); date and heading must come apart.
        let wire = ChunkResult {
            path: "journal/2026-04-08.md".into(),
            title: "2026-04-08Afternoon".into(),
            date: Some("2026-04-08".into()),
            content: String::new(),
            hash: String::new(),
            similarity_score: 0.9,
            ordinal: 1,
        };
        let src = AskSource::from_chunk(0, wire);
        assert_eq!(src.heading, "Afternoon");
        assert_eq!(src.date.as_deref(), Some("2026-04-08"));
        assert_eq!(src.display_heading(), "2026-04-08 · Afternoon");
    }

    #[test]
    fn from_chunk_renders_a_nested_breadcrumb_title_readably() {
        // A nested-section chunk's title is core's breadcrumb, joined with the
        // control-char separator; it must render as "Chapter › Section" and the
        // raw U+001F must never survive.
        let wire = ChunkResult {
            path: "notes/book.md".into(),
            title: format!("Chapter{}Section", kimun_core::note::BREADCRUMB_SEP),
            date: None,
            content: String::new(),
            hash: String::new(),
            similarity_score: 0.5,
            ordinal: 1,
        };
        let src = AskSource::from_chunk(0, wire);
        assert_eq!(src.heading, "Chapter \u{203a} Section");
        assert!(!src.heading.contains('\u{1f}'), "no control char leaks");
        assert_eq!(src.display_heading(), "Chapter \u{203a} Section");
        // Section matching keys on the innermost segment only.
        assert_eq!(src.match_heading(), "Section");
    }

    #[test]
    fn nested_source_locates_via_the_innermost_heading() {
        use crate::ask::locate;
        // A note where the retrieved section sits under a nested heading. The
        // chunk text is absent verbatim, so resolution falls through to the
        // innermost-heading match — proving `match_heading` feeds `locate`.
        let wire = ChunkResult {
            path: "notes/book.md".into(),
            title: format!("Chapter{}Section", kimun_core::note::BREADCRUMB_SEP),
            date: None,
            content: "normalized, not verbatim".into(),
            hash: String::new(),
            similarity_score: 0.5,
            ordinal: 1,
        };
        let src = AskSource::from_chunk(0, wire);
        let note = "# Chapter\nintro\n## Section\nthe real body\n";
        let r = locate::section_range(note, src.match_heading(), &src.text).unwrap();
        assert!(note[r].contains("the real body"));
    }

    #[test]
    fn from_chunk_leaves_a_non_journal_title_unchanged() {
        let wire = ChunkResult {
            path: "notes/ideas.md".into(),
            title: "Project Ideas".into(),
            date: None,
            content: String::new(),
            hash: String::new(),
            similarity_score: 0.5,
            ordinal: 1,
        };
        let src = AskSource::from_chunk(0, wire);
        assert_eq!(src.heading, "Project Ideas");
        assert_eq!(src.date, None);
        assert_eq!(src.display_heading(), "Project Ideas");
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
            date: None,
            score: 0.9,
            text: "body".into(),
            ordinal: 1,
            role: None,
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
        let create = crate::server_client::ProposedAction::CreateNote {
            path: "n".into(),
            text: "t".into(),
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

    fn review_src(path: &str, ordinal: usize) -> AskSource {
        AskSource {
            path: kimun_core::nfs::VaultPath::new(path),
            heading: "h".into(),
            date: None,
            score: 1.0,
            text: "body".into(),
            ordinal,
            role: None,
        }
    }

    fn paths(list: &[&str]) -> Vec<kimun_core::nfs::VaultPath> {
        list.iter().map(kimun_core::nfs::VaultPath::new).collect()
    }

    #[test]
    fn a_lint_answer_gets_a_pages_to_review_line_with_numbers_after_the_server_sources() {
        for mode in [jobs::LintMode::Typed, jobs::LintMode::Command] {
            let mut t = Thread::default();
            let id = t.ask_with("lint".into(), mode);
            let sources = vec![review_src("/wiki/x.md", 1), review_src("/wiki/y.md", 2)];
            let review = paths(&["/wiki/a.md", "/wiki/b.md"]);
            assert!(t.complete_with_review(
                id,
                "Two are stale [1].".into(),
                sources,
                None,
                &review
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
        t.complete_with_review(id, "Stale.".into(), sources, None, &review);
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
        t.complete_with_review(id, "Clean.".into(), vec![], None, &[]);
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
        assert_eq!(turn.lint, jobs::LintMode::Command);
        assert!(matches!(turn.status, TurnStatus::Thinking));
        let plain = t.ask("q".into());
        assert_eq!(t.selected().unwrap().id, plain);
        assert_eq!(t.selected().unwrap().lint, jobs::LintMode::Off);
    }

    #[test]
    fn regenerate_keeps_the_lint_mode() {
        let mut t = Thread::default();
        let id = t.ask_with("lint".into(), jobs::LintMode::Typed);
        t.complete(id, "a".into(), vec![], None);
        assert_eq!(
            t.regenerate_run(id),
            Some(("lint".to_string(), jobs::LintMode::Typed))
        );
        assert_eq!(t.selected().unwrap().lint, jobs::LintMode::Typed);
    }

    #[test]
    fn history_for_the_next_question_holds_no_report() {
        let mut t = Thread::default();
        let a = t.ask_lint();
        t.complete(a, "Found 2 orphans.".into(), vec![], None);
        let b = t.ask_with("lint".into(), jobs::LintMode::Typed);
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
