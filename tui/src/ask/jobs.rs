//! The Ask workspace's server job, toolkit-free: one question (with its
//! conversation history) in, one [`AskData::AnswerReady`] out. The TUI's
//! `ThreadPanel` spawns it for a new turn and for a regenerate; a GUI calls the
//! same function on its own runtime.

use std::sync::Arc;

use kimun_core::{NoteVault, SaveSourceRequest};

use crate::clip::{ClipDestination, ClipResult, FetchPolicy, clip_for_app};

use crate::logic::message::{AppMessage, AppTx, AskData};
use crate::server_client::{IngestSource, LintReport, RagClient};

use super::actions::{ActionGroup, ClientStep, ItemAction, ItemDone};
use super::ingest::{heading_or, read_source, retrieval_question};
use super::lint::{self, LINT_LIMIT, LINT_QUESTION, LintError};
use super::role::note_role;
use super::vault_context::BuiltContext;
use super::{AskSource, ContextSlot};

/// Ask the server `question` with `history` and map the reply: the answer text
/// plus its freshly retrieved sources, each normalised through
/// [`AskSource::from_chunk`] (so a `0` wire ordinal becomes the 1-based
/// position). The request carries the vault context when there is one. With
/// a context, each source gets the role of its note from the declaration. A
/// failure is the error's display text. `allow_actions` says whether the
/// server may propose note actions. `lint` is the capped check report of a
/// lint run. The proposals of the reply become the
/// action group of the turn, `None` when there is none.
pub async fn answer(
    client: &RagClient,
    question: &str,
    history: &[(String, String)],
    context: Option<&BuiltContext>,
    allow_actions: bool,
    lint: Option<&LintReport>,
    ingest: Option<&IngestSource>,
) -> Result<(String, Vec<AskSource>, Option<ActionGroup>), String> {
    client
        .ask_with_context(
            question,
            history,
            None,
            context.map(|c| &c.context),
            allow_actions,
            lint,
            ingest,
        )
        .await
        .map(|a| {
            // Normalize the wire ordinal ONCE here (position → 1-based
            // fallback for an older server); downstream sees real ordinals.
            let sources = a
                .sources
                .into_iter()
                .enumerate()
                .map(|(i, c)| {
                    let mut source = AskSource::from_chunk(i, c);
                    source.role = context.and_then(|c| note_role(&c.declaration, &source.path));
                    source
                })
                .collect();
            let actions = ActionGroup::from_proposals(a.proposals, a.proposals_dropped);
            (a.answer, sources, actions)
        })
        .map_err(|e| e.to_string())
}

/// How a run relates to the wiki lint report.
///
/// - `Off`: a normal question.
/// - `Typed`: the user typed the word `lint`. In a wiki vault the job runs
///   the check and sends the report. In any other vault it is a normal
///   question with the typed text.
/// - `Command`: the user chose the lint command. The job runs the check, and
///   a vault without a wiki fails the turn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LintMode {
    Off,
    Typed,
    Command,
}

/// Everything one ask job needs, so the call sites name each value.
pub struct AskJob {
    pub client: Arc<RagClient>,
    pub vault: Option<Arc<NoteVault>>,
    pub slot: Arc<ContextSlot>,
    pub question: String,
    pub history: Vec<(String, String)>,
    pub turn_id: u64,
    pub allow_actions: bool,
    pub lint: LintMode,
    /// The note to ingest, for an ingest turn.
    pub ingest: Option<IngestSource>,
    pub tx: AppTx,
}

/// The ask job for turn `turn_id`: [`answer`], then deliver
/// `AppMessage::Ask(AskData::AnswerReady { turn_id, result })` on `tx`. Both a
/// new turn and a regenerate run it — both re-retrieve, so both take the fresh
/// sources from the response. Spawn it (`tokio::spawn(ask(..))`); a closed
/// channel drops the result.
///
/// The job reads the vault context from `slot`, the slot of the thread. The
/// first job of a thread builds it from `vault`. Without a vault the question
/// goes without a context. `allow_actions` is the frontend's choice: whether
/// the server may propose note actions.
pub async fn ask(job: AskJob) {
    let AskJob {
        client,
        vault,
        slot,
        question,
        history,
        turn_id,
        allow_actions,
        lint,
        ingest,
        tx,
    } = job;
    // A lint run sends the fixed question with the report. The turn keeps the
    // question the user sees, and so does the history.
    let (report, review) = match lint_report(lint, vault.as_deref()).await {
        Ok(Some(run)) => (Some(run.report), run.review),
        Ok(None) => (None, Vec::new()),
        Err(e) => {
            let _ = tx.send(AppMessage::Ask(AskData::AnswerReady {
                turn_id,
                result: Err(e.to_string()),
                actions: None,
                review: Vec::new(),
            }));
            return;
        }
    };
    let question = if report.is_some() {
        LINT_QUESTION.to_string()
    } else {
        question
    };
    let context = match &vault {
        Some(vault) => slot.get_or_build(vault).await,
        None => None,
    };
    let (result, actions) = match answer(
        &client,
        &question,
        &history,
        context.as_deref(),
        allow_actions,
        report.as_ref(),
        ingest.as_ref(),
    )
    .await
    {
        Ok((text, sources, actions)) => (Ok((text, sources)), actions),
        Err(e) => (Err(e), None),
    };
    let _ = tx.send(AppMessage::Ask(AskData::AnswerReady {
        turn_id,
        result,
        actions,
        review,
    }));
}

/// The ask job of an ingest follow-up turn. It reads the note at `path` from
/// disk, so a regenerate sees what the note holds now. The server gets the
/// source and a retrieval question made from it. A note that cannot be read
/// fails the turn.
pub async fn ask_ingest(job: AskJob, path: kimun_core::nfs::VaultPath) {
    let Some(vault) = job.vault.clone() else {
        let _ = job.tx.send(AppMessage::Ask(AskData::AnswerReady {
            turn_id: job.turn_id,
            result: Err("There is no vault to read the source from.".to_string()),
            actions: None,
            review: Vec::new(),
        }));
        return;
    };
    match read_source(&vault, &path).await {
        Ok(source) => {
            ask(AskJob {
                question: retrieval_question(&source),
                ingest: Some(source),
                allow_actions: true,
                lint: LintMode::Off,
                ..job
            })
            .await
        }
        Err(e) => {
            let _ = job.tx.send(AppMessage::Ask(AskData::AnswerReady {
                turn_id: job.turn_id,
                result: Err(e),
                actions: None,
                review: Vec::new(),
            }));
        }
    }
}

/// The report a run of `mode` sends. `Ok(None)` means a normal question.
async fn lint_report(
    mode: LintMode,
    vault: Option<&NoteVault>,
) -> Result<Option<lint::LintRun>, LintError> {
    match (mode, vault) {
        (LintMode::Off, _) => Ok(None),
        (LintMode::Command, None) => Err(LintError::NoWiki),
        (LintMode::Typed, None) => Ok(None),
        (LintMode::Typed, Some(vault)) => {
            // A vault without a declaration is not a wiki: the word is a
            // normal question. A broken declaration fails in the check.
            if matches!(vault.wiki_declaration().await, Ok(None)) {
                return Ok(None);
            }
            lint::build_report(vault, LINT_LIMIT).await.map(Some)
        }
        (LintMode::Command, Some(vault)) => lint::build_report(vault, LINT_LIMIT).await.map(Some),
    }
}

/// Run the ticked items of turn `turn_id` in order and stop at the first
/// failure. Delivers one `AskData::ActionsDone` with a result for each item that
/// ran; the items after a failure are absent. A vault action goes through
/// `NoteVault::apply_action`, which forces a backup and source protection. A
/// client step goes through the clip module or core's `save_source`.
pub async fn run_actions(
    vault: Arc<NoteVault>,
    turn_id: u64,
    items: Vec<(usize, ItemAction)>,
    tx: AppTx,
) {
    run_actions_with(vault, turn_id, items, tx, &FetchPolicy::strict()).await;
}

async fn run_actions_with(
    vault: Arc<NoteVault>,
    turn_id: u64,
    items: Vec<(usize, ItemAction)>,
    tx: AppTx,
    policy: &FetchPolicy,
) {
    let mut results = Vec::with_capacity(items.len());
    for (index, action) in items {
        let result = run_item(&vault, &action, policy).await;
        let failed = result.is_err();
        results.push((index, result));
        if failed {
            break;
        }
    }
    let _ = tx.send(AppMessage::Ask(AskData::ActionsDone { turn_id, results }));
}

async fn run_item(
    vault: &NoteVault,
    action: &ItemAction,
    policy: &FetchPolicy,
) -> Result<ItemDone, String> {
    match action {
        ItemAction::Vault(a) => vault
            .apply_action(a)
            .await
            .map(|_| ItemDone::default())
            .map_err(|e| e.to_string()),
        ItemAction::Client(ClientStep::ClipSource { url }) => {
            clip(vault, url, policy, &ClipDestination::Source).await
        }
        ItemAction::Client(ClientStep::ClipNote { url, folder }) => {
            let dest = ClipDestination::Note {
                folder: folder.clone(),
            };
            clip(vault, url, policy, &dest).await
        }
        ItemAction::Client(ClientStep::CopyToSources { from }) => {
            // `save_source` stores the note's own path as `source_url`. A
            // second `ingest` of the same note finds that source and writes
            // nothing, like a second clip of the same page.
            let url = from.to_string();
            if let Some(path) = vault
                .note_by_source_url(&url)
                .await
                .map_err(|e| e.to_string())?
            {
                return Ok(ItemDone {
                    saved: Some(path),
                    already: true,
                });
            }
            let text = vault.get_note_text(from).await.map_err(|e| e.to_string())?;
            let saved = vault
                .save_source(&SaveSourceRequest {
                    url,
                    title: Some(heading_or(&text, from.get_clean_name())),
                    content_type: "text/markdown".into(),
                    markdown: text,
                })
                .await
                .map_err(|e| e.to_string())?;
            Ok(ItemDone {
                saved: Some(saved),
                already: false,
            })
        }
    }
}

async fn clip(
    vault: &NoteVault,
    url: &str,
    policy: &FetchPolicy,
    destination: &ClipDestination,
) -> Result<ItemDone, String> {
    match clip_for_app(vault, url, policy, destination).await {
        Ok(ClipResult::Saved(o)) => Ok(ItemDone {
            saved: Some(o.path),
            already: false,
        }),
        Ok(ClipResult::AlreadyClipped(path)) => Ok(ItemDone {
            saved: Some(path),
            already: true,
        }),
        Err(e) => Err(e.to_string()),
    }
}

/// Start [`run_actions`] on the tokio runtime. The screen calls it with the items
/// from `ActionGroup::begin`.
pub fn spawn_run_actions(
    vault: Arc<NoteVault>,
    turn_id: u64,
    items: Vec<(usize, ItemAction)>,
    tx: AppTx,
) {
    tokio::spawn(run_actions(vault, turn_id, items, tx));
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::ask::vault_context::CHECK_LIMIT;
    use crate::ask::{ContextSlot, NoteRole, Thread};
    use crate::server_client::{
        AnswerResult, ChunkResult, ContextSize, LintReport, QueryTransport, RagError, VaultContext,
    };
    use crate::test_support::temp_vault;
    use kimun_core::nfs::VaultPath;
    use kimun_core::{NoteVault, VaultAction, WikiInitOptions};

    fn chunk(name: &str, ordinal: usize) -> ChunkResult {
        ChunkResult {
            path: kimun_core::nfs::VaultPath::note_path_from(name).to_string(),
            title: "Heading".to_string(),
            date: None,
            content: "text".to_string(),
            hash: String::new(),
            similarity_score: 0.5,
            ordinal,
        }
    }

    type Asked = Vec<(String, Vec<(String, String)>)>;

    /// Answers every question with `reply` (or fails with `error`), recording
    /// what was asked.
    struct Stub {
        reply: Option<(String, Vec<ChunkResult>)>,
        asked: Mutex<Asked>,
    }

    #[async_trait]
    impl QueryTransport for Stub {
        async fn search(
            &self,
            _query: &str,
            _context_size: Option<ContextSize>,
        ) -> Result<Vec<ChunkResult>, RagError> {
            Ok(Vec::new())
        }
        async fn ask(
            &self,
            query: &str,
            history: &[(String, String)],
            _context_size: Option<ContextSize>,
        ) -> Result<AnswerResult, RagError> {
            self.asked
                .lock()
                .unwrap()
                .push((query.to_string(), history.to_vec()));
            match &self.reply {
                Some((answer, sources)) => Ok(AnswerResult {
                    answer: answer.clone(),
                    sources: sources.clone(),
                    trail: vec![],
                    proposals: vec![],
                    proposals_dropped: 0,
                }),
                None => Err(RagError::Protocol("answer job failed".into())),
            }
        }
    }

    fn client(stub: Arc<Stub>) -> Arc<RagClient> {
        Arc::new(RagClient::with_transport(stub))
    }

    /// Records the `allow_actions` argument of each call.
    struct FlagStub {
        flags: Mutex<Vec<bool>>,
    }

    #[async_trait]
    impl QueryTransport for FlagStub {
        async fn search(
            &self,
            _query: &str,
            _context_size: Option<ContextSize>,
        ) -> Result<Vec<ChunkResult>, RagError> {
            Ok(Vec::new())
        }
        async fn ask(
            &self,
            _query: &str,
            _history: &[(String, String)],
            _context_size: Option<ContextSize>,
        ) -> Result<AnswerResult, RagError> {
            panic!("the job must call ask_with_context");
        }
        async fn ask_with_context(
            &self,
            _query: &str,
            _history: &[(String, String)],
            _context_size: Option<ContextSize>,
            _context: Option<&VaultContext>,
            allow_actions: bool,
            _lint: Option<&LintReport>,
            _ingest: Option<&IngestSource>,
        ) -> Result<AnswerResult, RagError> {
            self.flags.lock().unwrap().push(allow_actions);
            Ok(AnswerResult {
                answer: "ok".into(),
                sources: vec![],
                trail: vec![],
                proposals: vec![],
                proposals_dropped: 0,
            })
        }
    }

    #[tokio::test]
    async fn the_job_hands_the_allow_actions_flag_to_the_client() {
        for flag in [true, false] {
            let stub = Arc::new(FlagStub {
                flags: Mutex::new(Vec::new()),
            });
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let client = Arc::new(RagClient::with_transport(stub.clone()));
            ask(AskJob {
                client,
                vault: None,
                slot: Arc::default(),
                question: "q".into(),
                history: vec![],
                turn_id: 1,
                allow_actions: flag,
                lint: LintMode::Off,
                ingest: None,
                tx,
            })
            .await;
            assert!(rx.recv().await.is_some());
            assert_eq!(*stub.flags.lock().unwrap(), vec![flag]);
        }
    }

    #[tokio::test]
    async fn an_answer_lands_with_normalised_ordinals_and_its_turn_id() {
        let stub = Arc::new(Stub {
            // The first source omits its ordinal (an older server), the second
            // carries one: 0 becomes the 1-based position, 7 stays.
            reply: Some(("see [1] and [7]".into(), vec![chunk("a", 0), chunk("b", 7)])),
            asked: Mutex::new(Vec::new()),
        });
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let history = vec![("q0".to_string(), "a0".to_string())];
        ask(AskJob {
            client: client(stub.clone()),
            vault: None,
            slot: Arc::default(),
            question: "why?".into(),
            history: history.clone(),
            turn_id: 42,
            allow_actions: true,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;

        let Some(AppMessage::Ask(AskData::AnswerReady {
            turn_id, result, ..
        })) = rx.recv().await
        else {
            panic!("expected AnswerReady");
        };
        assert_eq!(turn_id, 42);
        let (answer, sources) = result.expect("ok");
        assert_eq!(answer, "see [1] and [7]");
        let ordinals: Vec<usize> = sources.iter().map(|s| s.ordinal).collect();
        assert_eq!(ordinals, vec![1, 7]);
        assert_eq!(sources[0].path.get_clean_name(), "a");
        assert_eq!(
            stub.asked.lock().unwrap().as_slice(),
            &[("why?".to_string(), history)]
        );
    }

    #[tokio::test]
    async fn a_failure_lands_as_its_message() {
        let stub = Arc::new(Stub {
            reply: None,
            asked: Mutex::new(Vec::new()),
        });
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        ask(AskJob {
            client: client(stub),
            vault: None,
            slot: Arc::default(),
            question: "why?".into(),
            history: Vec::new(),
            turn_id: 3,
            allow_actions: true,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;

        let Some(AppMessage::Ask(AskData::AnswerReady {
            turn_id, result, ..
        })) = rx.recv().await
        else {
            panic!("expected AnswerReady");
        };
        assert_eq!(turn_id, 3);
        assert_eq!(result.unwrap_err(), "answer job failed");
    }
    /// Answers every question and records the vault context it carried.
    #[derive(Default)]
    struct ContextStub {
        contexts: Mutex<Vec<Option<VaultContext>>>,
    }

    #[async_trait]
    impl QueryTransport for ContextStub {
        async fn search(
            &self,
            _query: &str,
            _context_size: Option<ContextSize>,
        ) -> Result<Vec<ChunkResult>, RagError> {
            Ok(Vec::new())
        }
        async fn ask(
            &self,
            _query: &str,
            _history: &[(String, String)],
            _context_size: Option<ContextSize>,
        ) -> Result<AnswerResult, RagError> {
            panic!("the job must call ask_with_context");
        }
        async fn ask_with_context(
            &self,
            _query: &str,
            _history: &[(String, String)],
            _context_size: Option<ContextSize>,
            context: Option<&VaultContext>,
            _allow_actions: bool,
            _lint: Option<&LintReport>,
            _ingest: Option<&IngestSource>,
        ) -> Result<AnswerResult, RagError> {
            self.contexts.lock().unwrap().push(context.cloned());
            Ok(AnswerResult {
                answer: "ok".into(),
                sources: vec![],
                trail: vec![],
                proposals: vec![],
                proposals_dropped: 0,
            })
        }
    }

    async fn wiki_vault() -> Arc<NoteVault> {
        let vault = temp_vault("ask_jobs").await;
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        vault
    }

    async fn write_schema(vault: &NoteVault, text: &str) {
        vault
            .save_note(&VaultPath::new("/wiki/schema.md"), text)
            .await
            .unwrap();
    }

    /// Run one ask job on `vault` with `slot` and wait for its answer.
    async fn ask_once(stub: &Arc<ContextStub>, vault: &Arc<NoteVault>, slot: Arc<ContextSlot>) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let client = Arc::new(RagClient::with_transport(stub.clone()));
        ask(AskJob {
            client,
            vault: Some(vault.clone()),
            slot,
            question: "why?".into(),
            history: Vec::new(),
            turn_id: 1,
            allow_actions: true,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;
        assert!(matches!(
            rx.recv().await,
            Some(AppMessage::Ask(AskData::AnswerReady { .. }))
        ));
    }

    fn schemas(stub: &ContextStub) -> Vec<Option<String>> {
        stub.contexts
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.as_ref().and_then(|c| c.schema.clone()))
            .collect()
    }

    #[tokio::test]
    async fn the_first_question_builds_and_sends_the_context() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Pages are short.").await;
        let stub = Arc::new(ContextStub::default());
        let thread = Thread::default();
        ask_once(&stub, &vault, thread.context_slot()).await;
        let contexts = stub.contexts.lock().unwrap();
        let context = contexts[0].as_ref().expect("a wiki sends its context");
        assert_eq!(context.declaration.wiki, "/wiki");
        assert_eq!(context.schema.as_deref(), Some("Pages are short."));
    }

    #[tokio::test]
    async fn a_second_question_reuses_the_stored_context() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Old text.").await;
        let stub = Arc::new(ContextStub::default());
        let thread = Thread::default();
        ask_once(&stub, &vault, thread.context_slot()).await;
        write_schema(&vault, "New text.").await;
        ask_once(&stub, &vault, thread.context_slot()).await;
        let old = Some("Old text.".to_string());
        assert_eq!(schemas(&stub), vec![old.clone(), old]);
    }

    #[tokio::test]
    async fn regenerate_reuses_the_stored_context() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Old text.").await;
        let stub = Arc::new(ContextStub::default());
        let mut thread = Thread::default();
        let id = thread.ask("why?".into());
        ask_once(&stub, &vault, thread.context_slot()).await;
        thread.complete(id, "ok".into(), vec![], None);
        write_schema(&vault, "New text.").await;
        assert!(thread.regenerate(id).is_some());
        ask_once(&stub, &vault, thread.context_slot()).await;
        let old = Some("Old text.".to_string());
        assert_eq!(schemas(&stub), vec![old.clone(), old]);
    }

    #[tokio::test]
    async fn clearing_the_thread_builds_a_new_context() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Old text.").await;
        let stub = Arc::new(ContextStub::default());
        let mut thread = Thread::default();
        ask_once(&stub, &vault, thread.context_slot()).await;
        write_schema(&vault, "New text.").await;
        thread.clear();
        ask_once(&stub, &vault, thread.context_slot()).await;
        assert_eq!(
            schemas(&stub),
            vec![Some("Old text.".to_string()), Some("New text.".to_string())]
        );
    }

    #[tokio::test]
    async fn a_plain_vault_sends_no_context() {
        let vault = temp_vault("ask_jobs").await;
        let stub = Arc::new(ContextStub::default());
        let thread = Thread::default();
        ask_once(&stub, &vault, thread.context_slot()).await;
        // The stored `None` holds for the thread, even after the vault
        // becomes a wiki.
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        ask_once(&stub, &vault, thread.context_slot()).await;
        assert_eq!(*stub.contexts.lock().unwrap(), vec![None, None]);
    }

    #[tokio::test]
    async fn two_questions_at_once_build_one_context() {
        let vault = wiki_vault().await;
        let slot = Thread::default().context_slot();
        let (a, b) = tokio::join!(slot.get_or_build(&vault), slot.get_or_build(&vault));
        let (a, b) = (a.expect("built"), b.expect("built"));
        assert!(Arc::ptr_eq(&a, &b), "one build serves both questions");
    }

    /// A reply with a wiki page, a source, a journal entry and another note.
    fn mixed_reply() -> Arc<Stub> {
        Arc::new(Stub {
            reply: Some((
                "ok".into(),
                vec![
                    chunk("/wiki/bees", 1),
                    chunk("/sources/article", 2),
                    chunk("/journal/2026-11-28", 3),
                    chunk("/inbox/idea", 4),
                ],
            )),
            asked: Mutex::new(Vec::new()),
        })
    }

    fn roles(sources: &[AskSource]) -> Vec<Option<NoteRole>> {
        sources.iter().map(|s| s.role).collect()
    }

    #[tokio::test]
    async fn answer_marks_the_roles_of_the_sources() {
        let vault = wiki_vault().await;
        let context = crate::ask::vault_context::build(&vault, CHECK_LIMIT)
            .await
            .expect("a wiki has a context");
        let (_, sources, _) = answer(
            &client(mixed_reply()),
            "why?",
            &[],
            Some(&context),
            true,
            None,
            None,
        )
        .await
        .expect("ok");
        assert_eq!(
            roles(&sources),
            vec![Some(NoteRole::WikiPage), Some(NoteRole::Source), None, None]
        );
    }

    #[tokio::test]
    async fn a_plain_vault_marks_nothing() {
        let (_, sources, _) = answer(&client(mixed_reply()), "why?", &[], None, true, None, None)
            .await
            .expect("ok");
        assert_eq!(roles(&sources), vec![None, None, None, None]);
    }

    #[tokio::test]
    async fn without_a_vault_no_context_is_sent() {
        let stub = Arc::new(ContextStub::default());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let client = Arc::new(RagClient::with_transport(stub.clone()));
        ask(AskJob {
            client,
            vault: None,
            slot: Arc::default(),
            question: "why?".into(),
            history: Vec::new(),
            turn_id: 1,
            allow_actions: true,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;
        assert!(rx.recv().await.is_some());
        assert_eq!(*stub.contexts.lock().unwrap(), vec![None]);
    }

    /// A vault in a temp dir that the test keeps, with backups off so a backup
    /// can only come from `apply_action`.
    async fn dir_vault() -> (tempfile::TempDir, Arc<NoteVault>) {
        let dir = tempfile::TempDir::new().unwrap();
        let vault = NoteVault::new(
            kimun_core::VaultConfig::new(crate::test_support::sys(dir.path())).with_backup(false),
        )
        .await
        .unwrap();
        vault.validate_and_init().await.unwrap();
        (dir, Arc::new(vault))
    }

    fn np(s: &str) -> VaultPath {
        VaultPath::note_path_from(s)
    }

    async fn done(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>,
    ) -> (u64, Vec<(usize, Result<ItemDone, String>)>) {
        let Some(AppMessage::Ask(AskData::ActionsDone { turn_id, results })) = rx.recv().await
        else {
            panic!("expected ActionsDone");
        };
        (turn_id, results)
    }

    #[tokio::test]
    async fn run_actions_runs_in_order_and_stops_at_the_first_failure() {
        let (_dir, vault) = dir_vault().await;
        vault.create_note(&np("taken"), "x").await.unwrap();
        let items = vec![
            (
                0,
                ItemAction::Vault(VaultAction::CreateNote {
                    path: np("a"),
                    text: "one".into(),
                }),
            ),
            (
                2,
                ItemAction::Vault(VaultAction::AppendNote {
                    path: np("a"),
                    text: "two".into(),
                }),
            ),
            (
                3,
                ItemAction::Vault(VaultAction::RenameNote {
                    from: np("a"),
                    to: np("taken"),
                }),
            ),
            (
                5,
                ItemAction::Vault(VaultAction::CreateNote {
                    path: np("never"),
                    text: "no".into(),
                }),
            ),
        ];
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        run_actions(vault.clone(), 7, items, tx).await;
        let (turn_id, results) = done(&mut rx).await;
        assert_eq!(turn_id, 7);
        let idx: Vec<usize> = results.iter().map(|(i, _)| *i).collect();
        assert_eq!(idx, vec![0, 2, 3]);
        assert!(results[0].1.is_ok() && results[1].1.is_ok());
        assert!(results[2].1.is_err());
        assert!(vault.get_note_text(&np("a")).await.unwrap().contains("two"));
        assert!(!vault.exists(&np("never")).await);
        assert!(rx.try_recv().is_err(), "exactly one message");
    }

    #[tokio::test]
    async fn run_actions_makes_a_backup_for_an_append() {
        let (dir, vault) = dir_vault().await;
        vault.create_note(&np("n"), "one\n").await.unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let items = vec![(
            0,
            ItemAction::Vault(VaultAction::AppendNote {
                path: np("n"),
                text: "two".into(),
            }),
        )];
        run_actions(vault, 1, items, tx).await;
        let (_, results) = done(&mut rx).await;
        assert!(results[0].1.is_ok());
        let mut count = 0;
        let mut stack = vec![dir.path().join(".kimun").join("backups")];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    stack.push(e.path());
                } else {
                    count += 1;
                }
            }
        }
        assert!(count >= 1, "an append leaves a backup");
    }

    use crate::clip::test_server::{ok_page, serve};

    fn page() -> String {
        let para = "This is a long paragraph about the topic, with enough words to look like \
                    real content, and a few commas, here and there. ";
        format!(
            "<html><head><title>My Post</title></head><body><article><h1>Big Heading</h1>\
             <p>{p}</p><p>{p}</p></article></body></html>",
            p = para.repeat(3)
        )
    }

    async fn wiki_dir_vault() -> (tempfile::TempDir, Arc<NoteVault>) {
        let (dir, vault) = dir_vault().await;
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        (dir, vault)
    }

    async fn run_one(vault: &Arc<NoteVault>, step: ClientStep) -> Result<ItemDone, String> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let items = vec![(0, ItemAction::Client(step))];
        run_actions_with(vault.clone(), 1, items, tx, &FetchPolicy::for_tests()).await;
        let (_, mut results) = done(&mut rx).await;
        results.remove(0).1
    }

    #[tokio::test]
    async fn run_actions_saves_a_clip_as_a_source_and_returns_the_path() {
        let (_dir, vault) = wiki_dir_vault().await;
        let server = serve(false, |_| vec![ok_page(&page())]);
        let url = format!("{}/post", server.base);
        let d = run_one(&vault, ClientStep::ClipSource { url: url.clone() })
            .await
            .unwrap();
        assert!(!d.already);
        let path = d.saved.unwrap();
        assert!(path.to_bare_string().starts_with("/sources/"), "{path:?}");
        let text = vault.get_note_text(&path).await.unwrap();
        assert!(text.contains(&format!("source_url: {url}")), "{text}");
    }

    #[tokio::test]
    async fn an_already_clipped_url_returns_the_existing_path_and_the_flag() {
        let (_dir, vault) = wiki_dir_vault().await;
        let server = serve(false, |_| vec![ok_page(&page())]);
        let url = format!("{}/post", server.base);
        let first = run_one(&vault, ClientStep::ClipSource { url: url.clone() })
            .await
            .unwrap();
        let second = run_one(&vault, ClientStep::ClipSource { url })
            .await
            .unwrap();
        assert!(second.already);
        assert_eq!(second.saved, first.saved);
        assert_eq!(server.accepted(), 1);
    }

    #[tokio::test]
    async fn a_failed_clip_returns_the_plain_reason_and_stops_the_group() {
        let (_dir, vault) = wiki_dir_vault().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let items = vec![
            (
                0,
                ItemAction::Client(ClientStep::ClipSource {
                    url: "not a url".into(),
                }),
            ),
            (
                1,
                ItemAction::Vault(VaultAction::CreateNote {
                    path: np("never"),
                    text: "no".into(),
                }),
            ),
        ];
        run_actions_with(vault.clone(), 1, items, tx, &FetchPolicy::for_tests()).await;
        let (_, results) = done(&mut rx).await;
        assert_eq!(results.len(), 1);
        let reason = results[0].1.clone().unwrap_err();
        assert!(
            !reason.is_empty() && !reason.contains("ClipFailure"),
            "{reason}"
        );
        assert!(!vault.exists(&np("never")).await);
        // The strict policy refuses a local address, with a plain reason.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let items = vec![(
            0,
            ItemAction::Client(ClientStep::ClipSource {
                url: "https://127.0.0.1/x".into(),
            }),
        )];
        run_actions(vault, 2, items, tx).await;
        assert_eq!(
            done(&mut rx).await.1[0].1,
            Err(crate::clip::ClipError::PrivateAddress("127.0.0.1".into()).to_string()),
            "the strict policy refuses the private address"
        );
    }

    #[tokio::test]
    async fn copy_to_sources_saves_a_stamped_source_from_a_note() {
        let (_dir, vault) = wiki_dir_vault().await;
        let from = np("notes/idea");
        vault
            .create_note(&from, "# My Idea\n\nbody text")
            .await
            .unwrap();
        let d = run_one(&vault, ClientStep::CopyToSources { from: from.clone() })
            .await
            .unwrap();
        let path = d.saved.unwrap();
        assert!(path.to_bare_string().starts_with("/sources/"), "{path:?}");
        let text = vault.get_note_text(&path).await.unwrap();
        assert!(text.contains(&format!("source_url: {from}")), "{text}");
        assert!(text.contains("content_hash"), "{text}");
        assert!(text.contains("body text"), "{text}");
        // The original stays.
        assert!(vault.exists(&from).await);
    }

    /// A second `ingest` of the same note (the way to continue) finds the
    /// source the first copy saved and writes nothing.
    #[tokio::test]
    async fn copying_the_same_note_twice_keeps_one_source() {
        let (_dir, vault) = wiki_dir_vault().await;
        let from = np("notes/idea");
        vault
            .create_note(&from, "# My Idea\n\nbody text")
            .await
            .unwrap();
        let first = run_one(&vault, ClientStep::CopyToSources { from: from.clone() })
            .await
            .unwrap();
        assert!(!first.already);
        let second = run_one(&vault, ClientStep::CopyToSources { from: from.clone() })
            .await
            .unwrap();
        assert!(second.already, "the second copy finds the first");
        assert_eq!(second.saved, first.saved);
        let sources = vault
            .get_notes(&VaultPath::new("sources"), false)
            .await
            .unwrap();
        assert_eq!(sources.len(), 1, "{sources:?}");
    }

    #[tokio::test]
    async fn a_clip_note_goes_to_the_given_folder() {
        let (_dir, vault) = wiki_dir_vault().await;
        let server = serve(false, |_| vec![ok_page(&page())]);
        let url = format!("{}/post", server.base);
        let step = ClientStep::ClipNote {
            url,
            folder: VaultPath::new("/projects"),
        };
        let path = run_one(&vault, step).await.unwrap().saved.unwrap();
        assert!(path.to_bare_string().starts_with("/projects/"), "{path:?}");
    }

    /// Answers with one create proposal and two dropped by the server.
    struct WithProposal;

    #[async_trait]
    impl QueryTransport for WithProposal {
        async fn search(
            &self,
            _: &str,
            _: Option<ContextSize>,
        ) -> Result<Vec<ChunkResult>, RagError> {
            Ok(Vec::new())
        }
        async fn ask(
            &self,
            _: &str,
            _: &[(String, String)],
            _: Option<ContextSize>,
        ) -> Result<AnswerResult, RagError> {
            Ok(AnswerResult {
                answer: "ok".into(),
                sources: vec![],
                trail: vec![],
                proposals: vec![crate::server_client::ProposedAction::CreateNote {
                    path: "idea".into(),
                    text: "t".into(),
                }],
                proposals_dropped: 2,
            })
        }
    }

    #[tokio::test]
    async fn an_answer_with_proposals_carries_its_group() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let client = Arc::new(RagClient::with_transport(Arc::new(WithProposal)));
        ask(AskJob {
            client,
            vault: None,
            slot: Arc::default(),
            question: "q".into(),
            history: vec![],
            turn_id: 9,
            allow_actions: true,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;
        let Some(AppMessage::Ask(AskData::AnswerReady { actions, .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        let group = actions.expect("a group");
        assert_eq!(group.items.len(), 1);
        assert_eq!(group.dropped, 2);
    }

    type LintCall = (String, Vec<(String, String)>, Option<LintReport>);

    /// Records the query and the report of each call.
    #[derive(Default)]
    struct LintStub {
        calls: Mutex<Vec<LintCall>>,
    }

    #[async_trait]
    impl QueryTransport for LintStub {
        async fn search(
            &self,
            _query: &str,
            _context_size: Option<ContextSize>,
        ) -> Result<Vec<ChunkResult>, RagError> {
            Ok(Vec::new())
        }
        async fn ask(
            &self,
            _query: &str,
            _history: &[(String, String)],
            _context_size: Option<ContextSize>,
        ) -> Result<AnswerResult, RagError> {
            panic!("the job must call ask_with_context");
        }
        async fn ask_with_context(
            &self,
            query: &str,
            history: &[(String, String)],
            _context_size: Option<ContextSize>,
            _context: Option<&VaultContext>,
            _allow_actions: bool,
            lint: Option<&LintReport>,
            _ingest: Option<&IngestSource>,
        ) -> Result<AnswerResult, RagError> {
            self.calls
                .lock()
                .unwrap()
                .push((query.to_string(), history.to_vec(), lint.cloned()));
            Ok(AnswerResult {
                answer: "ok".into(),
                sources: vec![],
                trail: vec![],
                proposals: vec![],
                proposals_dropped: 0,
            })
        }
    }

    /// Run a lint job and return the result of the turn.
    async fn lint_run(
        stub: &Arc<LintStub>,
        vault: &Arc<NoteVault>,
        question: &str,
        lint: LintMode,
    ) -> Result<(String, Vec<AskSource>), String> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        ask(AskJob {
            client: Arc::new(RagClient::with_transport(stub.clone())),
            vault: Some(vault.clone()),
            slot: Arc::default(),
            question: question.into(),
            history: vec![("old q".into(), "old a".into())],
            turn_id: 1,
            allow_actions: true,
            lint,
            ingest: None,
            tx,
        })
        .await;
        match rx.recv().await {
            Some(AppMessage::Ask(AskData::AnswerReady { result, .. })) => result,
            _ => panic!("expected AnswerReady"),
        }
    }

    #[tokio::test]
    async fn a_command_lint_turn_sends_the_fixed_question_and_the_report() {
        let vault = wiki_vault().await;
        vault
            .save_note(&VaultPath::new("/wiki/lonely.md"), "Nobody links here.")
            .await
            .unwrap();
        let stub = Arc::new(LintStub::default());
        lint_run(&stub, &vault, "Lint wiki", LintMode::Command)
            .await
            .unwrap();
        let calls = stub.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, LINT_QUESTION);
        assert_eq!(calls[0].1, vec![("old q".to_string(), "old a".to_string())]);
        let report = calls[0].2.as_ref().expect("a report");
        assert!(report.findings.iter().any(|f| f.path == "/wiki/lonely.md"));
    }

    #[tokio::test]
    async fn a_command_lint_turn_in_a_vault_without_a_wiki_fails_the_turn_and_never_calls_the_server()
     {
        let vault = temp_vault("ask_jobs").await;
        let stub = Arc::new(LintStub::default());
        let err = lint_run(&stub, &vault, "Lint wiki", LintMode::Command)
            .await
            .unwrap_err();
        assert_eq!(err, "This vault has no wiki. Lint needs a wiki.");
        assert!(stub.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_typed_lint_in_a_vault_without_a_wiki_is_a_normal_question() {
        let vault = temp_vault("ask_jobs").await;
        let stub = Arc::new(LintStub::default());
        lint_run(&stub, &vault, "lint", LintMode::Typed)
            .await
            .unwrap();
        let calls = stub.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "lint");
        assert!(calls[0].2.is_none());
    }

    #[tokio::test]
    async fn a_typed_lint_in_a_wiki_vault_sends_the_report() {
        let vault = wiki_vault().await;
        let stub = Arc::new(LintStub::default());
        lint_run(&stub, &vault, "lint", LintMode::Typed)
            .await
            .unwrap();
        let calls = stub.calls.lock().unwrap();
        assert_eq!(calls[0].0, LINT_QUESTION);
        assert!(calls[0].2.is_some());
    }

    #[tokio::test]
    async fn a_timed_out_check_fails_the_turn_with_the_plain_message() {
        // The job uses LINT_LIMIT, so test the seam it calls with a zero limit.
        let vault = wiki_vault().await;
        let err = lint::build_report(&vault, std::time::Duration::ZERO)
            .await
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "The wiki check took longer than 30 seconds, so Kimün stopped it. Try again."
        );
    }

    /// Overwrite the wiki declaration with text that does not parse.
    fn break_declaration(vault: &NoteVault) {
        let file = vault
            .workspace_path()
            .clone()
            .into_path_buf()
            .join(".kimun/wiki.toml");
        std::fs::write(file, "not [valid").unwrap();
    }

    #[tokio::test]
    async fn a_failed_check_fails_the_turn_and_never_calls_the_server() {
        let vault = wiki_vault().await;
        break_declaration(&vault);
        let stub = Arc::new(LintStub::default());
        let e = lint_run(&stub, &vault, "Lint wiki", LintMode::Command)
            .await
            .unwrap_err();
        assert!(e.starts_with("The wiki check failed:"), "{e}");
        assert!(stub.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_typed_lint_with_a_broken_declaration_fails_the_turn() {
        let vault = wiki_vault().await;
        break_declaration(&vault);
        let stub = Arc::new(LintStub::default());
        let e = lint_run(&stub, &vault, "lint", LintMode::Typed)
            .await
            .unwrap_err();
        assert!(e.starts_with("The wiki check failed:"), "{e}");
        assert!(stub.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_empty_report_is_still_sent() {
        let vault = wiki_vault().await;
        let stub = Arc::new(LintStub::default());
        lint_run(&stub, &vault, "Lint wiki", LintMode::Command)
            .await
            .unwrap();
        let calls = stub.calls.lock().unwrap();
        let report = calls[0].2.as_ref().expect("an empty report is a report");
        assert!(report.notes_checked <= 5);
    }
}
