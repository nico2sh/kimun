//! The glue between the Ask jobs and a turn, shared by both frontends: it
//! ticks, dismisses and confirms an action group, starts a lint run, and runs
//! an ingest from its first card to its follow-up. The functions take the
//! thread state, the Ask engine, the vault and the app channel, and know no keys
//! and no drawing. A frontend keeps its own input handling and scroll
//! follow, and calls these.

use std::sync::Arc;

use kimun_core::nfs::VaultPath;
use kimun_core::{ActionEffect, NoteChange, NoteVault};

use crate::agent::context::SourcePart;
use crate::agent::run::{ActionOutcome, ActionResult, Limits};
use crate::ask::actions::{ActionGroup, GroupState, ItemAction, ItemDone};
use crate::ask::engine::AskEngine;
use crate::ask::ingest::{
    IngestArg, IngestStart, card_answer, follow_up_title, parse_ingest, plan_start, start_title,
};
use crate::ask::jobs::{AskJob, LintMode};
use crate::ask::lint::{LINT_TITLE, is_lint_word};
use crate::ask::task::{TurnMode, parse_task};
use crate::ask::{Thread, TurnStatus};
use crate::logic::message::{AppMessage, AppTx, AskData, FileOp};

/// Tick or untick item `index` of the group of turn `id`.
pub fn toggle_item(thread: &mut Thread, id: u64, index: usize) {
    if let Some(group) = thread.group_mut(id) {
        group.toggle(index);
    }
}

/// Dismiss the group of turn `id`, and forget the ingest follow-up it held.
/// A group that is not open (it runs or it ran) keeps its follow-up.
pub fn dismiss_group(thread: &mut Thread, id: u64) {
    if thread.group_mut(id).is_some_and(|g| g.dismiss()) {
        thread.clear_pending_ingest(id);
    }
}

/// Start the job for the ticked items of turn `id`. Without a vault the group
/// stays open; `begin` itself refuses a second start.
pub fn confirm_group(thread: &mut Thread, vault: Option<&Arc<NoteVault>>, id: u64, tx: &AppTx) {
    let Some(vault) = vault else {
        return;
    };
    let Some(group) = thread.group_mut(id) else {
        return;
    };
    let Some(items) = group.begin() else {
        return;
    };
    let generated_by = group.generated_by.clone();
    // Only the last confirmed group can be undone: this one replaces it.
    thread.group_confirmed(id);
    crate::ask::jobs::spawn_run_actions(vault.clone(), id, items, generated_by, tx.clone());
}

/// Undo the group of turn `id`, the last confirmed group (CONTEXT.md:
/// **Group undo**). The job restores the notes the group changed, removes
/// the ones it created, and skips any note edited since; it delivers
/// `AskData::UndoDone`. Nothing happens without a vault, or when that group
/// does not offer `Undo`.
pub fn undo_group(thread: &mut Thread, vault: Option<&Arc<NoteVault>>, id: u64, tx: &AppTx) {
    let Some(vault) = vault else {
        return;
    };
    let Some(record) = thread.take_undo(id) else {
        return;
    };
    crate::ask::jobs::spawn_undo(vault.clone(), id, record, tx.clone());
}

/// Record the outcome of an undo on the group of turn `turn_id`, then tell
/// the editor and the file list about each note: a restored note reloads
/// from disk and shows in its folder again, a removed one is gone. The vault
/// context is built again on the next question.
pub fn undo_done(
    thread: &mut Thread,
    turn_id: u64,
    result: Result<kimun_core::UndoReport, String>,
    tx: &AppTx,
) {
    if let Some(group) = thread.group_mut(turn_id) {
        group.finish_undo(&result);
    }
    let Ok(report) = result else {
        return;
    };
    thread.context_slot().reset();
    for path in report.restored {
        tx.send(AppMessage::NoteReloadFromDisk(path.clone())).ok();
        tx.send(AppMessage::FileOp(FileOp::Created(path))).ok();
    }
    for path in report.removed {
        tx.send(AppMessage::FileOp(FileOp::Deleted(path))).ok();
    }
}

/// What one turn asks: the text, the history that goes with it, the turn it
/// belongs to, and the lint mode.
pub struct TurnRequest {
    pub question: String,
    /// The full text of each pasted block, in order (see [`Turn::pasted`]).
    ///
    /// [`Turn::pasted`]: crate::ask::Turn::pasted
    pub pasted: Vec<String>,
    pub history: Vec<(String, String)>,
    pub turn_id: u64,
    pub lint: LintMode,
    /// The results of the last confirmed group, for a continuation turn
    /// ([`continue_with_results`]). `None` for any other turn.
    pub results: Option<Vec<ActionResult>>,
    /// The limits of the turn: [`Limits::TASK`] for an approved task and its
    /// continuations ([`TurnMode::limits`]), [`Limits::CHAT`] otherwise.
    pub limits: Limits,
}

/// The job of a turn: the Ask engine, the vault and context slot of the thread,
/// and the request values. The job always allows actions: both apps show the cards.
pub fn ask_job(
    thread: &Thread,
    engine: &AskEngine,
    vault: Option<&Arc<NoteVault>>,
    tx: &AppTx,
    request: TurnRequest,
) -> AskJob {
    AskJob {
        engine: engine.clone(),
        vault: vault.cloned(),
        slot: thread.context_slot(),
        question: request.question,
        pasted: request.pasted,
        history: request.history,
        turn_id: request.turn_id,
        lint: request.lint,
        ingest: None,
        results: request.results,
        limits: request.limits,
        tx: tx.clone(),
    }
}

/// Spawn the ask job for a turn. It delivers `AskData::AnswerReady` on `tx`.
/// A new turn and a regenerate both come here, so both take fresh sources.
pub fn spawn_ask(
    thread: &Thread,
    engine: &AskEngine,
    vault: Option<&Arc<NoteVault>>,
    tx: &AppTx,
    request: TurnRequest,
) {
    tokio::spawn(crate::ask::jobs::ask(ask_job(
        thread, engine, vault, tx, request,
    )));
}

/// Add the turn of a plain question and take the history that goes with it.
/// The history is read before the turn is added. Returns the history and the
/// id of the new turn, which is selected.
pub fn begin_question(
    thread: &mut Thread,
    question: &str,
    pasted: Vec<String>,
) -> (Vec<(String, String)>, u64) {
    let history = thread.history();
    let turn_id = thread.ask_pasted(question.to_string(), pasted, LintMode::Off);
    (history, turn_id)
}

/// Send a plain question: add its turn (see [`begin_question`]) and spawn the
/// ask job. Returns the id of the new turn. Both apps use this path for
/// [`Typed::Question`]: the question is `ask_with(.., LintMode::Off)`, which is
/// also what `Thread::ask` does.
pub fn submit_question(
    thread: &mut Thread,
    engine: &AskEngine,
    vault: Option<&Arc<NoteVault>>,
    tx: &AppTx,
    question: String,
    pasted: Vec<String>,
) -> u64 {
    let (history, turn_id) = begin_question(thread, &question, pasted.clone());
    spawn_ask(
        thread,
        engine,
        vault,
        tx,
        TurnRequest {
            question,
            pasted,
            history,
            turn_id,
            lint: LintMode::Off,
            results: None,
            limits: Limits::CHAT,
        },
    );
    turn_id
}

/// What [`submit_lint`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LintStart {
    /// The lint turn began.
    Started,
    /// Ask is busy: nothing started. The caller shows [`BUSY`].
    Busy,
    /// No Ask engine: nothing started and nothing is shown.
    NoEngine,
}

/// Start the lint run: a turn that shows `Lint wiki`, and the job that runs
/// the wiki check. While the thread is busy it starts nothing and returns
/// [`LintStart::Busy`]. Without an Ask engine it does nothing, so no turn is left
/// `Thinking` for ever.
pub fn submit_lint(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    tx: &AppTx,
) -> LintStart {
    if thread.busy() {
        return LintStart::Busy;
    }
    let Some(engine) = engine else {
        return LintStart::NoEngine;
    };
    let history = thread.history();
    let turn_id = thread.ask_lint();
    spawn_ask(
        thread,
        engine,
        vault,
        tx,
        TurnRequest {
            question: LINT_TITLE.to_string(),
            pasted: Vec::new(),
            history,
            turn_id,
            lint: LintMode::Command,
            results: None,
            limits: Limits::CHAT,
        },
    );
    LintStart::Started
}

/// The title of a continuation turn: Ask asks the model again with the
/// results of the group the user confirmed ([`continue_with_results`]).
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
pub fn is_typed_run(text: &str) -> bool {
    is_lint_word(text) || parse_ingest(text).is_some()
}

/// Check the typed text. A message that starts with `task:` begins a task
/// ([`begin_task`]): its estimate shows, and nothing runs before Approve, so
/// it is allowed while Ask is busy, like a plain question. The word `lint`
/// alone starts a typed Lint run (a turn that shows the typed text,
/// `LintMode::Typed`). `ingest <url or note>` starts an ingest. Anything else
/// is left to the caller as a question. On a started run the caller clears
/// its box and follows the new turn. While the thread is busy (see
/// [`Thread::busy`]) a typed run is refused with [`Typed::Busy`]; a plain
/// question is still allowed.
pub fn start_typed(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    text: &str,
    tx: &AppTx,
) -> Typed {
    if let Some(task) = parse_task(text) {
        if task.is_empty() {
            return Typed::TaskHint;
        }
        if engine.is_none() {
            return Typed::Task(false);
        }
        begin_task(thread, task);
        return Typed::Task(true);
    }
    if thread.busy() && is_typed_run(text) {
        return Typed::Busy;
    }
    if let Some(arg) = parse_ingest(text) {
        return Typed::Ingest(submit_ingest_start(thread, engine, vault, arg, tx));
    }
    if !is_lint_word(text) {
        return Typed::Question;
    }
    let Some(engine) = engine else {
        return Typed::Lint(false);
    };
    let question = text.trim().to_string();
    let history = thread.history();
    let turn_id = thread.ask_with(question.clone(), LintMode::Typed);
    spawn_ask(
        thread,
        engine,
        vault,
        tx,
        TurnRequest {
            question,
            pasted: Vec::new(),
            history,
            turn_id,
            lint: LintMode::Typed,
            results: None,
            limits: Limits::CHAT,
        },
    );
    Typed::Lint(true)
}

/// Add the turn of task `task` (CONTEXT.md: **Task mode**): it shows the
/// estimate and waits. Nothing goes to the AI provider before
/// [`approve_task`]. Returns the id of the new turn, which is selected.
pub fn begin_task(thread: &mut Thread, task: &str) -> u64 {
    thread.ask_task(task.to_string())
}

/// The user approved the estimate of task `id`: run it with
/// [`Limits::TASK`], as an ordinary turn with higher limits. Every change
/// it proposes is a card with its own Confirm. A task that came back from a
/// regenerate of a continuation sends its results again. Returns `false`,
/// and leaves the turn waiting, without an Ask engine or when the turn does
/// not wait for approval.
pub fn approve_task(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    id: u64,
    tx: &AppTx,
) -> bool {
    let Some(engine) = engine else {
        return false;
    };
    if !thread.approve_task(id) {
        return false;
    }
    let history = thread.history();
    let request = match continuation_request(thread, id, history.clone()) {
        Some(request) => request,
        None => {
            let Some(turn) = thread.turns().iter().find(|t| t.id == id) else {
                return false;
            };
            TurnRequest {
                question: turn.question.clone(),
                pasted: turn.pasted.clone(),
                history,
                turn_id: id,
                lint: turn.lint,
                results: None,
                limits: turn.mode.limits(),
            }
        }
    };
    spawn_ask(thread, engine, vault, tx, request);
    true
}

/// The user cancelled task `id`: the estimate goes and the turn keeps the
/// line [`crate::ask::task::TASK_CANCELLED`]. Nothing was sent. `false`
/// unless the turn waited for approval.
pub fn cancel_task(thread: &mut Thread, id: u64) -> bool {
    thread.cancel_task(id)
}

/// Start `ingest <arg>`: a turn that asks the vault how the ingest begins.
/// The answer comes back as `AskData::IngestStart`, and goes to
/// [`handle_ingest_start`]. With no Ask engine or no vault nothing happens and
/// this returns `false`.
pub fn submit_ingest_start(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    arg: IngestArg,
    tx: &AppTx,
) -> bool {
    if engine.is_none() {
        return false;
    }
    let Some(vault) = vault.cloned() else {
        return false;
    };
    let turn_id = thread.ask_ingest_start(start_title(&arg));
    let tx = tx.clone();
    tokio::spawn(async move {
        let start = plan_start(&vault, arg).await;
        let _ = tx.send(AppMessage::Ask(AskData::IngestStart { turn_id, start }));
    });
    true
}

/// Settle the start turn `turn_id` with what the vault found: the first card,
/// the follow-up at once, or the error as the turn's message.
pub fn handle_ingest_start(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    turn_id: u64,
    start: Result<IngestStart, String>,
    tx: &AppTx,
) {
    match start {
        Ok(IngestStart::Card { group, wiki }) => {
            thread.ingest_card(turn_id, card_answer(wiki).to_string(), group, wiki);
        }
        Ok(IngestStart::Now { .. }) if engine.is_none() => {
            thread.fail(turn_id, NO_CLIENT.to_string());
        }
        Ok(IngestStart::Now { path, wiki }) => {
            let title = follow_up_title(&path, wiki, false);
            let history = thread.history();
            if thread.ingest_now(turn_id, title, path.clone()) {
                spawn_ingest(thread, engine, vault, tx, turn_id, history, path);
            }
        }
        Err(e) => {
            thread.fail(turn_id, e);
        }
    }
}

/// After the first card ran: when it finished well, start the follow-up with
/// the note it saved. A failed or dismissed card starts nothing. Returns
/// `true` when a follow-up turn was added. Without an Ask engine the follow-up
/// stays for a later call.
pub fn continue_ingest(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    turn_id: u64,
    tx: &AppTx,
) -> bool {
    if engine.is_none() {
        return false;
    }
    let Some((pending, path, already)) = thread.take_pending_ingest(turn_id) else {
        return false;
    };
    submit_ingest(thread, engine, vault, path, pending.wiki, already, tx)
}

/// Start the follow-up turn of an ingest: it reads `path` and asks the model
/// for the changes. With no Ask engine nothing happens and this returns `false`.
pub fn submit_ingest(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    path: VaultPath,
    wiki: bool,
    already: bool,
    tx: &AppTx,
) -> bool {
    if engine.is_none() {
        return false;
    }
    let history = thread.history();
    let turn_id = thread.ask_ingest(follow_up_title(&path, wiki, already), path.clone());
    spawn_ingest(thread, engine, vault, tx, turn_id, history, path);
    true
}

/// Spawn the job of an ingest follow-up turn. A new turn and a regenerate both
/// come here, so both read the note again.
pub fn spawn_ingest(
    thread: &Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    tx: &AppTx,
    turn_id: u64,
    history: Vec<(String, String)>,
    path: VaultPath,
) {
    let Some(engine) = engine else {
        return;
    };
    // The part this turn reads, from 0. The first part learns its place
    // from its answer, so it reads 0.
    let part = thread
        .turns()
        .iter()
        .find(|t| t.id == turn_id)
        .and_then(|t| t.ingest_part)
        .map_or(0, |p| p.number - 1);
    let job = ask_job(
        thread,
        engine,
        vault,
        tx,
        TurnRequest {
            question: String::new(),
            pasted: Vec::new(),
            history,
            turn_id,
            lint: LintMode::Off,
            results: None,
            limits: Limits::CHAT,
        },
    );
    tokio::spawn(crate::ask::jobs::ask_ingest(job, path, part));
}

/// The title of the follow-up turn that reads part `part` of the source at
/// `source`: `Ingest <name>: part 2 of 3`.
pub fn part_title(source: &VaultPath, part: &SourcePart) -> String {
    format!(
        "Ingest {}: part {} of {}",
        source.get_clean_name(),
        part.number,
        part.parts
    )
}

/// Start the next part of a long source after the user decided on the
/// part of turn `turn_id` (spec Q10): the next part runs as a new
/// follow-up turn with its own card. Returns `true` when a turn was added.
///
/// The user decides by confirming the card (any outcome of the run), by
/// dismissing it, or there is nothing to decide because the answer brought
/// no card. A confirm with every item unticked decides nothing: the group
/// does not run (`ActionGroup::begin` gives `None`), the card stays open,
/// and the user dismisses it to go on. So a frontend
/// calls this after an answer lands and after a dismiss, and
/// [`actions_done`] calls it after a confirmed group ran.
///
/// Nothing starts without an Ask engine, while the card is open or runs,
/// for a turn that failed or still thinks, after the last part that is read,
/// and when the turn is no longer the last of the thread: a question typed
/// after it, or Clear, stops the parts that remain. A failed part stops them
/// too; a regenerate of that part goes on from there.
pub fn continue_parts(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    turn_id: u64,
    tx: &AppTx,
) -> bool {
    if engine.is_none() {
        return false;
    }
    let Some(turn) = thread.turns().last().filter(|t| t.id == turn_id) else {
        return false;
    };
    let (Some(path), Some(part)) = (turn.ingest_path.clone(), turn.ingest_part) else {
        return false;
    };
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
    let history = thread.history();
    let id = thread.ask_ingest_part(part_title(&path, &next), path.clone(), next);
    spawn_ingest(thread, engine, vault, tx, id, history, path);
    true
}

/// Settle a finished action run for turn `turn_id`, in the one order that is
/// safe: read the notices while the group is still `Running`, record the
/// results, send the notices on `tx` (a reload of each changed note, and the
/// file messages), then start the follow-up of a first ingest card that
/// finished well. Sending the notices here means a frontend cannot get the
/// order wrong: after the results are recorded the notices would be empty and
/// a stale editor buffer could overwrite the confirmed change. Returns `true`
/// when a follow-up turn was added. A turn that is gone does nothing.
pub fn actions_done(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    turn_id: u64,
    results: Vec<(usize, Result<ItemDone, String>)>,
    record: Option<kimun_core::UndoRecord>,
    tx: &AppTx,
) -> bool {
    let notices = thread
        .group_mut(turn_id)
        .map(|g| action_notices(g, &results))
        .unwrap_or_default();
    // An item that ran may have changed the vault: a rename, a new page, a property fix or a regroup.
    // The thread's vault context (with its wiki catalogue) is then stale, so the next question builds
    // it again. A group stops at its first failure, so any result means an item ran.
    if !results.is_empty() {
        thread.context_slot().reset();
    }
    thread.finish_actions(turn_id, results);
    if let Some(record) = record {
        thread.set_undo_record(turn_id, record);
    }
    for notice in notices {
        tx.send(notice).ok();
    }
    continue_ingest(thread, engine, vault, turn_id, tx)
        || continue_parts(thread, engine, vault, turn_id, tx)
        || continue_with_results(thread, engine, vault, turn_id, tx)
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
pub fn continue_with_results(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    turn_id: u64,
    tx: &AppTx,
) -> bool {
    let Some(engine) = engine else {
        return false;
    };
    let Some(turn) = thread.turns().iter().find(|t| t.id == turn_id) else {
        return false;
    };
    if turn.ingest_start || turn.ingest_path.is_some() {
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
    let history = thread.history();
    let Some(id) = thread.ask_continuation(turn_id, results) else {
        return false;
    };
    let Some(request) = continuation_request(thread, id, history) else {
        return false;
    };
    spawn_ask(thread, engine, vault, tx, request);
    true
}

/// The request of continuation turn `id`: its question, pasted blocks and
/// results, with `history`. `None` for a turn that is no continuation.
fn continuation_request(
    thread: &Thread,
    id: u64,
    history: Vec<(String, String)>,
) -> Option<TurnRequest> {
    let turn = thread.turns().iter().find(|t| t.id == id)?;
    let continuation = turn.continuation.clone()?;
    Some(TurnRequest {
        question: continuation.question,
        pasted: continuation.pasted,
        history,
        turn_id: id,
        lint: turn.lint,
        results: Some(continuation.results),
        limits: turn.mode.limits(),
    })
}

/// Run the selected turn `id` again: an ingest follow-up reads its note again,
/// any other turn asks its question again. Both re-retrieve, so the answer
/// brings fresh sources. Returns `false`, and leaves the turn alone, without an
/// Ask engine, for an ingest turn without a vault, and when the turn cannot run
/// again (it is in flight, its group runs, or it only starts an ingest).
pub fn regenerate(
    thread: &mut Thread,
    engine: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    id: u64,
    tx: &AppTx,
) -> bool {
    let Some(engine) = engine else {
        return false;
    };
    let turn = thread.turns().iter().find(|t| t.id == id);
    let ingest_path = turn.and_then(|t| t.ingest_path.clone());
    // The pasted blocks go again with the question.
    let pasted = turn.map(|t| t.pasted.clone()).unwrap_or_default();
    if ingest_path.is_some() && vault.is_none() {
        return false;
    }
    let Some((question, lint)) = thread.regenerate_run(id) else {
        return false;
    };
    // A task asks for approval again: its estimate shows, and the run
    // starts on Approve ([`approve_task`]).
    if thread
        .turns()
        .iter()
        .any(|t| t.id == id && t.mode == TurnMode::Task)
    {
        return true;
    }
    let history = thread.history();
    // A continuation sends its question and results again.
    if let Some(request) = continuation_request(thread, id, history.clone()) {
        spawn_ask(thread, engine, vault, tx, request);
        return true;
    }
    match ingest_path {
        Some(path) => spawn_ingest(thread, Some(engine), vault, tx, id, history, path),
        None => spawn_ask(
            thread,
            engine,
            vault,
            tx,
            TurnRequest {
                question,
                pasted,
                history,
                turn_id: id,
                lint,
                results: None,
                limits: Limits::CHAT,
            },
        ),
    }
    true
}

/// The messages that tell the editor and the file list about the confirmed
/// actions that succeeded, mapped from what core reports each one changed
/// ([`ItemDone::effect`]); see [`effect_notices`]. A client step that saved
/// a note reports it `FileOp::Created`. Mirrors `ActionGroup::finish`:
/// nothing unless the group is `Running`, and nothing from the first failure
/// on.
pub fn action_notices(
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
    use crate::ask::jobs::LintMode;
    use crate::ask::{Thread, TurnStatus};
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
        let (mut thread, id) = thread_with_group();
        confirm_group(&mut thread, Some(&vault), id, &tx);
        let Some(AppMessage::Ask(AskData::ActionsDone {
            turn_id, results, ..
        })) = rx.recv().await
        else {
            panic!("expected ActionsDone");
        };
        assert_eq!(turn_id, id);
        assert_eq!(results.len(), 2);
        assert_eq!(
            thread.group_mut(id).unwrap().state,
            crate::ask::actions::GroupState::Running
        );
        assert!(thread.group_mut(id).unwrap().begin().is_none());
        confirm_group(&mut thread, Some(&vault), id, &tx);
        // Once every sender is gone the channel ends: a second job would
        // have delivered a message first.
        drop(tx);
        assert!(rx.recv().await.is_none(), "no second job");
    }

    #[tokio::test]
    async fn confirm_without_a_vault_leaves_the_group_open() {
        let (_stub, _client, _vault, tx, _rx) = setup(false).await;
        let (mut thread, id) = thread_with_group();
        confirm_group(&mut thread, None, id, &tx);
        assert_eq!(
            thread.group_mut(id).unwrap().state,
            crate::ask::actions::GroupState::Open
        );
    }

    #[test]
    fn dismiss_closes_the_group() {
        let (mut thread, id) = thread_with_group();
        dismiss_group(&mut thread, id);
        assert_eq!(
            thread.group_mut(id).unwrap().state,
            crate::ask::actions::GroupState::Dismissed
        );
    }

    #[tokio::test]
    async fn dismissing_a_clip_card_forgets_the_follow_up() {
        let (_stub, engine, vault, tx, mut rx) = setup(true).await;
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &engine, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        assert!(thread.turns()[0].pending_ingest.is_some());
        dismiss_group(&mut thread, id);
        assert!(thread.turns()[0].pending_ingest.is_none());
        assert!(!continue_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
        assert_eq!(thread.turns().len(), 1);
    }

    #[tokio::test]
    async fn dismiss_while_the_clip_card_runs_keeps_the_follow_up() {
        let (_stub, engine, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &engine, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        thread.group_mut(id).unwrap().begin().unwrap();
        dismiss_group(&mut thread, id);
        assert!(thread.turns()[0].pending_ingest.is_some());
        let done = ItemDone {
            saved: Some(saved),
            already: false,
            ..Default::default()
        };
        thread.finish_actions(id, vec![(0, Ok(done))]);
        assert!(continue_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
    }

    #[tokio::test]
    async fn confirm_with_nothing_ticked_runs_nothing_and_keeps_the_follow_up() {
        let (_stub, engine, vault, tx, mut rx) = setup(true).await;
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &engine, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        toggle_item(&mut thread, id, 0);
        confirm_group(&mut thread, Some(&vault), id, &tx);
        assert_eq!(
            thread.group_mut(id).unwrap().state,
            crate::ask::actions::GroupState::Open
        );
        assert!(thread.turns()[0].pending_ingest.is_some());
    }

    #[test]
    fn tick_toggles_an_item_by_turn_id() {
        let (mut thread, id) = thread_with_group();
        assert!(thread.group_mut(id).unwrap().items[1].ticked);
        toggle_item(&mut thread, id, 1);
        assert!(!thread.group_mut(id).unwrap().items[1].ticked);
        toggle_item(&mut thread, id, 1);
        assert!(thread.group_mut(id).unwrap().items[1].ticked);
        toggle_item(&mut thread, 9999, 0);
    }

    #[tokio::test]
    async fn lint_without_an_engine_does_nothing() {
        let (_stub, engine, _vault, tx, _rx) = setup(false).await;
        let mut thread = Thread::default();
        assert_eq!(
            submit_lint(&mut thread, None, None, &tx),
            LintStart::NoEngine
        );
        assert!(thread.is_empty());
        assert_eq!(
            submit_lint(&mut thread, Some(&engine), None, &tx),
            LintStart::Started
        );
        let turn = thread.selected().unwrap();
        assert_eq!(turn.question, "Lint wiki");
        assert_eq!(turn.lint, LintMode::Command);
    }

    #[tokio::test]
    async fn typed_lint_starts_a_typed_lint_turn() {
        let (_stub, engine, vault, tx, _rx) = setup(true).await;
        let mut thread = Thread::default();
        let typed = start_typed(&mut thread, Some(&engine), Some(&vault), " Lint ", &tx);
        assert_eq!(typed, Typed::Lint(true));
        let turn = thread.selected().unwrap();
        assert_eq!(turn.question, "Lint");
        assert_eq!(turn.lint, LintMode::Typed);
        let mut empty = Thread::default();
        assert_eq!(
            start_typed(&mut empty, None, None, "lint", &tx),
            Typed::Lint(false)
        );
        assert!(empty.is_empty());
    }

    #[tokio::test]
    async fn typed_ingest_starts_an_ingest_start_turn() {
        let (_stub, engine, vault, tx, mut rx) = setup(true).await;
        let mut thread = Thread::default();
        let typed = start_typed(
            &mut thread,
            Some(&engine),
            Some(&vault),
            "ingest https://a.example/x",
            &tx,
        );
        assert_eq!(typed, Typed::Ingest(true));
        assert_eq!(thread.turns().len(), 1);
        assert!(matches!(
            rx.recv().await,
            Some(AppMessage::Ask(AskData::IngestStart { .. }))
        ));
        let mut none = Thread::default();
        assert_eq!(
            start_typed(&mut none, None, Some(&vault), "ingest b", &tx),
            Typed::Ingest(false)
        );
        assert!(none.is_empty());
    }

    #[tokio::test]
    async fn a_quoted_note_name_of_several_words_starts_an_ingest() {
        let (_stub, engine, vault, tx, _rx) = setup(true).await;
        let mut thread = Thread::default();
        let typed = start_typed(
            &mut thread,
            Some(&engine),
            Some(&vault),
            "ingest \"Bee health\"",
            &tx,
        );
        assert_eq!(typed, Typed::Ingest(true));
        assert_eq!(thread.turns().len(), 1);
    }

    #[tokio::test]
    async fn other_text_is_left_as_a_question() {
        let (_stub, engine, vault, tx, _rx) = setup(true).await;
        let mut thread = Thread::default();
        for text in [
            "lint the wiki",
            "what is ingest",
            "ingest a b",
            "ingest \"a b",
            "",
            "why?",
        ] {
            assert_eq!(
                start_typed(&mut thread, Some(&engine), Some(&vault), text, &tx),
                Typed::Question,
                "{text}"
            );
        }
        assert!(thread.is_empty());
    }

    #[tokio::test]
    async fn submit_question_sends_one_job() {
        let (_stub, engine, vault, tx, mut rx) = setup(false).await;
        let mut thread = Thread::default();
        let id = submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "why?".into(),
            Vec::new(),
        );
        assert_eq!(thread.selected().unwrap().id, id);
        assert_eq!(thread.selected().unwrap().question, "why?");
        assert_eq!(thread.selected().unwrap().lint, LintMode::Off);
        assert!(matches!(
            rx.recv().await,
            Some(AppMessage::Ask(AskData::AnswerReady { turn_id, .. })) if turn_id == id
        ));
        assert!(rx.try_recv().is_err(), "one job, one answer");
    }

    #[tokio::test]
    async fn a_typed_run_is_refused_while_busy_and_a_question_is_not() {
        let (_stub, engine, vault, tx, _rx) = setup(true).await;
        let mut thread = Thread::default();
        thread.ask("pending".into());
        for text in ["lint", "ingest https://a.example/x", "ingest note"] {
            assert_eq!(
                start_typed(&mut thread, Some(&engine), Some(&vault), text, &tx),
                Typed::Busy,
                "{text}"
            );
        }
        assert_eq!(thread.turns().len(), 1, "no second run started");
        assert_eq!(
            start_typed(&mut thread, Some(&engine), Some(&vault), "why?", &tx),
            Typed::Question
        );
    }

    async fn start(
        thread: &mut Thread,
        engine: &AskEngine,
        vault: &Arc<NoteVault>,
        tx: &AppTx,
        rx: &mut Rx,
        arg: IngestArg,
    ) {
        assert!(submit_ingest_start(
            thread,
            Some(engine),
            Some(vault),
            arg,
            tx
        ));
        let Some(AppMessage::Ask(AskData::IngestStart { turn_id, start })) = rx.recv().await else {
            panic!("expected IngestStart");
        };
        handle_ingest_start(thread, Some(engine), Some(vault), turn_id, start, tx);
    }

    #[tokio::test]
    async fn an_ingest_start_with_a_url_in_a_wiki_vault_makes_the_clip_card_and_no_model_call() {
        let (stub, engine, vault, tx, mut rx) = setup(true).await;
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &engine, &vault, &tx, &mut rx, arg).await;
        let turn = &thread.turns()[0];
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
    async fn an_ingest_start_without_an_engine_or_vault_starts_nothing() {
        let (_stub, engine, vault, tx, _rx) = setup(false).await;
        let mut thread = Thread::default();
        let arg = || IngestArg::Url("https://a.example/x".into());
        assert!(!submit_ingest_start(
            &mut thread,
            None,
            Some(&vault),
            arg(),
            &tx
        ));
        assert!(!submit_ingest_start(
            &mut thread,
            Some(&engine),
            None,
            arg(),
            &tx
        ));
        assert!(thread.is_empty());
    }

    #[tokio::test]
    async fn continue_after_the_card_sends_the_follow_up_job() {
        let (stub, engine, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &engine, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        thread.group_mut(id).unwrap().begin().unwrap();
        let done = ItemDone {
            saved: Some(saved),
            already: false,
            ..Default::default()
        };
        thread.finish_actions(id, vec![(0, Ok(done))]);
        assert!(matches!(
            thread.group_mut(id).unwrap().items[0].state,
            ItemState::Done
        ));
        assert!(continue_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
        assert_eq!(thread.turns().len(), 2);
        assert_eq!(
            thread.selected().unwrap().question,
            "Ingest page: wiki changes"
        );
        let Some(AppMessage::Ask(AskData::AnswerReady { .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        let calls = stub.prompts();
        assert!(!calls.is_empty(), "one follow-up job asked the model");
        assert!(calls[0].contains("Bees sting."), "{}", calls[0]);
        // The follow-up is taken once.
        assert!(!continue_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
    }

    #[tokio::test]
    async fn an_ingest_that_starts_at_once_without_an_engine_fails_its_turn() {
        let (_stub, _client, vault, tx, _rx) = setup(true).await;
        let mut thread = Thread::default();
        let id = thread.ask_ingest_start("Ingest page".into());
        let start = Ok(IngestStart::Now {
            path: VaultPath::note_path_from("sources/page"),
            wiki: true,
        });
        handle_ingest_start(&mut thread, None, Some(&vault), id, start, &tx);
        assert!(
            matches!(
                &thread.turns()[0].status,
                crate::ask::TurnStatus::Error(e) if e == NO_CLIENT
            ),
            "the turn fails with a plain message"
        );
        assert!(!thread.busy(), "the turn does not wait forever");
    }

    #[tokio::test]
    async fn continue_without_an_engine_keeps_the_follow_up() {
        let (_stub, engine, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &engine, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        thread.group_mut(id).unwrap().begin().unwrap();
        let done = ItemDone {
            saved: Some(saved),
            already: false,
            ..Default::default()
        };
        thread.finish_actions(id, vec![(0, Ok(done))]);
        assert!(!continue_ingest(&mut thread, None, Some(&vault), id, &tx));
        assert!(
            thread.turns()[0].pending_ingest.is_some(),
            "the follow-up is not lost"
        );
        assert!(continue_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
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
            actions_done(&mut thread, None, None, id, results, None, &tx);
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

    #[tokio::test]
    async fn actions_done_sends_the_reload_notice_and_finishes_the_group() {
        let (_stub, engine, vault, tx, mut rx) = setup(false).await;
        let (mut thread, id) = revise_group_thread();
        let results = vec![(0, did(vec![NoteChange::Changed(np("a"))]))];
        let started = actions_done(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            results,
            None,
            &tx,
        );
        assert!(started, "a continuation follows the confirmed group");
        assert_eq!(
            thread.group_mut(id).unwrap().state,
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
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &engine, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        thread.group_mut(id).unwrap().begin().unwrap();
        let done = ItemDone {
            saved: Some(saved.clone()),
            already: false,
            ..Default::default()
        };
        let started = actions_done(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            vec![(0, Ok(done))],
            None,
            &tx,
        );
        assert!(started);
        assert_eq!(thread.turns().len(), 2);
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
        let (mut thread, first, second) = two_groups();
        thread.group_mut(first).unwrap().begin().unwrap();
        let record = kimun_core::UndoRecord {
            created: vec![np("a")],
            ..Default::default()
        };
        actions_done(
            &mut thread,
            None,
            None,
            first,
            vec![(0, Ok(ItemDone::default()))],
            Some(record),
            &tx,
        );
        assert!(thread.can_undo(first));

        confirm_group(&mut thread, Some(&vault), second, &tx);
        assert!(!thread.can_undo(first), "only the last confirmed group");
        assert!(thread.take_undo(first).is_none());
        assert_eq!(
            thread.group_mut(first).unwrap().state,
            GroupState::Finished,
            "the old card stays finished"
        );
    }

    #[tokio::test]
    async fn two_running_groups_leave_only_the_last_confirmed_one_undoable() {
        for b_first in [false, true] {
            let (_stub, _engine, vault, tx, mut rx) = setup(false).await;
            let mut thread = Thread::default();
            let mut ids = Vec::new();
            for path in ["ga", "gb"] {
                let id = thread.ask("q".into());
                let group = ActionGroup::from_proposals(vec![append(path)], 0).unwrap();
                assert!(thread.complete(id, "ok".into(), vec![], Some(group)));
                ids.push(id);
            }
            let (a, b) = (ids[0], ids[1]);
            confirm_group(&mut thread, Some(&vault), a, &tx);
            confirm_group(&mut thread, Some(&vault), b, &tx);
            assert!(thread.group_mut(a).unwrap().is_running());
            assert!(thread.group_mut(b).unwrap().is_running());

            // Both jobs report; feed them in the order under test.
            let mut done = std::collections::HashMap::new();
            while done.len() < 2 {
                if let Some(AppMessage::Ask(AskData::ActionsDone {
                    turn_id,
                    results,
                    record,
                })) = rx.recv().await
                {
                    assert!(record.is_some());
                    done.insert(turn_id, (results, record));
                }
            }
            let order = if b_first { [b, a] } else { [a, b] };
            for id in order {
                let (results, record) = done.remove(&id).unwrap();
                actions_done(&mut thread, None, None, id, results, record, &tx);
            }
            assert!(!thread.can_undo(a), "b_first={b_first}");
            assert!(thread.can_undo(b), "b_first={b_first}");

            undo_group(&mut thread, Some(&vault), b, &tx);
            let (turn_id, result) = loop {
                if let Some(AppMessage::Ask(AskData::UndoDone { turn_id, result })) =
                    rx.recv().await
                {
                    break (turn_id, result);
                }
            };
            assert_eq!(turn_id, b);
            undo_done(&mut thread, b, result, &tx);
            assert_eq!(thread.group_mut(b).unwrap().state, GroupState::Undone);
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
            let (mut thread, first, _) = two_groups();
            thread.group_mut(first).unwrap().begin().unwrap();
            let record = kimun_core::UndoRecord {
                created: vec![np("a")],
                ..Default::default()
            };
            actions_done(
                &mut thread,
                None,
                None,
                first,
                vec![(0, Ok(ItemDone::default()))],
                Some(record),
                &tx,
            );
            assert!(thread.can_undo(first));

            let card = thread.ask("add bees to the wiki".into());
            let step = ClientStep::CopyToSources { from: note.clone() };
            let group = ActionGroup::client(step, "Add notes/bees to the wiki as a source".into());
            assert!(thread.complete(card, "ok".into(), vec![], Some(group)));
            confirm_group(&mut thread, Some(&vault), card, &tx);
            assert!(
                !thread.can_undo(first),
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
            actions_done(&mut thread, None, Some(&vault), card, results, record, &tx);
            assert_eq!(thread.can_undo(card), !copied_before);
            assert!(!thread.can_undo(first));
        }
    }

    #[tokio::test]
    async fn undo_done_records_the_report_and_tells_the_file_list() {
        let (_stub, _engine, _vault, tx, mut rx) = setup(false).await;
        let (mut thread, id) = revise_group_thread();
        let record = kimun_core::UndoRecord {
            created: vec![np("b")],
            ..Default::default()
        };
        actions_done(
            &mut thread,
            None,
            None,
            id,
            vec![(0, Ok(ItemDone::default()))],
            Some(record),
            &tx,
        );
        while rx.try_recv().is_ok() {}
        assert!(thread.take_undo(id).is_some());
        assert_eq!(thread.group_mut(id).unwrap().state, GroupState::Undoing);
        assert!(thread.busy(), "an undo keeps Ask busy");
        let report = kimun_core::UndoReport {
            restored: vec![np("a")],
            removed: vec![np("b")],
            skipped: vec![(np("c"), "It was edited after the group ran.".into())],
            partial: false,
        };
        undo_done(&mut thread, id, Ok(report), &tx);
        let group = thread.group_mut(id).unwrap();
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
    async fn actions_done_of_a_removed_turn_does_nothing() {
        let (_stub, engine, vault, tx, mut rx) = setup(false).await;
        let (mut thread, _id) = revise_group_thread();
        let results = vec![(0, Ok(ItemDone::default()))];
        assert!(!actions_done(
            &mut thread,
            Some(&engine),
            Some(&vault),
            9999,
            results,
            None,
            &tx
        ));
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn regenerate_of_a_normal_turn_asks_the_question_again() {
        let (stub, engine, vault, tx, mut rx) = setup(false).await;
        let mut thread = Thread::default();
        let id = thread.ask("why?".into());
        assert!(thread.complete(id, "a".into(), vec![], None));
        assert!(regenerate(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
        assert!(matches!(thread.turns()[0].status, TurnStatus::Thinking));
        let Some(AppMessage::Ask(AskData::AnswerReady { .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        let calls = stub.prompts();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].contains("why?"), "{}", calls[0]);
    }

    #[tokio::test]
    async fn regenerate_of_an_ingest_follow_up_reads_the_note_again() {
        let (stub, engine, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut thread = Thread::default();
        assert!(submit_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            saved,
            true,
            false,
            &tx
        ));
        let Some(AppMessage::Ask(AskData::AnswerReady { turn_id, .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        assert!(thread.complete(turn_id, "a".into(), vec![], None));
        assert!(regenerate(
            &mut thread,
            Some(&engine),
            Some(&vault),
            turn_id,
            &tx
        ));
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
        let mut thread = Thread::default();
        let path = VaultPath::note_path_from("sources/page");
        assert!(submit_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            path,
            true,
            false,
            &tx
        ));
        let id = thread.turns()[0].id;
        assert!(thread.complete(id, "a".into(), vec![], None));
        assert!(!regenerate(&mut thread, Some(&engine), None, id, &tx));
        assert!(matches!(thread.turns()[0].status, TurnStatus::Done));
        assert!(!regenerate(&mut thread, None, Some(&vault), id, &tx));
    }
}
