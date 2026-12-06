//! [`AskSession`]: one Ask conversation and its flows, shared by both
//! frontends. It owns the thread, the Ask engine and the vault, and it runs
//! every flow of a turn: a question, a typed run (lint, ingest, task), the
//! jobs' results ([`AskSession::on_data`]), and the card's confirm, dismiss
//! and undo. Each call returns what the frontend must show ([`Effects`], or a
//! small result), and the session never calls back into a view. A frontend
//! keeps its keys, drawing, scroll and focus, and renders from
//! [`AskSession::thread`].

use std::sync::Arc;

use kimun_core::nfs::VaultPath;
use kimun_core::{ActionEffect, NoteChange, NoteVault};

use crate::agent::context::SourcePart;
use crate::agent::run::ActionOutcome;
use crate::ask::actions::{ActionGroup, GroupState, ItemAction, ItemDone};
use crate::ask::engine::AskEngine;
use crate::ask::ingest::{
    IngestArg, IngestStart, card_answer, follow_up_title, parse_ingest, plan_start, start_title,
};
use crate::ask::jobs::AskJob;
use crate::ask::lint::LintMode;
use crate::ask::lint::is_lint_word;
use crate::ask::task::{TurnMode, parse_task};
use crate::ask::{Thread, TurnKind, TurnSpec, TurnStatus};
use crate::logic::message::{AppMessage, AppTx, AskData, FileOp};

/// What a call changed that the frontend shows: the frontend maps it to its
/// scroll and redraw.
#[must_use]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Effects {
    /// The turn the call settled: its answer or error landed, or its
    /// ingest start brought its first card, its error or its follow-up.
    /// The frontend redraws it.
    pub settled: Option<u64>,
    /// The settled turn is the selected one: bring its end into view.
    pub follow: bool,
    /// A new turn started and is selected (the next part of a long source,
    /// an ingest follow-up, a continuation): bring it into view.
    pub started: bool,
}

/// What [`AskSession::submit_lint`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LintStart {
    /// The lint turn began.
    Started,
    /// Ask is busy: nothing started. The caller shows [`BUSY`].
    Busy,
    /// No Ask engine: nothing started and nothing is shown.
    NoEngine,
}

/// The title of a continuation turn: Ask asks the model again with the
/// results of the group the user confirmed.
pub const CONTINUATION_TITLE: &str = "Next step after your changes";

/// What a frontend says when a typed run is refused because Ask is busy.
pub const BUSY: &str = "Ask is busy. Try again when the answer is done.";

/// Why the turn that starts an ingest cannot run again: it asked the vault,
/// not the model.
pub const NO_REGENERATE_START: &str =
    "This turn only starts an ingest, so it cannot run again. Type the ingest again.";

/// The message of an ingest turn that cannot ask the model, because Ask has
/// no AI provider.
pub const NO_CLIENT: &str = "Ask has no AI provider, so the ingest stopped.";

/// What typed text did: the shared check of both question boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// A typed `lint` or `ingest <arg>` while Ask is busy: nothing started.
    /// The caller shows [`BUSY`] and keeps the typed text.
    Busy,
    /// A plain question: nothing started, the caller sends it as usual.
    Question,
    /// A typed `lint` run: `true` when its turn started (without an Ask engine
    /// nothing happens and the caller leaves the box as it is).
    Lint(bool),
    /// A typed `ingest <arg>`: `true` when its start turn began (without an
    /// Ask engine or vault nothing happens).
    Ingest(bool),
    /// A typed `task: <text>`: `true` when its turn began, showing the
    /// estimate and waiting for Approve. Nothing was sent. Without an Ask
    /// engine nothing happens.
    Task(bool),
    /// A `task:` with nothing after it: nothing started. The caller shows
    /// [`crate::ask::task::TASK_HINT`] and keeps the typed text.
    TaskHint,
}

/// Whether the typed text starts a Lint or an Ingest run, not a question.
fn is_typed_run(text: &str) -> bool {
    is_lint_word(text) || parse_ingest(text).is_some()
}

/// The title of the follow-up turn that reads part `part` of the source at
/// `source`: `Ingest <name>: part 2 of 3`.
fn part_title(source: &VaultPath, part: &SourcePart) -> String {
    format!(
        "Ingest {}: part {} of {}",
        source.get_clean_name(),
        part.number,
        part.parts
    )
}

/// One Ask conversation: the thread, the Ask engine that answers (`None`
/// when no AI provider is set up: the thread stays readable and nothing is
/// asked), and the vault the questions are about (`None` until the frontend
/// sets it). Each jobs' message goes back on the `tx` the call is given.
#[derive(Default)]
pub struct AskSession {
    thread: Thread,
    engine: Option<AskEngine>,
    vault: Option<Arc<NoteVault>>,
}

impl AskSession {
    /// An empty conversation about `vault`, answered by `engine`.
    pub fn new(engine: Option<AskEngine>, vault: Option<Arc<NoteVault>>) -> Self {
        Self {
            thread: Thread::default(),
            engine,
            vault,
        }
    }

    pub fn thread(&self) -> &Thread {
        &self.thread
    }

    /// The thread, for the frontend's view state: the selection, and the
    /// card's own controls (details, zone switch).
    pub fn thread_mut(&mut self) -> &mut Thread {
        &mut self.thread
    }

    pub fn engine(&self) -> Option<&AskEngine> {
        self.engine.as_ref()
    }

    /// Set (or clear) the Ask engine. `None` stops new asks; the thread
    /// stays.
    pub fn set_engine(&mut self, engine: Option<AskEngine>) {
        self.engine = engine;
    }

    pub fn vault(&self) -> Option<&Arc<NoteVault>> {
        self.vault.as_ref()
    }

    pub fn set_vault(&mut self, vault: Option<Arc<NoteVault>>) {
        self.vault = vault;
    }

    // ── The jobs' results ────────────────────────────────────────────────

    /// Settle a job's result on the thread, in the one order that is safe,
    /// so no frontend has to remember it:
    ///
    /// - `AnswerReady`: the turn completes or fails (a stale id changes
    ///   nothing). Then a part of a long source with no card leaves nothing
    ///   to decide, so the next part starts at once.
    /// - `ActionsDone`: the notices go out before the results are recorded,
    ///   then the follow-up starts: the ingest follow-up, the next part, or a
    ///   continuation.
    /// - `UndoDone`: the outcome is recorded and the notices go out.
    /// - `IngestStart`: the start turn gets its first card, the follow-up at
    ///   once, or the error.
    ///
    /// `ReaderNote` is for the source reader: it changes nothing here.
    pub fn on_data(&mut self, data: AskData, tx: &AppTx) -> Effects {
        match data {
            AskData::AnswerReady {
                turn_id,
                result,
                actions,
                review,
                usage,
                coverage,
            } => {
                let selected = self.selected_id() == Some(turn_id);
                let landed = match result {
                    Ok((answer, sources)) => {
                        let done = self.thread.complete_with_review(
                            turn_id, answer, sources, actions, &review, usage,
                        );
                        if done {
                            self.thread.set_coverage(turn_id, coverage.map(|c| *c));
                        }
                        done
                    }
                    Err(e) => self.thread.fail(turn_id, e),
                };
                if !landed {
                    return Effects::default();
                }
                Effects {
                    settled: Some(turn_id),
                    follow: selected,
                    started: self.continue_parts(turn_id, tx),
                }
            }
            AskData::ActionsDone {
                turn_id,
                results,
                record,
            } => Effects {
                started: self.actions_done(turn_id, results, record, tx),
                ..Effects::default()
            },
            AskData::UndoDone { turn_id, result } => {
                self.undo_done(turn_id, result, tx);
                Effects::default()
            }
            AskData::IngestStart { turn_id, start } => {
                let selected = self.selected_id() == Some(turn_id);
                self.handle_ingest_start(turn_id, start, tx);
                Effects {
                    settled: Some(turn_id),
                    follow: selected,
                    started: false,
                }
            }
            AskData::ReaderNote { .. } => Effects::default(),
        }
    }

    fn selected_id(&self) -> Option<u64> {
        self.thread.selected().map(|t| t.id)
    }

    // ── The card ─────────────────────────────────────────────────────────

    /// Tick or untick item `index` of the group of turn `id`.
    pub fn toggle_item(&mut self, id: u64, index: usize) {
        if let Some(group) = self.thread.group_mut(id) {
            group.toggle(index);
        }
    }

    /// Dismiss the group of turn `id`, and forget the ingest follow-up it
    /// held. A group that is not open (it runs or it ran) keeps its
    /// follow-up. A dismissed part of a long source is decided, so the next
    /// part starts.
    pub fn dismiss(&mut self, id: u64, tx: &AppTx) -> Effects {
        if self.thread.group_mut(id).is_some_and(|g| g.dismiss()) {
            self.thread.clear_pending_ingest(id);
        }
        Effects {
            started: self.continue_parts(id, tx),
            ..Effects::default()
        }
    }

    /// Start the job for the ticked items of turn `id`. Without a vault the
    /// group stays open; `begin` itself refuses a second start.
    pub fn confirm(&mut self, id: u64, tx: &AppTx) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let Some(group) = self.thread.group_mut(id) else {
            return;
        };
        let Some(items) = group.begin() else {
            return;
        };
        let generated_by = group.generated_by.clone();
        // Only the last confirmed group can be undone: this one replaces it.
        self.thread.group_confirmed(id);
        crate::ask::jobs::spawn_run_actions(vault, id, items, generated_by, tx.clone());
    }

    /// Undo the group of turn `id`, the last confirmed group (CONTEXT.md:
    /// **Group undo**). The job restores the notes the group changed, removes
    /// the ones it created, and skips any note edited since; it delivers
    /// `AskData::UndoDone`. Nothing happens without a vault, or when that group
    /// does not offer `Undo`. While a turn thinks or a group runs (the "Next
    /// step" turn after a confirm), it starts nothing and gives
    /// `Err(`[`BUSY`]`)`: the caller shows it, as for Clear.
    pub fn undo(&mut self, id: u64, tx: &AppTx) -> Result<(), &'static str> {
        if self.thread.busy() {
            return Err(BUSY);
        }
        let Some(vault) = self.vault.clone() else {
            return Ok(());
        };
        let Some(record) = self.thread.take_undo(id) else {
            return Ok(());
        };
        crate::ask::jobs::spawn_undo(vault, id, record, tx.clone());
        Ok(())
    }

    /// Record the outcome of an undo on the group of turn `turn_id`, then tell
    /// the editor and the file list about each note: a restored note reloads
    /// from disk and shows in its folder again, a removed one is gone, and an
    /// undone move is a rename back. The vault context is built again on the
    /// next question.
    fn undo_done(
        &mut self,
        turn_id: u64,
        result: Result<kimun_core::UndoReport, String>,
        tx: &AppTx,
    ) {
        if let Some(group) = self.thread.group_mut(turn_id) {
            group.finish_undo(&result);
        }
        let Ok(report) = result else {
            return;
        };
        self.thread.context_slot().reset();
        // An undone move is one rename back, so an open note follows its
        // file instead of being closed (and its buffer flushed to the
        // removed path) and the other end listed as new.
        let in_move = |path: &VaultPath| {
            report
                .renamed
                .iter()
                .any(|(from, to)| from.is_like(path) || to.is_like(path))
        };
        for (from, to) in &report.renamed {
            tx.send(AppMessage::FileOp(FileOp::Renamed {
                from: from.clone(),
                to: to.clone(),
            }))
            .ok();
        }
        for path in report.restored.iter().filter(|p| !in_move(p)) {
            tx.send(AppMessage::NoteReloadFromDisk(path.clone())).ok();
            tx.send(AppMessage::FileOp(FileOp::Created(path.clone())))
                .ok();
        }
        for path in report.removed.iter().filter(|p| !in_move(p)) {
            tx.send(AppMessage::FileOp(FileOp::Deleted(path.clone())))
                .ok();
        }
    }

    // ── Asking ───────────────────────────────────────────────────────────

    /// Spawn the ask job for a turn, with the Ask engine, the vault and context
    /// slot of the thread, and `spec`. It delivers `AskData::AnswerReady` on
    /// `tx`. A new turn and a regenerate both come here, so both take fresh
    /// sources, and an ingest follow-up reads its note again.
    fn spawn_ask(&self, engine: &AskEngine, tx: &AppTx, spec: TurnSpec) {
        tokio::spawn(crate::ask::jobs::ask(AskJob {
            engine: engine.clone(),
            vault: self.vault.clone(),
            slot: self.thread.context_slot(),
            spec,
            tx: tx.clone(),
        }));
    }

    /// Spawn the job of turn `id` with `history`, with the request the turn
    /// builds ([`Thread::turn_spec`]). `false`, spawning nothing, without an
    /// Ask engine, for an unknown turn and for the turn that starts an
    /// ingest.
    fn spawn_turn(&self, tx: &AppTx, id: u64, history: Vec<(String, String)>) -> bool {
        let Some(engine) = &self.engine else {
            return false;
        };
        let Some(spec) = self.thread.turn_spec(id, history) else {
            return false;
        };
        self.spawn_ask(engine, tx, spec);
        true
    }

    /// Send a plain question: add its turn, selected, and spawn the ask job.
    /// The history is read before the turn is added. Returns the id of the
    /// new turn. Both apps use this path for [`Typed::Question`]: the
    /// question is `ask_pasted`, which is also what `Thread::ask` does.
    /// Without an Ask engine the turn is added and nothing is asked, so a
    /// frontend checks for one first.
    pub fn submit_question(&mut self, question: String, pasted: Vec<String>, tx: &AppTx) -> u64 {
        let history = self.thread.history();
        let turn_id = self.thread.ask_pasted(question, pasted);
        self.spawn_turn(tx, turn_id, history);
        turn_id
    }

    /// Start the lint run: a turn that shows `Lint wiki`, and the job that runs
    /// the wiki check. While the thread is busy it starts nothing and returns
    /// [`LintStart::Busy`]. Without an Ask engine it does nothing, so no turn is left
    /// `Thinking` for ever.
    pub fn submit_lint(&mut self, tx: &AppTx) -> LintStart {
        if self.thread.busy() {
            return LintStart::Busy;
        }
        if self.engine.is_none() {
            return LintStart::NoEngine;
        }
        let history = self.thread.history();
        let turn_id = self.thread.ask_lint();
        self.spawn_turn(tx, turn_id, history);
        LintStart::Started
    }

    /// Check the typed text. A message that starts with `task:` begins a task:
    /// its estimate shows, and nothing runs before
    /// [`AskSession::approve_task`], so it is allowed while Ask is busy, like
    /// a plain question. The word `lint` alone starts a typed Lint run (a
    /// turn that shows the typed text, `LintMode::Typed`). `ingest <url or
    /// note>` starts an ingest. Anything else is left to the caller as a
    /// question. On a started run the caller clears its box and follows the
    /// new turn. While the thread is busy (see [`Thread::busy`]) a typed run
    /// is refused with [`Typed::Busy`]; a plain question is still allowed.
    pub fn start_typed(&mut self, text: &str, tx: &AppTx) -> Typed {
        if let Some(task) = parse_task(text) {
            if task.is_empty() {
                return Typed::TaskHint;
            }
            if self.engine.is_none() {
                return Typed::Task(false);
            }
            // CONTEXT.md: **Task mode**. The turn shows the estimate and
            // waits: nothing goes to the AI provider before Approve.
            self.thread.ask_task(task.to_string());
            return Typed::Task(true);
        }
        if self.thread.busy() && is_typed_run(text) {
            return Typed::Busy;
        }
        if let Some(arg) = parse_ingest(text) {
            return Typed::Ingest(self.submit_ingest_start(arg, tx));
        }
        if !is_lint_word(text) {
            return Typed::Question;
        }
        if self.engine.is_none() {
            return Typed::Lint(false);
        }
        let question = text.trim().to_string();
        let history = self.thread.history();
        let turn_id = self.thread.ask_with(question, LintMode::Typed);
        self.spawn_turn(tx, turn_id, history);
        Typed::Lint(true)
    }

    /// The user approved the estimate of task `id`: run it with
    /// [`Limits::TASK`](crate::agent::run::Limits::TASK), as an ordinary turn
    /// with higher limits. Every change it proposes is a card with its own
    /// Confirm. A task that came back from a
    /// regenerate of a continuation sends its results again. Returns `false`,
    /// and leaves the turn waiting, without an Ask engine or when the turn does
    /// not wait for approval.
    pub fn approve_task(&mut self, id: u64, tx: &AppTx) -> bool {
        if self.engine.is_none() {
            return false;
        }
        if !self.thread.approve_task(id) {
            return false;
        }
        let history = self.thread.history();
        self.spawn_turn(tx, id, history)
    }

    /// The user cancelled task `id`: the estimate goes and the turn keeps the
    /// line [`crate::ask::task::TASK_CANCELLED`]. Nothing was sent. `false`
    /// unless the turn waited for approval.
    pub fn cancel_task(&mut self, id: u64) -> bool {
        self.thread.cancel_task(id)
    }

    /// Run the turn `id` again with the request of its kind
    /// ([`Thread::turn_spec`]): an ingest follow-up reads its note again, a
    /// continuation sends its question and results again, any other turn asks
    /// its question again. All re-retrieve, so the answer brings fresh sources.
    /// A task asks for approval again: its estimate shows.
    ///
    /// `Err` with the reason to show when the turn cannot run again
    /// ([`Thread::can_regenerate`]: it is in flight, its group runs, or it
    /// only starts an ingest). `Ok(false)`, the turn left alone, without an
    /// Ask engine or for an ingest turn without a vault. `Ok(true)` when the
    /// turn is asked again.
    pub fn regenerate(&mut self, id: u64, tx: &AppTx) -> Result<bool, &'static str> {
        self.thread.can_regenerate(id)?;
        if self.engine.is_none() {
            return Ok(false);
        }
        let ingest = self
            .thread
            .turns()
            .iter()
            .any(|t| t.id == id && matches!(t.kind, TurnKind::Ingest { .. }));
        if ingest && self.vault.is_none() {
            return Ok(false);
        }
        if !self.thread.regenerate_run(id) {
            return Ok(false);
        }
        // A task asks for approval again: its estimate shows, and the run
        // starts on Approve.
        if self
            .thread
            .turns()
            .iter()
            .any(|t| t.id == id && t.mode == TurnMode::Task)
        {
            return Ok(true);
        }
        let history = self.thread.history();
        Ok(self.spawn_turn(tx, id, history))
    }

    // ── Ingest ───────────────────────────────────────────────────────────

    /// Start `ingest <arg>`: a turn that asks the vault how the ingest begins.
    /// The answer comes back as `AskData::IngestStart`, for
    /// [`AskSession::on_data`]. With no Ask engine or no vault nothing
    /// happens and this returns `false`.
    pub fn submit_ingest_start(&mut self, arg: IngestArg, tx: &AppTx) -> bool {
        if self.engine.is_none() {
            return false;
        }
        let Some(vault) = self.vault.clone() else {
            return false;
        };
        let turn_id = self.thread.ask_ingest_start(start_title(&arg));
        let tx = tx.clone();
        tokio::spawn(async move {
            let start = plan_start(&vault, arg).await;
            let _ = tx.send(AppMessage::Ask(AskData::IngestStart { turn_id, start }));
        });
        true
    }

    /// Settle the start turn `turn_id` with what the vault found: the first card,
    /// the follow-up at once, or the error as the turn's message.
    fn handle_ingest_start(
        &mut self,
        turn_id: u64,
        start: Result<IngestStart, String>,
        tx: &AppTx,
    ) {
        match start {
            Ok(IngestStart::Card { group, wiki }) => {
                self.thread
                    .ingest_card(turn_id, card_answer(wiki).to_string(), group, wiki);
            }
            Ok(IngestStart::Now { .. }) if self.engine.is_none() => {
                self.thread.fail(turn_id, NO_CLIENT.to_string());
            }
            Ok(IngestStart::Now { path, wiki }) => {
                let title = follow_up_title(&path, wiki, false);
                let history = self.thread.history();
                if self.thread.ingest_now(turn_id, title, path) {
                    self.spawn_turn(tx, turn_id, history);
                }
            }
            Err(e) => {
                self.thread.fail(turn_id, e);
            }
        }
    }

    /// After the first card ran: when it finished well, start the follow-up with
    /// the note it saved. A failed or dismissed card starts nothing. Returns
    /// `true` when a follow-up turn was added. Without an Ask engine the follow-up
    /// stays for a later call.
    pub(crate) fn continue_ingest(&mut self, turn_id: u64, tx: &AppTx) -> bool {
        if self.engine.is_none() {
            return false;
        }
        let Some((pending, path, already)) = self.thread.take_pending_ingest(turn_id) else {
            return false;
        };
        self.submit_ingest(path, pending.wiki, already, tx)
    }

    /// Start the follow-up turn of an ingest: it reads `path` and asks the model
    /// for the changes. With no Ask engine nothing happens and this returns `false`.
    pub(crate) fn submit_ingest(
        &mut self,
        path: VaultPath,
        wiki: bool,
        already: bool,
        tx: &AppTx,
    ) -> bool {
        if self.engine.is_none() {
            return false;
        }
        let history = self.thread.history();
        let turn_id = self
            .thread
            .ask_ingest(follow_up_title(&path, wiki, already), path);
        self.spawn_turn(tx, turn_id, history)
    }

    /// Start the next part of a long source after the user decided on the
    /// part of turn `turn_id` (spec Q10): the next part runs as a new
    /// follow-up turn with its own card. Returns `true` when a turn was added.
    ///
    /// The user decides by confirming the card (any outcome of the run), by
    /// dismissing it, or there is nothing to decide because the answer brought
    /// no card. A confirm with every item unticked decides nothing: the group
    /// does not run (`ActionGroup::begin` gives `None`), the card stays open,
    /// and the user dismisses it to go on. So this runs after an answer
    /// lands, after a dismiss, and after a confirmed group ran.
    ///
    /// Nothing starts without an Ask engine, while the card is open or runs,
    /// for a turn that failed or still thinks, after the last part that is read,
    /// and when the turn is no longer the last of the thread: a question typed
    /// after it, or Clear, stops the parts that remain. A failed part stops them
    /// too; a regenerate of that part goes on from there.
    fn continue_parts(&mut self, turn_id: u64, tx: &AppTx) -> bool {
        if self.engine.is_none() {
            return false;
        }
        let Some(turn) = self.thread.turns().last().filter(|t| t.id == turn_id) else {
            return false;
        };
        let TurnKind::Ingest {
            path,
            part: Some(part),
        } = &turn.kind
        else {
            return false;
        };
        let (path, part) = (path.clone(), *part);
        if !part.has_next() || !matches!(turn.status, TurnStatus::Done) {
            return false;
        }
        let decided = turn
            .actions
            .as_ref()
            .is_none_or(|g| !matches!(g.state, GroupState::Open | GroupState::Running));
        if !decided {
            return false;
        }
        let next = SourcePart {
            number: part.number + 1,
            ..part
        };
        let history = self.thread.history();
        let id = self
            .thread
            .ask_ingest_part(part_title(&path, &next), path, next);
        self.spawn_turn(tx, id, history)
    }

    /// Settle a finished action run for turn `turn_id`, in the one order that is
    /// safe: read the notices while the group is still `Running`, record the
    /// results, send the notices on `tx` (a reload of each changed note, and the
    /// file messages), then start the follow-up of a first ingest card that
    /// finished well. Sending the notices here means a frontend cannot get the
    /// order wrong: after the results are recorded the notices would be empty and
    /// a stale editor buffer could overwrite the confirmed change. Returns `true`
    /// when a follow-up turn was added. A turn that is gone does nothing.
    fn actions_done(
        &mut self,
        turn_id: u64,
        results: Vec<(usize, Result<ItemDone, String>)>,
        record: Option<kimun_core::UndoRecord>,
        tx: &AppTx,
    ) -> bool {
        let notices = self
            .thread
            .group_mut(turn_id)
            .map(|g| action_notices(g, &results))
            .unwrap_or_default();
        // An item that ran may have changed the vault: a rename, a new page, a property fix or a regroup.
        // The thread's vault context (with its wiki catalogue) is then stale, so the next question builds
        // it again. A group stops at its first failure, so any result means an item ran.
        if !results.is_empty() {
            self.thread.context_slot().reset();
        }
        self.thread.finish_actions(turn_id, results);
        if let Some(record) = record {
            self.thread.set_undo_record(turn_id, record);
        }
        for notice in notices {
            tx.send(notice).ok();
        }
        self.continue_ingest(turn_id, tx)
            || self.continue_parts(turn_id, tx)
            || self.continue_with_results(turn_id, tx)
    }

    /// After a confirmed group ran: start a continuation turn that asks the
    /// question again with the result of each item (CONTEXT.md: **Action
    /// group**), so the model can propose the next step. Every proposal of the
    /// continuation is a new card with its own Confirm: nothing here writes.
    /// Returns `true` when a turn was added.
    ///
    /// Nothing starts without an Ask engine, when no item ran, after
    /// [`MAX_CONTINUATIONS`] continuations of one user message, and for any
    /// group of an ingest run: the first card (client steps) starts the ingest
    /// follow-up instead, and the follow-up's own group ends the run.
    ///
    /// [`MAX_CONTINUATIONS`]: crate::agent::run::MAX_CONTINUATIONS
    fn continue_with_results(&mut self, turn_id: u64, tx: &AppTx) -> bool {
        if self.engine.is_none() {
            return false;
        }
        let Some(turn) = self.thread.turns().iter().find(|t| t.id == turn_id) else {
            return false;
        };
        if turn.kind.is_ingest() {
            return false;
        }
        let Some(group) = turn.actions.as_ref() else {
            return false;
        };
        let client = group
            .items
            .iter()
            .any(|i| matches!(i.action, ItemAction::Client(_)));
        if group.state != GroupState::Finished || client {
            return false;
        }
        let results = group.results();
        if results.iter().all(|r| r.outcome == ActionOutcome::NotRun) {
            return false;
        }
        let history = self.thread.history();
        let Some(id) = self.thread.ask_continuation(turn_id, results) else {
            return false;
        };
        self.spawn_turn(tx, id, history)
    }
}

/// The messages that tell the editor and the file list about the confirmed
/// actions that succeeded, mapped from what core reports each one changed
/// ([`ItemDone::effect`]); see `effect_notices`. A client step that saved
/// a note reports it `FileOp::Created`. Mirrors `ActionGroup::finish`:
/// nothing unless the group is `Running`, and nothing from the first failure
/// on.
fn action_notices(
    group: &ActionGroup,
    results: &[(usize, Result<ItemDone, String>)],
) -> Vec<AppMessage> {
    if group.state != GroupState::Running {
        return Vec::new();
    }
    let mut notices = Vec::new();
    for (index, result) in results {
        let Ok(done) = result else {
            break;
        };
        let Some(item) = group.items.get(*index) else {
            continue;
        };
        match &item.action {
            ItemAction::Vault(_) => effect_notices(&done.effect, &mut notices),
            // A client step saved a note: the file list shows it.
            ItemAction::Client(_) => {
                if let Some(path) = &done.saved {
                    notices.push(AppMessage::FileOp(FileOp::Created(path.clone())));
                }
            }
        }
    }
    notices
}

/// The messages the sibling flows send for each change core reports: a
/// note rewritten in place reloads from disk (an open editor must not keep,
/// and later save, the old text), a new note is `FileOp::Created`, and a note
/// written that may be new (an append, a log or journal entry, a group page)
/// gets both, since on an existing note `Created` only refreshes a listing.
/// A move is `FileOp::Renamed`, so an open note follows its file. A change
/// never names the vault root, whose `Created` would make the Files drawer
/// jump to it.
fn effect_notices(effect: &ActionEffect, notices: &mut Vec<AppMessage>) {
    for change in &effect.changes {
        match change {
            NoteChange::Created(path) => {
                notices.push(AppMessage::FileOp(FileOp::Created(path.clone())));
            }
            NoteChange::Changed(path) => {
                notices.push(AppMessage::NoteReloadFromDisk(path.clone()));
            }
            NoteChange::Written(path) => {
                notices.push(AppMessage::NoteReloadFromDisk(path.clone()));
                notices.push(AppMessage::FileOp(FileOp::Created(path.clone())));
            }
            NoteChange::Renamed { from, to } => {
                notices.push(AppMessage::FileOp(FileOp::Renamed {
                    from: from.clone(),
                    to: to.clone(),
                }));
            }
            NoteChange::Deleted(path) => {
                notices.push(AppMessage::FileOp(FileOp::Deleted(path.clone())));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kimun_core::nfs::VaultPath;
    use kimun_core::{NoteVault, WikiInitOptions};

    use super::*;
    use crate::agent::proposal::Proposal;
    use crate::agent::testing::ScriptedLlm;
    use crate::ask::actions::{ActionGroup, ClientStep, ItemAction, ItemDone, ItemState};
    use crate::ask::ingest::IngestArg;
    use crate::ask::lint::LintMode;
    use crate::ask::{Thread, TurnKind, TurnStatus};
    use crate::logic::message::{AppMessage, AppTx, AskData, FileOp};

    type Stub = ScriptedLlm;

    type Rx = tokio::sync::mpsc::UnboundedReceiver<AppMessage>;

    async fn setup(wiki: bool) -> (Arc<Stub>, AskEngine, Arc<NoteVault>, AppTx, Rx) {
        let vault = crate::test_support::temp_vault("ask_session").await;
        if wiki {
            vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        }
        let stub = Arc::new(Stub::always("Done.", Default::default()));
        let engine = AskEngine::with_llm(vault.clone(), stub.clone());
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        (stub, engine, vault, tx, rx)
    }

    /// A session over `thread`, answered by `engine`, about `vault`.
    fn session(
        thread: Thread,
        engine: Option<&AskEngine>,
        vault: Option<&Arc<NoteVault>>,
    ) -> AskSession {
        let mut s = AskSession::new(engine.cloned(), vault.cloned());
        *s.thread_mut() = thread;
        s
    }

    /// A thread with one finished turn that holds a group of two appends.
    fn thread_with_group() -> (Thread, u64) {
        let mut thread = Thread::default();
        let id = thread.ask("q".into());
        let group = ActionGroup::from_proposals(
            vec![
                Proposal::AppendNote {
                    path: "a".into(),
                    text: "t".into(),
                    zone: None,
                },
                Proposal::AppendNote {
                    path: "b".into(),
                    text: "t".into(),
                    zone: None,
                },
            ],
            0,
        )
        .unwrap();
        assert!(thread.complete(id, "ok".into(), vec![], Some(group)));
        (thread, id)
    }

    #[tokio::test]
    async fn confirm_sends_one_job_and_refuses_a_second() {
        let (_stub, _client, vault, tx, mut rx) = setup(false).await;
        let (thread, id) = thread_with_group();
        let mut s = session(thread, None, Some(&vault));
        s.confirm(id, &tx);
        let Some(AppMessage::Ask(AskData::ActionsDone {
            turn_id, results, ..
        })) = rx.recv().await
        else {
            panic!("expected ActionsDone");
        };
        assert_eq!(turn_id, id);
        assert_eq!(results.len(), 2);
        assert_eq!(
            s.thread_mut().group_mut(id).unwrap().state,
            crate::ask::actions::GroupState::Running
        );
        assert!(s.thread_mut().group_mut(id).unwrap().begin().is_none());
        s.confirm(id, &tx);
        // Once every sender is gone the channel ends: a second job would
        // have delivered a message first.
        drop(tx);
        assert!(rx.recv().await.is_none(), "no second job");
    }

    #[tokio::test]
    async fn confirm_without_a_vault_leaves_the_group_open() {
        let (_stub, _client, _vault, tx, _rx) = setup(false).await;
        let (thread, id) = thread_with_group();
        let mut s = session(thread, None, None);
        s.confirm(id, &tx);
        assert_eq!(
            s.thread_mut().group_mut(id).unwrap().state,
            crate::ask::actions::GroupState::Open
        );
    }

    #[test]
    fn dismiss_closes_the_group() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let (thread, id) = thread_with_group();
        let mut s = session(thread, None, None);
        assert_eq!(s.dismiss(id, &tx), Effects::default());
        assert_eq!(
            s.thread_mut().group_mut(id).unwrap().state,
            crate::ask::actions::GroupState::Dismissed
        );
    }

    #[tokio::test]
    async fn dismissing_a_clip_card_forgets_the_follow_up() {
        let (_stub, engine, vault, tx, mut rx) = setup(true).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut s, &tx, &mut rx, arg).await;
        let id = s.thread().turns()[0].id;
        assert!(s.thread().turns()[0].pending_ingest.is_some());
        let _ = s.dismiss(id, &tx);
        assert!(s.thread().turns()[0].pending_ingest.is_none());
        assert!(!s.continue_ingest(id, &tx));
        assert_eq!(s.thread().turns().len(), 1);
    }

    #[tokio::test]
    async fn dismiss_while_the_clip_card_runs_keeps_the_follow_up() {
        let (_stub, engine, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut s = AskSession::new(Some(engine), Some(vault));
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut s, &tx, &mut rx, arg).await;
        let id = s.thread().turns()[0].id;
        s.thread_mut().group_mut(id).unwrap().begin().unwrap();
        let _ = s.dismiss(id, &tx);
        assert!(s.thread().turns()[0].pending_ingest.is_some());
        let done = ItemDone {
            saved: Some(saved),
            already: false,
            ..Default::default()
        };
        s.thread_mut().finish_actions(id, vec![(0, Ok(done))]);
        assert!(s.continue_ingest(id, &tx));
    }

    #[tokio::test]
    async fn confirm_with_nothing_ticked_runs_nothing_and_keeps_the_follow_up() {
        let (_stub, engine, vault, tx, mut rx) = setup(true).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut s, &tx, &mut rx, arg).await;
        let id = s.thread().turns()[0].id;
        s.toggle_item(id, 0);
        s.confirm(id, &tx);
        assert_eq!(
            s.thread_mut().group_mut(id).unwrap().state,
            crate::ask::actions::GroupState::Open
        );
        assert!(s.thread().turns()[0].pending_ingest.is_some());
    }

    #[test]
    fn tick_toggles_an_item_by_turn_id() {
        let (thread, id) = thread_with_group();
        let mut s = session(thread, None, None);
        assert!(s.thread_mut().group_mut(id).unwrap().items[1].ticked);
        s.toggle_item(id, 1);
        assert!(!s.thread_mut().group_mut(id).unwrap().items[1].ticked);
        s.toggle_item(id, 1);
        assert!(s.thread_mut().group_mut(id).unwrap().items[1].ticked);
        s.toggle_item(9999, 0);
    }

    #[tokio::test]
    async fn lint_without_an_engine_does_nothing() {
        let (_stub, engine, _vault, tx, _rx) = setup(false).await;
        let mut s = AskSession::default();
        assert_eq!(s.submit_lint(&tx), LintStart::NoEngine);
        assert!(s.thread().is_empty());
        s.set_engine(Some(engine));
        assert_eq!(s.submit_lint(&tx), LintStart::Started);
        let turn = s.thread().selected().unwrap();
        assert_eq!(turn.question, "Lint wiki");
        assert_eq!(turn.kind, TurnKind::Lint(LintMode::Command));
    }

    #[tokio::test]
    async fn typed_lint_starts_a_typed_lint_turn() {
        let (_stub, engine, vault, tx, _rx) = setup(true).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        let typed = s.start_typed(" Lint ", &tx);
        assert_eq!(typed, Typed::Lint(true));
        let turn = s.thread().selected().unwrap();
        assert_eq!(turn.question, "Lint");
        assert_eq!(turn.kind, TurnKind::Lint(LintMode::Typed));
        let mut empty = AskSession::default();
        assert_eq!(empty.start_typed("lint", &tx), Typed::Lint(false));
        assert!(empty.thread().is_empty());
    }

    #[tokio::test]
    async fn typed_ingest_starts_an_ingest_start_turn() {
        let (_stub, engine, vault, tx, mut rx) = setup(true).await;
        let mut s = AskSession::new(Some(engine), Some(vault.clone()));
        let typed = s.start_typed("ingest https://a.example/x", &tx);
        assert_eq!(typed, Typed::Ingest(true));
        assert_eq!(s.thread().turns().len(), 1);
        assert!(matches!(
            rx.recv().await,
            Some(AppMessage::Ask(AskData::IngestStart { .. }))
        ));
        let mut none = AskSession::new(None, Some(vault));
        assert_eq!(none.start_typed("ingest b", &tx), Typed::Ingest(false));
        assert!(none.thread().is_empty());
    }

    #[tokio::test]
    async fn a_quoted_note_name_of_several_words_starts_an_ingest() {
        let (_stub, engine, vault, tx, _rx) = setup(true).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        let typed = s.start_typed("ingest \"Bee health\"", &tx);
        assert_eq!(typed, Typed::Ingest(true));
        assert_eq!(s.thread().turns().len(), 1);
    }

    #[tokio::test]
    async fn other_text_is_left_as_a_question() {
        let (_stub, engine, vault, tx, _rx) = setup(true).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        for text in [
            "lint the wiki",
            "what is ingest",
            "ingest a b",
            "ingest \"a b",
            "",
            "why?",
        ] {
            assert_eq!(s.start_typed(text, &tx), Typed::Question, "{text}");
        }
        assert!(s.thread().is_empty());
    }

    #[tokio::test]
    async fn submit_question_sends_one_job() {
        let (_stub, engine, vault, tx, mut rx) = setup(false).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        let id = s.submit_question("why?".into(), Vec::new(), &tx);
        let turn = s.thread().selected().unwrap();
        assert_eq!(turn.id, id);
        assert_eq!(turn.question, "why?");
        assert_eq!(turn.kind, TurnKind::Question);
        assert!(matches!(
            rx.recv().await,
            Some(AppMessage::Ask(AskData::AnswerReady { turn_id, .. })) if turn_id == id
        ));
        assert!(rx.try_recv().is_err(), "one job, one answer");
    }

    #[tokio::test]
    async fn a_typed_run_is_refused_while_busy_and_a_question_is_not() {
        let (_stub, engine, vault, tx, _rx) = setup(true).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        s.thread_mut().ask("pending".into());
        for text in ["lint", "ingest https://a.example/x", "ingest note"] {
            assert_eq!(s.start_typed(text, &tx), Typed::Busy, "{text}");
        }
        assert_eq!(s.thread().turns().len(), 1, "no second run started");
        assert_eq!(s.start_typed("why?", &tx), Typed::Question);
    }

    /// Start `ingest <arg>` and settle its start turn with what the vault
    /// found.
    async fn start(s: &mut AskSession, tx: &AppTx, rx: &mut Rx, arg: IngestArg) {
        assert!(s.submit_ingest_start(arg, tx));
        let Some(AppMessage::Ask(data @ AskData::IngestStart { .. })) = rx.recv().await else {
            panic!("expected IngestStart");
        };
        let _ = s.on_data(data, tx);
    }

    #[tokio::test]
    async fn an_ingest_start_with_a_url_in_a_wiki_vault_makes_the_clip_card_and_no_model_call() {
        let (stub, engine, vault, tx, mut rx) = setup(true).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut s, &tx, &mut rx, arg).await;
        let turn = &s.thread().turns()[0];
        assert!(matches!(turn.status, TurnStatus::Done));
        assert!(turn.pending_ingest.is_some_and(|i| i.wiki));
        let item = &turn.actions.as_ref().unwrap().items[0];
        let ItemAction::Client(step) = &item.action else {
            panic!("a client step");
        };
        assert_eq!(
            step,
            &ClientStep::ClipSource {
                url: "https://a.example/x".into()
            }
        );
        assert!(stub.prompts().is_empty());
    }

    #[tokio::test]
    async fn an_ingest_start_settles_its_turn_and_follows_it_only_when_selected() {
        let (_stub, engine, vault, tx, _rx) = setup(true).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        let start = s.thread_mut().ask_ingest_start("Ingest x".into());
        let other = s.thread_mut().ask("other".into());
        s.thread_mut().complete(other, "a".into(), vec![], None);
        let data = |turn_id| AskData::IngestStart {
            turn_id,
            start: Err("no such note".into()),
        };
        let effects = s.on_data(data(start), &tx);
        assert_eq!(effects.settled, Some(start));
        assert!(!effects.follow, "another turn is selected");
        let selected = s.thread_mut().ask_ingest_start("Ingest y".into());
        assert!(s.on_data(data(selected), &tx).follow);
    }

    #[tokio::test]
    async fn an_ingest_start_without_an_engine_or_vault_starts_nothing() {
        let (_stub, engine, vault, tx, _rx) = setup(false).await;
        let arg = || IngestArg::Url("https://a.example/x".into());
        let mut s = AskSession::new(None, Some(vault));
        assert!(!s.submit_ingest_start(arg(), &tx));
        assert!(s.thread().is_empty());
        let mut s = AskSession::new(Some(engine), None);
        assert!(!s.submit_ingest_start(arg(), &tx));
        assert!(s.thread().is_empty());
    }

    #[tokio::test]
    async fn continue_after_the_card_sends_the_follow_up_job() {
        let (stub, engine, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut s = AskSession::new(Some(engine), Some(vault));
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut s, &tx, &mut rx, arg).await;
        let id = s.thread().turns()[0].id;
        s.thread_mut().group_mut(id).unwrap().begin().unwrap();
        let done = ItemDone {
            saved: Some(saved),
            already: false,
            ..Default::default()
        };
        s.thread_mut().finish_actions(id, vec![(0, Ok(done))]);
        assert!(matches!(
            s.thread_mut().group_mut(id).unwrap().items[0].state,
            ItemState::Done
        ));
        assert!(s.continue_ingest(id, &tx));
        assert_eq!(s.thread().turns().len(), 2);
        assert_eq!(
            s.thread().selected().unwrap().question,
            "Ingest page: wiki changes"
        );
        let Some(AppMessage::Ask(AskData::AnswerReady { .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        let calls = stub.prompts();
        assert!(!calls.is_empty(), "one follow-up job asked the model");
        assert!(calls[0].contains("Bees sting."), "{}", calls[0]);
        // The follow-up is taken once.
        assert!(!s.continue_ingest(id, &tx));
    }

    #[tokio::test]
    async fn an_ingest_that_starts_at_once_without_an_engine_fails_its_turn() {
        let (_stub, _client, vault, tx, _rx) = setup(true).await;
        let mut s = AskSession::new(None, Some(vault));
        let id = s.thread_mut().ask_ingest_start("Ingest page".into());
        let start = Ok(IngestStart::Now {
            path: VaultPath::note_path_from("sources/page"),
            wiki: true,
        });
        let _ = s.on_data(AskData::IngestStart { turn_id: id, start }, &tx);
        assert!(
            matches!(
                &s.thread().turns()[0].status,
                crate::ask::TurnStatus::Error(e) if e == NO_CLIENT
            ),
            "the turn fails with a plain message"
        );
        assert!(!s.thread().busy(), "the turn does not wait forever");
    }

    #[tokio::test]
    async fn continue_without_an_engine_keeps_the_follow_up() {
        let (_stub, engine, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut s = AskSession::new(Some(engine.clone()), Some(vault));
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut s, &tx, &mut rx, arg).await;
        let id = s.thread().turns()[0].id;
        s.thread_mut().group_mut(id).unwrap().begin().unwrap();
        let done = ItemDone {
            saved: Some(saved),
            already: false,
            ..Default::default()
        };
        s.thread_mut().finish_actions(id, vec![(0, Ok(done))]);
        s.set_engine(None);
        assert!(!s.continue_ingest(id, &tx));
        assert!(
            s.thread().turns()[0].pending_ingest.is_some(),
            "the follow-up is not lost"
        );
        s.set_engine(Some(engine));
        assert!(s.continue_ingest(id, &tx));
    }

    /// An answer that lands settles its turn and follows it when it is the
    /// selected one; a stale answer changes nothing.
    #[tokio::test]
    async fn an_answer_settles_its_turn_and_a_stale_one_changes_nothing() {
        let (_stub, engine, vault, tx, _rx) = setup(false).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        let first = s.thread_mut().ask("a?".into());
        let second = s.thread_mut().ask("b?".into());
        let reply = |turn_id, result| AskData::AnswerReady {
            turn_id,
            result,
            actions: None,
            review: Vec::new(),
            usage: None,
            coverage: None,
        };
        let answer = |turn_id| reply(turn_id, Ok(("ok".into(), Vec::new())));
        let effects = s.on_data(answer(first), &tx);
        assert_eq!(effects.settled, Some(first));
        assert!(!effects.follow, "the second turn is selected");
        let effects = s.on_data(reply(second, Err("boom".into())), &tx);
        assert_eq!(effects.settled, Some(second));
        assert!(effects.follow);
        assert!(matches!(s.thread().turns()[1].status, TurnStatus::Error(_)));
        assert_eq!(s.on_data(answer(second), &tx), Effects::default(), "stale");
        assert_eq!(s.on_data(answer(9999), &tx), Effects::default(), "gone");
    }

    fn words(notices: Vec<AppMessage>) -> Vec<String> {
        notices
            .into_iter()
            .map(|m| match m {
                AppMessage::NoteReloadFromDisk(p) => format!("reload {p}"),
                AppMessage::FileOp(FileOp::Created(p)) => format!("created {p}"),
                AppMessage::FileOp(FileOp::Renamed { from, to }) => {
                    format!("renamed {from} {to}")
                }
                other => format!("unexpected {other:?}"),
            })
            .collect()
    }

    fn running(p: Proposal) -> ActionGroup {
        running_all(vec![p])
    }

    /// A `Running` group built from `proposals`, every item ticked.
    fn running_all(proposals: Vec<Proposal>) -> ActionGroup {
        let mut group = ActionGroup::from_proposals(proposals, 0).unwrap();
        group.begin();
        group
    }

    fn append(path: &str) -> Proposal {
        Proposal::AppendNote {
            path: path.into(),
            text: "t".into(),
            zone: None,
        }
    }

    fn np(s: &str) -> VaultPath {
        VaultPath::note_path_from(s)
    }

    /// A vault item that ran and changed what `changes` says, as core
    /// reports it.
    fn did(changes: Vec<NoteChange>) -> Result<ItemDone, String> {
        Ok(ItemDone {
            effect: ActionEffect { changes },
            ..Default::default()
        })
    }

    #[test]
    fn a_successful_append_reloads_its_note_and_reports_it_created() {
        let group = running_all(vec![append("a")]);
        let a = np("a");
        assert_eq!(
            words(action_notices(
                &group,
                &[(0, did(vec![NoteChange::Written(a.clone())]))]
            )),
            vec![format!("reload {a}"), format!("created {a}")]
        );
    }

    #[test]
    fn create_rename_and_property_writes_send_the_sibling_messages() {
        let group = running_all(vec![
            Proposal::CreateNote {
                path: "c".into(),
                text: "t".into(),
                zone: None,
                source: None,
                checked_for_duplicates: false,
            },
            Proposal::RenameNote {
                from: "old".into(),
                to: "new".into(),
            },
            Proposal::SetProperty {
                path: "s".into(),
                key: "k".into(),
                value: "v".into(),
            },
            Proposal::RemoveProperty {
                path: "r".into(),
                key: "k".into(),
            },
        ]);
        let (c, old, new, s, r) = (np("c"), np("old"), np("new"), np("s"), np("r"));
        let results = vec![
            (0, did(vec![NoteChange::Created(c.clone())])),
            (
                1,
                did(vec![NoteChange::Renamed {
                    from: old.clone(),
                    to: new.clone(),
                }]),
            ),
            (2, did(vec![NoteChange::Changed(s.clone())])),
            (3, did(vec![NoteChange::Changed(r.clone())])),
        ];
        assert_eq!(
            words(action_notices(&group, &results)),
            vec![
                format!("created {c}"),
                format!("renamed {old} {new}"),
                format!("reload {s}"),
                format!("reload {r}"),
            ]
        );
    }

    #[test]
    fn action_notices_for_a_revise_and_a_stamp() {
        let group = running_all(vec![
            Proposal::ReviseNote {
                path: "wiki/bees".into(),
                old: "a".into(),
                new: "b".into(),
            },
            Proposal::StampSources,
        ]);
        let (bees, source) = (np("wiki/bees"), np("wiki/sources/s"));
        assert_eq!(
            words(action_notices(
                &group,
                &[
                    (0, did(vec![NoteChange::Changed(bees.clone())])),
                    // Core reports each source a stamp wrote as changed.
                    (1, did(vec![NoteChange::Changed(source.clone())])),
                ]
            )),
            vec![format!("reload {bees}"), format!("reload {source}")],
            "a stamp reloads each source it wrote and never sends a Created of the root, \
             which would jump the Files drawer"
        );
        // A failed stamp refreshes nothing.
        assert!(words(action_notices(&group, &[(1, Err("boom".into()))])).is_empty());
    }

    #[test]
    fn a_regroup_renames_the_pages_that_moved_and_reloads_the_group_pages() {
        use crate::agent::proposal::{RegroupFolderWire, RegroupParentWire};
        let group = running_all(vec![Proposal::Regroup {
            folders: vec![RegroupFolderWire {
                folder: "/wiki/bees".into(),
                description: "s".into(),
                // The second page is already in place.
                pages: vec!["/wiki/hive.md".into(), "/wiki/bees/queen.md".into()],
            }],
            parent: Some(RegroupParentWire {
                group_page: "/wiki/old/old.md".into(),
                description: "s".into(),
            }),
        }]);
        let effect = did(vec![
            NoteChange::Renamed {
                from: np("/wiki/hive"),
                to: np("/wiki/bees/hive"),
            },
            NoteChange::Written(np("/wiki/bees/bees")),
            NoteChange::Renamed {
                from: np("/wiki/old/old"),
                to: np("/wiki/old"),
            },
            NoteChange::Changed(np("/wiki/old")),
        ]);
        let got = words(action_notices(&group, &[(0, effect)]));
        assert_eq!(
            got,
            vec![
                format!("renamed {} {}", np("/wiki/hive"), np("/wiki/bees/hive")),
                format!("reload {}", np("/wiki/bees/bees")),
                format!("created {}", np("/wiki/bees/bees")),
                format!("renamed {} {}", np("/wiki/old/old"), np("/wiki/old")),
                format!("reload {}", np("/wiki/old")),
            ]
        );
    }

    #[tokio::test]
    async fn a_rename_reloads_the_notes_whose_links_it_rewrote() {
        let vault = crate::test_support::temp_vault("ask_rename_links").await;
        vault.create_note(&np("old"), "old\n").await.unwrap();
        vault
            .create_note(&np("linker"), "See [[old]].\n")
            .await
            .unwrap();
        let mut group = ActionGroup::from_proposals(
            vec![Proposal::RenameNote {
                from: "old".into(),
                to: "new".into(),
            }],
            0,
        )
        .unwrap();
        let items = group.begin().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        crate::ask::jobs::run_actions(vault.clone(), 1, items, "kimun".into(), tx).await;
        let Some(AppMessage::Ask(AskData::ActionsDone { results, .. })) = rx.recv().await else {
            panic!("expected ActionsDone");
        };
        let got = words(action_notices(&group, &results));
        assert_eq!(
            got,
            vec![
                format!("renamed {} {}", np("old"), np("new")),
                // The path as the index holds it; the editor matches it
                // with `is_like`.
                format!("reload {}", np("/linker")),
            ]
        );
    }

    #[tokio::test]
    async fn a_group_that_ran_an_item_resets_the_context() {
        let vault = crate::test_support::temp_vault("ask_ctx_reset").await;
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let ok = |i| (i, Ok(ItemDone::default()));
        let err = |i| (i, Err("boom".to_string()));
        // (name, items, results, dismissed first, the context resets)
        let cases = [
            ("append ran", vec![append("a")], vec![ok(0)], false, true),
            ("failure ran", vec![append("a")], vec![err(0)], false, true),
            (
                "nothing ran",
                vec![append("a"), append("b")],
                vec![],
                false,
                false,
            ),
            ("dismissed", vec![append("a")], vec![], true, false),
        ];
        for (name, proposals, results, dismissed, resets) in cases {
            let mut thread = Thread::default();
            let id = thread.ask("q".into());
            let group = if dismissed {
                let mut g = ActionGroup::from_proposals(proposals, 0).unwrap();
                g.dismiss();
                g
            } else {
                running_all(proposals)
            };
            thread.complete(id, "a".into(), vec![], Some(group));
            let slot = thread.context_slot();
            let before = slot.get_or_build(&vault).await.unwrap();
            let mut s = session(thread, None, None);
            let _ = s.on_data(done(id, results, None), &tx);
            let after = slot.get_or_build(&vault).await.unwrap();
            assert_eq!(!Arc::ptr_eq(&before, &after), resets, "{name}");
        }
    }

    #[test]
    fn a_failed_item_and_the_items_after_it_send_nothing() {
        let group = running_all(vec![append("a"), append("b"), append("c")]);
        let results = vec![
            (0, Err("boom".to_string())),
            (1, Ok(ItemDone::default())),
            (2, Ok(ItemDone::default())),
        ];
        assert!(action_notices(&group, &results).is_empty());
    }

    #[test]
    fn a_client_step_that_saved_a_note_reports_it_created_and_none_saved_sends_nothing() {
        let mut group = ActionGroup::client(
            ClientStep::ClipSource {
                url: "https://a.example/x".into(),
            },
            "Save it".into(),
        );
        group.begin();
        let saved = np("sources/page");
        let done = ItemDone {
            saved: Some(saved.clone()),
            already: false,
            ..Default::default()
        };
        assert_eq!(
            words(action_notices(&group, &[(0, Ok(done))])),
            vec![format!("created {saved}")]
        );
        assert!(action_notices(&group, &[(0, Ok(ItemDone::default()))]).is_empty());
        assert!(action_notices(&group, &[(0, Err("boom".into()))]).is_empty());
    }

    #[test]
    fn a_group_that_is_not_running_sends_nothing() {
        let group = ActionGroup::from_proposals(vec![append("a")], 0).unwrap();
        let appended = did(vec![NoteChange::Written(np("a"))]);
        assert!(action_notices(&group, &[(0, appended)]).is_empty());
    }

    #[test]
    fn notices_for_create_rename_revise_and_add() {
        let np = VaultPath::note_path_from;
        let created = [(0, did(vec![NoteChange::Created(np("a"))]))];
        let renamed = [(
            0,
            did(vec![NoteChange::Renamed {
                from: np("a"),
                to: np("b"),
            }]),
        )];
        let changed = [(0, did(vec![NoteChange::Changed(np("a"))]))];
        let group = running(Proposal::CreateNote {
            path: "a".into(),
            text: "t".into(),
            zone: None,
            source: None,
            checked_for_duplicates: false,
        });
        assert_eq!(
            words(action_notices(&group, &created)),
            [format!("created {}", np("a"))]
        );
        let group = running(Proposal::RenameNote {
            from: "a".into(),
            to: "b".into(),
        });
        assert_eq!(
            words(action_notices(&group, &renamed)),
            [format!("renamed {} {}", np("a"), np("b"))]
        );
        let group = running(Proposal::ReviseNote {
            path: "a".into(),
            old: "x".into(),
            new: "y".into(),
        });
        assert_eq!(
            words(action_notices(&group, &changed)),
            [format!("reload {}", np("a"))]
        );
        let group = running(Proposal::AddToList {
            path: "a".into(),
            key: "sources".into(),
            item: "[[s]]".into(),
        });
        assert_eq!(
            words(action_notices(&group, &changed)),
            [format!("reload {}", np("a"))]
        );
        assert!(action_notices(&group, &[(0, Err("boom".into()))]).is_empty());
    }

    #[test]
    fn a_cite_reloads_its_page_and_a_log_entry_reloads_the_log() {
        let mut group = ActionGroup::from_agent_proposals(
            vec![
                Proposal::CiteSource {
                    path: "wiki/memory".into(),
                    source: "wiki/sources/wozniak".into(),
                },
                Proposal::AddLogEntry {
                    text: "Ingested wozniak.".into(),
                },
            ],
            0,
            "kimun/m".into(),
        )
        .unwrap();
        group.begin();
        let log = np("wiki/log");
        let logged = ItemDone {
            saved: Some(log.clone()),
            already: false,
            effect: ActionEffect {
                changes: vec![NoteChange::Written(log.clone())],
            },
        };
        let memory = np("wiki/memory");
        assert_eq!(
            words(action_notices(
                &group,
                &[
                    (0, did(vec![NoteChange::Changed(memory.clone())])),
                    (1, Ok(logged))
                ]
            )),
            vec![
                format!("reload {memory}"),
                format!("reload {log}"),
                format!("created {log}"),
            ]
        );
    }

    fn revise_group_thread() -> (Thread, u64) {
        let mut thread = Thread::default();
        let id = thread.ask("q".into());
        let group = ActionGroup::from_proposals(
            vec![Proposal::ReviseNote {
                path: "a".into(),
                old: "x".into(),
                new: "y".into(),
            }],
            0,
        )
        .unwrap();
        assert!(thread.complete(id, "ok".into(), vec![], Some(group)));
        thread.group_mut(id).unwrap().begin().unwrap();
        (thread, id)
    }

    /// The message of a finished action run of turn `turn_id`.
    fn done(
        turn_id: u64,
        results: Vec<(usize, Result<ItemDone, String>)>,
        record: Option<kimun_core::UndoRecord>,
    ) -> AskData {
        AskData::ActionsDone {
            turn_id,
            results,
            record,
        }
    }

    #[tokio::test]
    async fn actions_done_sends_the_reload_notice_and_finishes_the_group() {
        let (_stub, engine, vault, tx, mut rx) = setup(false).await;
        let (thread, id) = revise_group_thread();
        let mut s = session(thread, Some(&engine), Some(&vault));
        let results = vec![(0, did(vec![NoteChange::Changed(np("a"))]))];
        let effects = s.on_data(done(id, results, None), &tx);
        assert!(
            effects.started,
            "a continuation follows the confirmed group"
        );
        assert_eq!(
            s.thread_mut().group_mut(id).unwrap().state,
            crate::ask::actions::GroupState::Finished
        );
        let Some(AppMessage::NoteReloadFromDisk(p)) = rx.try_recv().ok() else {
            panic!("expected a reload notice");
        };
        assert_eq!(p, VaultPath::note_path_from("a"));
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn actions_done_of_the_clip_card_starts_the_follow_up() {
        let (stub, engine, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut s = AskSession::new(Some(engine), Some(vault));
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut s, &tx, &mut rx, arg).await;
        let id = s.thread().turns()[0].id;
        s.thread_mut().group_mut(id).unwrap().begin().unwrap();
        let item = ItemDone {
            saved: Some(saved.clone()),
            already: false,
            ..Default::default()
        };
        assert!(s.on_data(done(id, vec![(0, Ok(item))], None), &tx).started);
        assert_eq!(s.thread().turns().len(), 2);
        // The file notice comes before the follow-up answer.
        let Some(AppMessage::FileOp(FileOp::Created(p))) = rx.recv().await else {
            panic!("expected the created notice");
        };
        assert_eq!(p, saved);
        let Some(AppMessage::Ask(AskData::AnswerReady { .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        assert!(!stub.prompts().is_empty(), "the follow-up asked the model");
    }

    /// A thread with two turns, each with an open group of one append.
    fn two_groups() -> (Thread, u64, u64) {
        let mut thread = Thread::default();
        let mut ids = Vec::new();
        for _ in 0..2 {
            let id = thread.ask("q".into());
            let group = ActionGroup::from_proposals(vec![append("a")], 0).unwrap();
            assert!(thread.complete(id, "ok".into(), vec![], Some(group)));
            ids.push(id);
        }
        (thread, ids[0], ids[1])
    }

    #[tokio::test]
    async fn confirming_a_new_group_hides_the_undo_of_the_last_one() {
        let (_stub, _engine, vault, tx, _rx) = setup(false).await;
        let (thread, first, second) = two_groups();
        let mut s = session(thread, None, Some(&vault));
        s.thread_mut().group_mut(first).unwrap().begin().unwrap();
        let record = kimun_core::UndoRecord {
            created: vec![np("a")],
            ..Default::default()
        };
        let ran = vec![(0, Ok(ItemDone::default()))];
        let _ = s.on_data(done(first, ran, Some(record)), &tx);
        assert!(s.thread().can_undo(first));

        s.confirm(second, &tx);
        assert!(!s.thread().can_undo(first), "only the last confirmed group");
        assert!(s.thread_mut().take_undo(first).is_none());
        assert_eq!(
            s.thread_mut().group_mut(first).unwrap().state,
            GroupState::Finished,
            "the old card stays finished"
        );
    }

    #[tokio::test]
    async fn two_running_groups_leave_only_the_last_confirmed_one_undoable() {
        for b_first in [false, true] {
            let (_stub, _engine, vault, tx, mut rx) = setup(false).await;
            let mut s = AskSession::new(None, Some(vault.clone()));
            let mut ids = Vec::new();
            for path in ["ga", "gb"] {
                let id = s.thread_mut().ask("q".into());
                let group = ActionGroup::from_proposals(vec![append(path)], 0).unwrap();
                assert!(
                    s.thread_mut()
                        .complete(id, "ok".into(), vec![], Some(group))
                );
                ids.push(id);
            }
            let (a, b) = (ids[0], ids[1]);
            s.confirm(a, &tx);
            s.confirm(b, &tx);
            assert!(s.thread_mut().group_mut(a).unwrap().is_running());
            assert!(s.thread_mut().group_mut(b).unwrap().is_running());

            // Both jobs report; feed them in the order under test.
            let mut reports = std::collections::HashMap::new();
            while reports.len() < 2 {
                if let Some(AppMessage::Ask(AskData::ActionsDone {
                    turn_id,
                    results,
                    record,
                })) = rx.recv().await
                {
                    assert!(record.is_some());
                    reports.insert(turn_id, (results, record));
                }
            }
            let order = if b_first { [b, a] } else { [a, b] };
            for id in order {
                let (results, record) = reports.remove(&id).unwrap();
                let _ = s.on_data(done(id, results, record), &tx);
            }
            assert!(!s.thread().can_undo(a), "b_first={b_first}");
            assert!(s.thread().can_undo(b), "b_first={b_first}");

            s.undo(b, &tx).unwrap();
            let undone = loop {
                if let Some(AppMessage::Ask(data @ AskData::UndoDone { .. })) = rx.recv().await {
                    break data;
                }
            };
            assert!(matches!(undone, AskData::UndoDone { turn_id, .. } if turn_id == b));
            let _ = s.on_data(undone, &tx);
            assert_eq!(
                s.thread_mut().group_mut(b).unwrap().state,
                GroupState::Undone
            );
            assert!(!vault.exists(&np("gb")).await, "b's note is removed");
            assert!(vault.exists(&np("ga")).await, "a's change stays");
        }
    }

    /// The first card of an ingest is a confirmed group like any other.
    /// Its copy into the sources folder is recorded as created, so the card
    /// takes the `Undo` from the group confirmed before it, and its undo
    /// removes the copy. A copy that was saved before records nothing: the
    /// card then offers no `Undo`, and neither does the earlier group.
    #[tokio::test]
    async fn an_ingest_card_takes_the_undo_like_any_confirmed_group() {
        let (_stub, _engine, vault, tx, mut rx) = setup(true).await;
        let note = np("notes/bees");
        vault.create_note(&note, "# Bees\n").await.unwrap();
        for copied_before in [false, true] {
            let (thread, first, _) = two_groups();
            let mut s = session(thread, None, Some(&vault));
            s.thread_mut().group_mut(first).unwrap().begin().unwrap();
            let record = kimun_core::UndoRecord {
                created: vec![np("a")],
                ..Default::default()
            };
            let ran = vec![(0, Ok(ItemDone::default()))];
            let _ = s.on_data(done(first, ran, Some(record)), &tx);
            assert!(s.thread().can_undo(first));

            let card = s.thread_mut().ask("add bees to the wiki".into());
            let step = ClientStep::CopyToSources { from: note.clone() };
            let group = ActionGroup::client(step, "Add notes/bees to the wiki as a source".into());
            assert!(
                s.thread_mut()
                    .complete(card, "ok".into(), vec![], Some(group))
            );
            s.confirm(card, &tx);
            assert!(
                !s.thread().can_undo(first),
                "the card is the last confirmed group"
            );
            let (results, record) = loop {
                if let Some(AppMessage::Ask(AskData::ActionsDone {
                    results, record, ..
                })) = rx.recv().await
                {
                    break (results, record);
                }
            };
            assert_eq!(record.is_none(), copied_before, "{record:?}");
            let _ = s.on_data(done(card, results, record), &tx);
            assert_eq!(s.thread().can_undo(card), !copied_before);
            assert!(!s.thread().can_undo(first));
        }
    }

    #[tokio::test]
    async fn undo_done_records_the_report_and_tells_the_file_list() {
        let (_stub, _engine, _vault, tx, mut rx) = setup(false).await;
        let (thread, id) = revise_group_thread();
        let mut s = session(thread, None, None);
        let record = kimun_core::UndoRecord {
            created: vec![np("b")],
            ..Default::default()
        };
        let ran = vec![(0, Ok(ItemDone::default()))];
        let _ = s.on_data(done(id, ran, Some(record)), &tx);
        while rx.try_recv().is_ok() {}
        assert!(s.thread_mut().take_undo(id).is_some());
        assert_eq!(
            s.thread_mut().group_mut(id).unwrap().state,
            GroupState::Undoing
        );
        assert!(s.thread().busy(), "an undo keeps Ask busy");
        let report = kimun_core::UndoReport {
            restored: vec![np("a")],
            removed: vec![np("b")],
            skipped: vec![(np("c"), "It was edited after the group ran.".into())],
            partial: false,
            renamed: vec![],
        };
        let undone = AskData::UndoDone {
            turn_id: id,
            result: Ok(report),
        };
        assert_eq!(s.on_data(undone, &tx), Effects::default());
        let group = s.thread_mut().group_mut(id).unwrap();
        assert_eq!(group.state, GroupState::Undone);
        assert_eq!(
            group.undo_note,
            vec![
                "Undone: 1 note restored, 1 removed".to_string(),
                "1 note was left alone:".to_string(),
                format!("  {}: It was edited after the group ran.", np("c")),
            ]
        );
        let mut seen = Vec::new();
        while let Ok(m) = rx.try_recv() {
            seen.push(m);
        }
        assert!(matches!(&seen[0], AppMessage::NoteReloadFromDisk(p) if *p == np("a")));
        assert!(matches!(&seen[1], AppMessage::FileOp(FileOp::Created(p)) if *p == np("a")));
        assert!(matches!(&seen[2], AppMessage::FileOp(FileOp::Deleted(p)) if *p == np("b")));
    }

    #[tokio::test]
    async fn undo_is_refused_while_a_turn_thinks() {
        let (_stub, _engine, vault, tx, mut rx) = setup(false).await;
        let (thread, id) = revise_group_thread();
        let mut s = session(thread, None, Some(&vault));
        let record = kimun_core::UndoRecord {
            created: vec![np("b")],
            ..Default::default()
        };
        let ran = vec![(0, Ok(ItemDone::default()))];
        let _ = s.on_data(done(id, ran, Some(record)), &tx);
        while rx.try_recv().is_ok() {}
        // The "Next step" continuation, still thinking.
        s.thread_mut().ask("next?".into());
        assert_eq!(s.undo(id, &tx), Err(BUSY));
        assert!(s.thread().can_undo(id), "the group still offers Undo");
        assert!(
            s.thread_mut().take_undo(id).is_none(),
            "the thread refuses too"
        );
        assert!(rx.try_recv().is_err(), "no undo job started");
    }

    #[tokio::test]
    async fn an_undone_rename_is_one_rename_notice() {
        let (_stub, _engine, _vault, tx, mut rx) = setup(false).await;
        let (thread, id) = revise_group_thread();
        let mut s = session(thread, None, None);
        let record = kimun_core::UndoRecord {
            created: vec![np("b")],
            ..Default::default()
        };
        let ran = vec![(0, Ok(ItemDone::default()))];
        let _ = s.on_data(done(id, ran, Some(record)), &tx);
        while rx.try_recv().is_ok() {}
        assert!(s.thread_mut().take_undo(id).is_some());
        let report = kimun_core::UndoReport {
            restored: vec![np("a"), np("linker")],
            removed: vec![np("b")],
            renamed: vec![(np("b"), np("a"))],
            ..Default::default()
        };
        let undone = AskData::UndoDone {
            turn_id: id,
            result: Ok(report),
        };
        let _ = s.on_data(undone, &tx);
        let mut seen = Vec::new();
        while let Ok(m) = rx.try_recv() {
            seen.push(m);
        }
        let renamed: Vec<_> = seen
            .iter()
            .filter(|m| {
                matches!(m, AppMessage::FileOp(FileOp::Renamed { from, to })
                    if *from == np("b") && *to == np("a"))
            })
            .collect();
        assert_eq!(renamed.len(), 1, "{seen:?}");
        // No delete of the open note's path, and no create of the other end.
        assert!(
            !seen.iter().any(|m| matches!(
                m,
                AppMessage::FileOp(FileOp::Deleted(_)) | AppMessage::FileOp(FileOp::Created(_))
            ) && !matches!(m, AppMessage::FileOp(FileOp::Created(p)) if *p == np("linker"))),
            "{seen:?}"
        );
        assert!(
            seen.iter()
                .any(|m| matches!(m, AppMessage::NoteReloadFromDisk(p) if *p == np("linker")))
        );
    }

    #[tokio::test]
    async fn actions_done_of_a_removed_turn_does_nothing() {
        let (_stub, engine, vault, tx, mut rx) = setup(false).await;
        let (thread, _id) = revise_group_thread();
        let mut s = session(thread, Some(&engine), Some(&vault));
        let results = vec![(0, Ok(ItemDone::default()))];
        assert_eq!(
            s.on_data(done(9999, results, None), &tx),
            Effects::default()
        );
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn regenerate_of_a_normal_turn_asks_the_question_again() {
        let (stub, engine, vault, tx, mut rx) = setup(false).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        let id = s.thread_mut().ask("why?".into());
        assert!(s.thread_mut().complete(id, "a".into(), vec![], None));
        assert_eq!(s.regenerate(id, &tx), Ok(true));
        assert!(matches!(s.thread().turns()[0].status, TurnStatus::Thinking));
        let Some(AppMessage::Ask(AskData::AnswerReady { .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        let calls = stub.prompts();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].contains("why?"), "{}", calls[0]);
    }

    #[tokio::test]
    async fn regenerate_says_why_a_turn_cannot_run_again() {
        let (_stub, engine, vault, tx, _rx) = setup(false).await;
        let mut s = AskSession::new(Some(engine), Some(vault));
        let id = s.thread_mut().ask("why?".into());
        assert_eq!(s.regenerate(id, &tx), Err(BUSY), "still thinking");
        let start = s.thread_mut().ask_ingest_start("Ingest x".into());
        s.thread_mut().fail(start, "no such note".into());
        assert_eq!(s.regenerate(start, &tx), Err(NO_REGENERATE_START));
    }

    #[tokio::test]
    async fn regenerate_of_an_ingest_follow_up_reads_the_note_again() {
        let (stub, engine, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut s = AskSession::new(Some(engine), Some(vault));
        assert!(s.submit_ingest(saved, true, false, &tx));
        let Some(AppMessage::Ask(AskData::AnswerReady { turn_id, .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        assert!(s.thread_mut().complete(turn_id, "a".into(), vec![], None));
        assert_eq!(s.regenerate(turn_id, &tx), Ok(true));
        let Some(AppMessage::Ask(AskData::AnswerReady { .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        let calls = stub.prompts();
        assert!(calls.len() >= 2, "both jobs asked the model");
        let last = calls.last().unwrap();
        assert!(last.contains("Bees sting."), "{last}");
    }

    #[tokio::test]
    async fn regenerate_of_an_ingest_without_a_vault_is_refused() {
        let (_stub, engine, vault, tx, _rx) = setup(true).await;
        let mut s = AskSession::new(Some(engine.clone()), Some(vault));
        let path = VaultPath::note_path_from("sources/page");
        assert!(s.submit_ingest(path, true, false, &tx));
        let id = s.thread().turns()[0].id;
        assert!(s.thread_mut().complete(id, "a".into(), vec![], None));
        s.set_vault(None);
        assert_eq!(s.regenerate(id, &tx), Ok(false));
        assert!(matches!(s.thread().turns()[0].status, TurnStatus::Done));
        s.set_engine(None);
        assert_eq!(s.regenerate(id, &tx), Ok(false));
    }
}
