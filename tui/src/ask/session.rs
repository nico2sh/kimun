//! The glue between the Ask jobs and a turn, shared by both frontends: it
//! ticks, dismisses and confirms an action group, starts a lint run, and runs
//! an ingest from its first card to its follow-up. The functions take the
//! thread state, the client, the vault and the app channel, and know no keys
//! and no drawing. A frontend keeps its own input handling and scroll
//! follow, and calls these.

use std::sync::Arc;

use kimun_core::nfs::VaultPath;
use kimun_core::{NoteVault, VaultAction, group_page_path, regroup_target, split_parent_target};

use crate::ask::Thread;
use crate::ask::actions::{ActionGroup, GroupState, ItemAction, ItemDone};
use crate::ask::engine::AskEngine;
use crate::ask::ingest::{
    IngestArg, IngestStart, card_answer, follow_up_title, parse_ingest, plan_start, start_title,
};
use crate::ask::jobs::{AskJob, LintMode};
use crate::ask::lint::{LINT_TITLE, is_lint_word};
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
    crate::ask::jobs::spawn_run_actions(vault.clone(), id, items, generated_by, tx.clone());
}

/// What one turn asks: the text, the history that goes with it, the turn it
/// belongs to, and the lint mode.
pub struct TurnRequest {
    pub question: String,
    pub history: Vec<(String, String)>,
    pub turn_id: u64,
    pub lint: LintMode,
}

/// The job of a turn: the client, the vault and context slot of the thread,
/// and the request values. The job always allows actions: both apps show the cards.
pub fn ask_job(
    thread: &Thread,
    client: &AskEngine,
    vault: Option<&Arc<NoteVault>>,
    tx: &AppTx,
    request: TurnRequest,
) -> AskJob {
    AskJob {
        engine: client.clone(),
        vault: vault.cloned(),
        slot: thread.context_slot(),
        question: request.question,
        history: request.history,
        turn_id: request.turn_id,
        lint: request.lint,
        ingest: None,
        tx: tx.clone(),
    }
}

/// Spawn the ask job for a turn. It delivers `AskData::AnswerReady` on `tx`.
/// A new turn and a regenerate both come here, so both take fresh sources.
pub fn spawn_ask(
    thread: &Thread,
    client: &AskEngine,
    vault: Option<&Arc<NoteVault>>,
    tx: &AppTx,
    request: TurnRequest,
) {
    tokio::spawn(crate::ask::jobs::ask(ask_job(
        thread, client, vault, tx, request,
    )));
}

/// Add the turn of a plain question and take the history that goes with it.
/// The history is read before the turn is added. Returns the history and the
/// id of the new turn, which is selected.
pub fn begin_question(thread: &mut Thread, question: &str) -> (Vec<(String, String)>, u64) {
    let history = thread.history();
    let turn_id = thread.ask_with(question.to_string(), LintMode::Off);
    (history, turn_id)
}

/// Send a plain question: add its turn (see [`begin_question`]) and spawn the
/// ask job. Returns the id of the new turn. Both apps use this path for
/// [`Typed::Question`]: the question is `ask_with(.., LintMode::Off)`, which is
/// also what `Thread::ask` does.
pub fn submit_question(
    thread: &mut Thread,
    client: &AskEngine,
    vault: Option<&Arc<NoteVault>>,
    tx: &AppTx,
    question: String,
) -> u64 {
    let (history, turn_id) = begin_question(thread, &question);
    spawn_ask(
        thread,
        client,
        vault,
        tx,
        TurnRequest {
            question,
            history,
            turn_id,
            lint: LintMode::Off,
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
    /// No client: nothing started and nothing is shown.
    NoClient,
}

/// Start the lint run: a turn that shows `Lint wiki`, and the job that runs
/// the wiki check. While the thread is busy it starts nothing and returns
/// [`LintStart::Busy`]. Without a client it does nothing, so no turn is left
/// `Thinking` for ever.
pub fn submit_lint(
    thread: &mut Thread,
    client: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    tx: &AppTx,
) -> LintStart {
    if thread.busy() {
        return LintStart::Busy;
    }
    let Some(client) = client else {
        return LintStart::NoClient;
    };
    let history = thread.history();
    let turn_id = thread.ask_lint();
    spawn_ask(
        thread,
        client,
        vault,
        tx,
        TurnRequest {
            question: LINT_TITLE.to_string(),
            history,
            turn_id,
            lint: LintMode::Command,
        },
    );
    LintStart::Started
}

/// What a frontend says when a typed run is refused because Ask is busy.
pub const BUSY: &str = "Ask is busy. Try again when the answer is done.";

/// Why the turn that starts an ingest cannot run again: it asked the vault,
/// not the server.
pub const NO_REGENERATE_START: &str =
    "This turn only starts an ingest, so it cannot run again. Type the ingest again.";

/// The message of an ingest turn that cannot ask the server, because Ask has
/// no client.
pub const NO_CLIENT: &str = "Ask cannot reach the server, so the ingest stopped.";

/// What typed text did: the shared check of both question boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed {
    /// A typed `lint` or `ingest <arg>` while Ask is busy: nothing started.
    /// The caller shows [`BUSY`] and keeps the typed text.
    Busy,
    /// A plain question: nothing started, the caller sends it as usual.
    Question,
    /// A typed `lint` run: `true` when its turn started (without a client
    /// nothing happens and the caller leaves the box as it is).
    Lint(bool),
    /// A typed `ingest <arg>`: `true` when its start turn began (without a
    /// client or vault nothing happens).
    Ingest(bool),
}

/// Whether the typed text starts a Lint or an Ingest run, not a question.
pub fn is_typed_run(text: &str) -> bool {
    is_lint_word(text) || parse_ingest(text).is_some()
}

/// Check the typed text. The word `lint` alone starts a typed Lint run (a
/// turn that shows the typed text, `LintMode::Typed`). `ingest <url or note>`
/// starts an ingest. Anything else is left to the caller as a question. On a
/// started run the caller clears its box and follows the new turn. While the
/// thread is busy (see [`Thread::busy`]) a typed run is refused with
/// [`Typed::Busy`]; a plain question is still allowed.
pub fn start_typed(
    thread: &mut Thread,
    client: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    text: &str,
    tx: &AppTx,
) -> Typed {
    if thread.busy() && is_typed_run(text) {
        return Typed::Busy;
    }
    if let Some(arg) = parse_ingest(text) {
        return Typed::Ingest(submit_ingest_start(thread, client, vault, arg, tx));
    }
    if !is_lint_word(text) {
        return Typed::Question;
    }
    let Some(client) = client else {
        return Typed::Lint(false);
    };
    let question = text.trim().to_string();
    let history = thread.history();
    let turn_id = thread.ask_with(question.clone(), LintMode::Typed);
    spawn_ask(
        thread,
        client,
        vault,
        tx,
        TurnRequest {
            question,
            history,
            turn_id,
            lint: LintMode::Typed,
        },
    );
    Typed::Lint(true)
}

/// Start `ingest <arg>`: a turn that asks the vault how the ingest begins.
/// The answer comes back as `AskData::IngestStart`, and goes to
/// [`handle_ingest_start`]. With no client or no vault nothing happens and
/// this returns `false`.
pub fn submit_ingest_start(
    thread: &mut Thread,
    client: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    arg: IngestArg,
    tx: &AppTx,
) -> bool {
    if client.is_none() {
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
    client: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    turn_id: u64,
    start: Result<IngestStart, String>,
    tx: &AppTx,
) {
    match start {
        Ok(IngestStart::Card { group, wiki }) => {
            thread.ingest_card(turn_id, card_answer(wiki).to_string(), group, wiki);
        }
        Ok(IngestStart::Now { .. }) if client.is_none() => {
            thread.fail(turn_id, NO_CLIENT.to_string());
        }
        Ok(IngestStart::Now { path, wiki }) => {
            let title = follow_up_title(&path, wiki, false);
            let history = thread.history();
            if thread.ingest_now(turn_id, title, path.clone()) {
                spawn_ingest(thread, client, vault, tx, turn_id, history, path);
            }
        }
        Err(e) => {
            thread.fail(turn_id, e);
        }
    }
}

/// After the first card ran: when it finished well, start the follow-up with
/// the note it saved. A failed or dismissed card starts nothing. Returns
/// `true` when a follow-up turn was added. Without a client the follow-up
/// stays for a later call.
pub fn continue_ingest(
    thread: &mut Thread,
    client: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    turn_id: u64,
    tx: &AppTx,
) -> bool {
    if client.is_none() {
        return false;
    }
    let Some((pending, path, already)) = thread.take_pending_ingest(turn_id) else {
        return false;
    };
    submit_ingest(thread, client, vault, path, pending.wiki, already, tx)
}

/// Start the follow-up turn of an ingest: it reads `path` and asks the server
/// for the changes. With no client nothing happens and this returns `false`.
pub fn submit_ingest(
    thread: &mut Thread,
    client: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    path: VaultPath,
    wiki: bool,
    already: bool,
    tx: &AppTx,
) -> bool {
    if client.is_none() {
        return false;
    }
    let history = thread.history();
    let turn_id = thread.ask_ingest(follow_up_title(&path, wiki, already), path.clone());
    spawn_ingest(thread, client, vault, tx, turn_id, history, path);
    true
}

/// Spawn the job of an ingest follow-up turn. A new turn and a regenerate both
/// come here, so both read the note again.
pub fn spawn_ingest(
    thread: &Thread,
    client: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    tx: &AppTx,
    turn_id: u64,
    history: Vec<(String, String)>,
    path: VaultPath,
) {
    let Some(client) = client else {
        return;
    };
    let job = ask_job(
        thread,
        client,
        vault,
        tx,
        TurnRequest {
            question: String::new(),
            history,
            turn_id,
            lint: LintMode::Off,
        },
    );
    tokio::spawn(crate::ask::jobs::ask_ingest(job, path));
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
    client: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    turn_id: u64,
    results: Vec<(usize, Result<ItemDone, String>)>,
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
    for notice in notices {
        tx.send(notice).ok();
    }
    continue_ingest(thread, client, vault, turn_id, tx)
}

/// Run the selected turn `id` again: an ingest follow-up reads its note again,
/// any other turn asks its question again. Both re-retrieve, so the answer
/// brings fresh sources. Returns `false`, and leaves the turn alone, without a
/// client, for an ingest turn without a vault, and when the turn cannot run
/// again (it is in flight, its group runs, or it only starts an ingest).
pub fn regenerate(
    thread: &mut Thread,
    client: Option<&AskEngine>,
    vault: Option<&Arc<NoteVault>>,
    id: u64,
    tx: &AppTx,
) -> bool {
    let Some(client) = client else {
        return false;
    };
    let ingest_path = thread
        .turns()
        .iter()
        .find(|t| t.id == id)
        .and_then(|t| t.ingest_path.clone());
    if ingest_path.is_some() && vault.is_none() {
        return false;
    }
    let Some((question, lint)) = thread.regenerate_run(id) else {
        return false;
    };
    let history = thread.history();
    match ingest_path {
        Some(path) => spawn_ingest(thread, Some(client), vault, tx, id, history, path),
        None => spawn_ask(
            thread,
            client,
            vault,
            tx,
            TurnRequest {
                question,
                history,
                turn_id: id,
                lint,
            },
        ),
    }
    true
}

/// The messages that tell the editor and the file list about the confirmed
/// actions that succeeded, the same messages the sibling flows send: a
/// property write and an append reload the note from disk, a create and an
/// append report `FileOp::Created` (an append can create its note, and on an
/// existing note `Created` only refreshes a listing), a rename reports
/// `FileOp::Renamed`. Mirrors `ActionGroup::finish`: nothing unless the group
/// is `Running`, and nothing from the first failure on.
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
        let action = match &item.action {
            ItemAction::Vault(a) => a,
            // A client step saved a note: the file list shows it.
            ItemAction::Client(_) => {
                if let Some(path) = &done.saved {
                    notices.push(AppMessage::FileOp(FileOp::Created(path.clone())));
                }
                continue;
            }
        };
        match action {
            VaultAction::CreateNote { path, .. } => {
                notices.push(AppMessage::FileOp(FileOp::Created(path.clone())));
            }
            VaultAction::AppendNote { path, .. } => {
                notices.push(AppMessage::NoteReloadFromDisk(path.clone()));
                notices.push(AppMessage::FileOp(FileOp::Created(path.clone())));
            }
            VaultAction::RenameNote { from, to } => {
                notices.push(AppMessage::FileOp(FileOp::Renamed {
                    from: from.clone(),
                    to: to.clone(),
                }));
            }
            VaultAction::SetProperty { path, .. }
            | VaultAction::AddToList { path, .. }
            | VaultAction::RemoveProperty { path, .. }
            | VaultAction::ReviseNote { path, .. }
            | VaultAction::CiteSource { page: path, .. } => {
                notices.push(AppMessage::NoteReloadFromDisk(path.clone()));
            }
            // A log entry is an append to the log note, which the job names
            // in `saved`. It can create the log, so the file list hears of it.
            VaultAction::AddLogEntry { .. } => {
                if let Some(log) = &done.saved {
                    notices.push(AppMessage::NoteReloadFromDisk(log.clone()));
                    notices.push(AppMessage::FileOp(FileOp::Created(log.clone())));
                }
            }
            // A stamp rewrites only the frontmatter of sources: no file is
            // added or moved, so the file list needs no notice. A `Created` of
            // the vault root would make the Files drawer jump to the root.
            VaultAction::StampSources => {}
            // Each page that moved goes into its folder under the same name,
            // and a split moves its old group page up one folder: a move is a
            // rename, as for `RenameNote`, so an open note follows its file.
            // The regroup writes each group page in place or creates it: a
            // reload shows the new text of an open one, and a `Created`
            // refreshes the listing of its folder (a folder the moves emptied
            // is gone).
            VaultAction::Regroup(plan) => {
                for folder in &plan.folders {
                    for from in &folder.pages {
                        let to = regroup_target(&folder.folder, from);
                        if !from.is_like(&to) {
                            notices.push(AppMessage::FileOp(FileOp::Renamed {
                                from: from.clone(),
                                to,
                            }));
                        }
                    }
                    let group_page = group_page_path(&folder.folder);
                    notices.push(AppMessage::NoteReloadFromDisk(group_page.clone()));
                    notices.push(AppMessage::FileOp(FileOp::Created(group_page)));
                }
                if let Some(parent) = &plan.parent {
                    let to = split_parent_target(&parent.group_page);
                    notices.push(AppMessage::FileOp(FileOp::Renamed {
                        from: parent.group_page.clone(),
                        to: to.clone(),
                    }));
                    notices.push(AppMessage::NoteReloadFromDisk(to));
                }
            }
        }
    }
    notices
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use kimun_core::nfs::VaultPath;
    use kimun_core::{NoteVault, WikiInitOptions};

    use super::*;
    use crate::ask::actions::{ActionGroup, ClientStep, ItemAction, ItemDone, ItemState};
    use crate::ask::ingest::IngestArg;
    use crate::ask::jobs::LintMode;
    use crate::ask::{Thread, TurnStatus};
    use crate::logic::message::{AppMessage, AppTx, AskData, FileOp};
    use crate::server_client::{
        AnswerOptions, AnswerResult, ChunkResult, ContextSize, IngestSource, ProposedAction,
        QueryTransport, RagClient, RagError,
    };

    #[derive(Default)]
    struct Stub {
        calls: Mutex<Vec<(String, Option<IngestSource>)>>,
    }

    #[async_trait]
    impl QueryTransport for Stub {
        async fn search(
            &self,
            _q: &str,
            _c: Option<ContextSize>,
        ) -> Result<Vec<ChunkResult>, RagError> {
            Ok(Vec::new())
        }
        async fn ask(
            &self,
            _q: &str,
            _h: &[(String, String)],
            _c: Option<ContextSize>,
        ) -> Result<AnswerResult, RagError> {
            panic!("the job must call ask_with_context");
        }
        async fn ask_with_context(
            &self,
            query: &str,
            _history: &[(String, String)],
            _c: Option<ContextSize>,
            options: AnswerOptions<'_>,
        ) -> Result<AnswerResult, RagError> {
            self.calls
                .lock()
                .unwrap()
                .push((query.to_string(), options.ingest.cloned()));
            Ok(AnswerResult {
                answer: "Done.".into(),
                sources: vec![],
                trail: vec![],
                proposals: vec![],
                proposals_dropped: 0,
            })
        }
    }

    type Rx = tokio::sync::mpsc::UnboundedReceiver<AppMessage>;

    async fn setup(wiki: bool) -> (Arc<Stub>, AskEngine, Arc<NoteVault>, AppTx, Rx) {
        let vault = crate::test_support::temp_vault("ask_session").await;
        if wiki {
            vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        }
        let stub = Arc::new(Stub::default());
        let client = AskEngine::Server(Arc::new(RagClient::with_transport(stub.clone())));
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        (stub, client, vault, tx, rx)
    }

    /// A thread with one finished turn that holds a group of two appends.
    fn thread_with_group() -> (Thread, u64) {
        let mut thread = Thread::default();
        let id = thread.ask("q".into());
        let group = ActionGroup::from_proposals(
            vec![
                ProposedAction::AppendNote {
                    path: "a".into(),
                    text: "t".into(),
                },
                ProposedAction::AppendNote {
                    path: "b".into(),
                    text: "t".into(),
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
        let Some(AppMessage::Ask(AskData::ActionsDone { turn_id, results })) = rx.recv().await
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
        let (_stub, client, vault, tx, mut rx) = setup(true).await;
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &client, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        assert!(thread.turns()[0].pending_ingest.is_some());
        dismiss_group(&mut thread, id);
        assert!(thread.turns()[0].pending_ingest.is_none());
        assert!(!continue_ingest(
            &mut thread,
            Some(&client),
            Some(&vault),
            id,
            &tx
        ));
        assert_eq!(thread.turns().len(), 1);
    }

    #[tokio::test]
    async fn dismiss_while_the_clip_card_runs_keeps_the_follow_up() {
        let (_stub, client, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &client, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        thread.group_mut(id).unwrap().begin().unwrap();
        dismiss_group(&mut thread, id);
        assert!(thread.turns()[0].pending_ingest.is_some());
        let done = ItemDone {
            saved: Some(saved),
            already: false,
        };
        thread.finish_actions(id, vec![(0, Ok(done))]);
        assert!(continue_ingest(
            &mut thread,
            Some(&client),
            Some(&vault),
            id,
            &tx
        ));
    }

    #[tokio::test]
    async fn confirm_with_nothing_ticked_runs_nothing_and_keeps_the_follow_up() {
        let (_stub, client, vault, tx, mut rx) = setup(true).await;
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &client, &vault, &tx, &mut rx, arg).await;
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
    async fn lint_without_a_client_does_nothing() {
        let (_stub, client, _vault, tx, _rx) = setup(false).await;
        let mut thread = Thread::default();
        assert_eq!(
            submit_lint(&mut thread, None, None, &tx),
            LintStart::NoClient
        );
        assert!(thread.is_empty());
        assert_eq!(
            submit_lint(&mut thread, Some(&client), None, &tx),
            LintStart::Started
        );
        let turn = thread.selected().unwrap();
        assert_eq!(turn.question, "Lint wiki");
        assert_eq!(turn.lint, LintMode::Command);
    }

    #[tokio::test]
    async fn typed_lint_starts_a_typed_lint_turn() {
        let (_stub, client, vault, tx, _rx) = setup(true).await;
        let mut thread = Thread::default();
        let typed = start_typed(&mut thread, Some(&client), Some(&vault), " Lint ", &tx);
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
        let (_stub, client, vault, tx, mut rx) = setup(true).await;
        let mut thread = Thread::default();
        let typed = start_typed(
            &mut thread,
            Some(&client),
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
        let (_stub, client, vault, tx, _rx) = setup(true).await;
        let mut thread = Thread::default();
        let typed = start_typed(
            &mut thread,
            Some(&client),
            Some(&vault),
            "ingest \"Bee health\"",
            &tx,
        );
        assert_eq!(typed, Typed::Ingest(true));
        assert_eq!(thread.turns().len(), 1);
    }

    #[tokio::test]
    async fn other_text_is_left_as_a_question() {
        let (_stub, client, vault, tx, _rx) = setup(true).await;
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
                start_typed(&mut thread, Some(&client), Some(&vault), text, &tx),
                Typed::Question,
                "{text}"
            );
        }
        assert!(thread.is_empty());
    }

    #[tokio::test]
    async fn submit_question_sends_one_job() {
        let (_stub, client, vault, tx, mut rx) = setup(false).await;
        let mut thread = Thread::default();
        let id = submit_question(&mut thread, &client, Some(&vault), &tx, "why?".into());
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
        let (_stub, client, vault, tx, _rx) = setup(true).await;
        let mut thread = Thread::default();
        thread.ask("pending".into());
        for text in ["lint", "ingest https://a.example/x", "ingest note"] {
            assert_eq!(
                start_typed(&mut thread, Some(&client), Some(&vault), text, &tx),
                Typed::Busy,
                "{text}"
            );
        }
        assert_eq!(thread.turns().len(), 1, "no second run started");
        assert_eq!(
            start_typed(&mut thread, Some(&client), Some(&vault), "why?", &tx),
            Typed::Question
        );
    }

    async fn start(
        thread: &mut Thread,
        client: &AskEngine,
        vault: &Arc<NoteVault>,
        tx: &AppTx,
        rx: &mut Rx,
        arg: IngestArg,
    ) {
        assert!(submit_ingest_start(
            thread,
            Some(client),
            Some(vault),
            arg,
            tx
        ));
        let Some(AppMessage::Ask(AskData::IngestStart { turn_id, start })) = rx.recv().await else {
            panic!("expected IngestStart");
        };
        handle_ingest_start(thread, Some(client), Some(vault), turn_id, start, tx);
    }

    #[tokio::test]
    async fn an_ingest_start_with_a_url_in_a_wiki_vault_makes_the_clip_card_and_no_server_call() {
        let (stub, client, vault, tx, mut rx) = setup(true).await;
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &client, &vault, &tx, &mut rx, arg).await;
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
        assert!(stub.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_ingest_start_without_a_client_or_vault_starts_nothing() {
        let (_stub, client, vault, tx, _rx) = setup(false).await;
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
            Some(&client),
            None,
            arg(),
            &tx
        ));
        assert!(thread.is_empty());
    }

    #[tokio::test]
    async fn continue_after_the_card_sends_the_follow_up_job() {
        let (stub, client, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &client, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        thread.group_mut(id).unwrap().begin().unwrap();
        let done = ItemDone {
            saved: Some(saved),
            already: false,
        };
        thread.finish_actions(id, vec![(0, Ok(done))]);
        assert!(matches!(
            thread.group_mut(id).unwrap().items[0].state,
            ItemState::Done
        ));
        assert!(continue_ingest(
            &mut thread,
            Some(&client),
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
        let calls = stub.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1.as_ref().unwrap().text, "Bees sting.");
        drop(calls);
        // The follow-up is taken once.
        assert!(!continue_ingest(
            &mut thread,
            Some(&client),
            Some(&vault),
            id,
            &tx
        ));
    }

    #[tokio::test]
    async fn an_ingest_that_starts_at_once_without_a_client_fails_its_turn() {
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
    async fn continue_without_a_client_keeps_the_follow_up() {
        let (_stub, client, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &client, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        thread.group_mut(id).unwrap().begin().unwrap();
        let done = ItemDone {
            saved: Some(saved),
            already: false,
        };
        thread.finish_actions(id, vec![(0, Ok(done))]);
        assert!(!continue_ingest(&mut thread, None, Some(&vault), id, &tx));
        assert!(
            thread.turns()[0].pending_ingest.is_some(),
            "the follow-up is not lost"
        );
        assert!(continue_ingest(
            &mut thread,
            Some(&client),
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

    fn running(p: ProposedAction) -> ActionGroup {
        running_all(vec![p])
    }

    /// A `Running` group built from `proposals`, every item ticked.
    fn running_all(proposals: Vec<ProposedAction>) -> ActionGroup {
        let mut group = ActionGroup::from_proposals(proposals, 0).unwrap();
        group.begin();
        group
    }

    fn append(path: &str) -> ProposedAction {
        ProposedAction::AppendNote {
            path: path.into(),
            text: "t".into(),
        }
    }

    fn np(s: &str) -> VaultPath {
        VaultPath::note_path_from(s)
    }

    #[test]
    fn a_successful_append_reloads_its_note_and_reports_it_created() {
        let group = running_all(vec![append("a")]);
        let a = np("a");
        assert_eq!(
            words(action_notices(&group, &[(0, Ok(ItemDone::default()))])),
            vec![format!("reload {a}"), format!("created {a}")]
        );
    }

    #[test]
    fn create_rename_and_property_writes_send_the_sibling_messages() {
        let group = running_all(vec![
            ProposedAction::CreateNote {
                path: "c".into(),
                text: "t".into(),
            },
            ProposedAction::RenameNote {
                from: "old".into(),
                to: "new".into(),
            },
            ProposedAction::SetProperty {
                path: "s".into(),
                key: "k".into(),
                value: "v".into(),
            },
            ProposedAction::RemoveProperty {
                path: "r".into(),
                key: "k".into(),
            },
        ]);
        let results: Vec<_> = (0..4).map(|i| (i, Ok(ItemDone::default()))).collect();
        let (c, old, new, s, r) = (np("c"), np("old"), np("new"), np("s"), np("r"));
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
            ProposedAction::ReviseNote {
                path: "wiki/bees".into(),
                old: "a".into(),
                new: "b".into(),
            },
            ProposedAction::StampSources,
        ]);
        let bees = np("wiki/bees");
        assert_eq!(
            words(action_notices(
                &group,
                &[(0, Ok(ItemDone::default())), (1, Ok(ItemDone::default()))]
            )),
            vec![format!("reload {bees}")],
            "a stamp sends no notice: a Created of the root would jump the Files drawer"
        );
        // A failed stamp refreshes nothing.
        assert!(words(action_notices(&group, &[(1, Err("boom".into()))])).is_empty());
    }

    #[test]
    fn a_regroup_renames_the_pages_that_moved_and_reloads_the_group_pages() {
        use crate::server_client::dto::{RegroupFolderWire, RegroupParentWire};
        let group = running_all(vec![ProposedAction::Regroup {
            folders: vec![RegroupFolderWire {
                folder: "/wiki/bees".into(),
                summary: "s".into(),
                // The second page is already in place.
                pages: vec!["/wiki/hive.md".into(), "/wiki/bees/queen.md".into()],
            }],
            parent: Some(RegroupParentWire {
                group_page: "/wiki/old/old.md".into(),
                summary: "s".into(),
            }),
        }]);
        let got = words(action_notices(&group, &[(0, Ok(ItemDone::default()))]));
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
            actions_done(&mut thread, None, None, id, results, &tx);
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
        assert!(action_notices(&group, &[(0, Ok(ItemDone::default()))]).is_empty());
    }

    #[test]
    fn notices_for_create_rename_revise_and_add() {
        let np = VaultPath::note_path_from;
        let ok = [(0, Ok(ItemDone::default()))];
        let group = running(ProposedAction::CreateNote {
            path: "a".into(),
            text: "t".into(),
        });
        assert_eq!(
            words(action_notices(&group, &ok)),
            [format!("created {}", np("a"))]
        );
        let group = running(ProposedAction::RenameNote {
            from: "a".into(),
            to: "b".into(),
        });
        assert_eq!(
            words(action_notices(&group, &ok)),
            [format!("renamed {} {}", np("a"), np("b"))]
        );
        let group = running(ProposedAction::ReviseNote {
            path: "a".into(),
            old: "x".into(),
            new: "y".into(),
        });
        assert_eq!(
            words(action_notices(&group, &ok)),
            [format!("reload {}", np("a"))]
        );
        let group = running(ProposedAction::AddToList {
            path: "a".into(),
            key: "sources".into(),
            item: "[[s]]".into(),
        });
        assert_eq!(
            words(action_notices(&group, &ok)),
            [format!("reload {}", np("a"))]
        );
        assert!(action_notices(&group, &[(0, Err("boom".into()))]).is_empty());
    }

    #[test]
    fn a_cite_reloads_its_page_and_a_log_entry_reloads_the_log() {
        use crate::ask::actions::CardProposal;
        let mut group = ActionGroup::from_card_proposals(
            vec![
                CardProposal::CiteSource {
                    path: "wiki/memory".into(),
                    source: "wiki/sources/wozniak".into(),
                },
                CardProposal::AddLogEntry {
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
        };
        let memory = np("wiki/memory");
        assert_eq!(
            words(action_notices(
                &group,
                &[(0, Ok(ItemDone::default())), (1, Ok(logged))]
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
            vec![ProposedAction::ReviseNote {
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
        let (_stub, client, vault, tx, mut rx) = setup(false).await;
        let (mut thread, id) = revise_group_thread();
        let results = vec![(0, Ok(ItemDone::default()))];
        let started = actions_done(&mut thread, Some(&client), Some(&vault), id, results, &tx);
        assert!(!started);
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
        let (stub, client, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut thread = Thread::default();
        let arg = IngestArg::Url("https://a.example/x".into());
        start(&mut thread, &client, &vault, &tx, &mut rx, arg).await;
        let id = thread.turns()[0].id;
        thread.group_mut(id).unwrap().begin().unwrap();
        let done = ItemDone {
            saved: Some(saved.clone()),
            already: false,
        };
        let started = actions_done(
            &mut thread,
            Some(&client),
            Some(&vault),
            id,
            vec![(0, Ok(done))],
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
        assert_eq!(stub.calls.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn actions_done_of_a_removed_turn_does_nothing() {
        let (_stub, client, vault, tx, mut rx) = setup(false).await;
        let (mut thread, _id) = revise_group_thread();
        let results = vec![(0, Ok(ItemDone::default()))];
        assert!(!actions_done(
            &mut thread,
            Some(&client),
            Some(&vault),
            9999,
            results,
            &tx
        ));
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn regenerate_of_a_normal_turn_asks_the_question_again() {
        let (stub, client, vault, tx, mut rx) = setup(false).await;
        let mut thread = Thread::default();
        let id = thread.ask("why?".into());
        assert!(thread.complete(id, "a".into(), vec![], None));
        assert!(regenerate(
            &mut thread,
            Some(&client),
            Some(&vault),
            id,
            &tx
        ));
        assert!(matches!(thread.turns()[0].status, TurnStatus::Thinking));
        let Some(AppMessage::Ask(AskData::AnswerReady { .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        let calls = stub.calls.lock().unwrap();
        assert_eq!(calls[0].0, "why?");
        assert!(calls[0].1.is_none());
    }

    #[tokio::test]
    async fn regenerate_of_an_ingest_follow_up_reads_the_note_again() {
        let (stub, client, vault, tx, mut rx) = setup(true).await;
        let saved = VaultPath::note_path_from("sources/page");
        vault.create_note(&saved, "Bees sting.").await.unwrap();
        let mut thread = Thread::default();
        assert!(submit_ingest(
            &mut thread,
            Some(&client),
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
            Some(&client),
            Some(&vault),
            turn_id,
            &tx
        ));
        let Some(AppMessage::Ask(AskData::AnswerReady { .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        let calls = stub.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].1.as_ref().unwrap().text, "Bees sting.");
    }

    #[tokio::test]
    async fn regenerate_of_an_ingest_without_a_vault_is_refused() {
        let (_stub, client, vault, tx, _rx) = setup(true).await;
        let mut thread = Thread::default();
        let path = VaultPath::note_path_from("sources/page");
        assert!(submit_ingest(
            &mut thread,
            Some(&client),
            Some(&vault),
            path,
            true,
            false,
            &tx
        ));
        let id = thread.turns()[0].id;
        assert!(thread.complete(id, "a".into(), vec![], None));
        assert!(!regenerate(&mut thread, Some(&client), None, id, &tx));
        assert!(matches!(thread.turns()[0].status, TurnStatus::Done));
        assert!(!regenerate(&mut thread, None, Some(&vault), id, &tx));
    }
}
