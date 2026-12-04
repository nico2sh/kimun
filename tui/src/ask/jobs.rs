//! The Ask workspace's jobs, toolkit-free. The ask job sends one question
//! (with its conversation history) to the Ask engine, the in-app agent, and
//! delivers one [`AskData::AnswerReady`]. The TUI's
//! `ThreadPanel` spawns it for a new turn and for a regenerate; a GUI calls the
//! same function on its own runtime. The ingest and lint turns use the same
//! path, and the action job runs the ticked items of a turn's proposals.

use std::sync::Arc;

use kimun_core::{NoteVault, SaveSourceRequest, WikiDeclaration};

use crate::clip::{ClipDestination, ClipResult, FetchPolicy, clip_for_app};

use crate::agent::context::{IngestSource, LintReport, VaultContext};
use crate::agent::llm::Usage;
use crate::agent::run::AskInput;
use crate::logic::message::{AppMessage, AppTx, AskData};

use super::actions::{
    ActionGroup, ClientStep, ItemAction, ItemDone, agent_actor, prepare_regroups,
};
use super::agent_input::with_folder_tree;
use super::engine::AskEngine;
use super::ingest::{heading_or, read_source, retrieval_question};
use super::lint::{self, LINT_LIMIT, LINT_QUESTION, LintError};
use super::role::note_role;
use super::{AskSource, ContextSlot, agent_output};

/// What one answer brings to its turn.
#[derive(Debug)]
pub struct Answered {
    pub text: String,
    pub sources: Vec<AskSource>,
    /// The action group of the proposals, `None` when there is none.
    pub actions: Option<ActionGroup>,
    /// The tokens of the turn, when the model reports them.
    pub usage: Option<Usage>,
}

/// Ask `engine` the `question` with `history` and map the reply: the answer
/// text plus its freshly retrieved sources. The request carries the vault
/// context when there is one. With a context, each source gets the role of
/// its note from the declaration. A failure is the error's display text.
/// The model may propose note actions: the GUI and the TUI both show the
/// action cards, so every ask allows them. `lint` is the check report of a
/// lint run. The proposals of the reply become the action group of the
/// turn, `None` when there is none.
///
/// The agent caps the values itself. Its sources carry the `[n]` the model
/// saw, and the agent also gets the folder tree of the vault.
pub async fn answer(
    engine: &AskEngine,
    question: &str,
    history: &[(String, String)],
    context: Option<&VaultContext>,
    lint: Option<&LintReport>,
    ingest: Option<&IngestSource>,
) -> Result<Answered, String> {
    let declaration = context.and_then(wiki_declaration);
    let with_role = |mut source: AskSource| {
        source.role = declaration
            .as_ref()
            .and_then(|d| note_role(d, &source.path));
        source
    };
    match engine {
        AskEngine::Agent { vault, llm, model } => {
            let vault_context = with_folder_tree(context.cloned(), vault).await;
            let input = AskInput {
                question,
                history,
                today: chrono::Local::now().date_naive(),
                model,
                vault_context: vault_context.as_ref(),
                allow_actions: true,
                lint,
                ingest,
                write_cards: None,
            };
            // The views show no steps while a turn thinks, so the trail goes
            // to the log.
            let on_step = |step: &str| log::debug!("Ask step: {step}");
            let outcome = crate::agent::run::run(vault, llm.as_ref(), input, &on_step)
                .await
                .map_err(|e| e.to_string())?;
            let proposals = outcome
                .proposals
                .into_iter()
                .map(agent_output::proposed_action)
                .collect();
            let actions = ActionGroup::from_card_proposals(
                proposals,
                outcome.proposals_dropped,
                agent_actor(model),
            );
            Ok(Answered {
                text: outcome.text,
                sources: outcome
                    .sources
                    .into_iter()
                    .map(|s| with_role(agent_output::ask_source(s)))
                    .collect(),
                actions,
                usage: Some(outcome.usage),
            })
        }
    }
}

/// The wiki declaration of `context`, for the roles of the sources. A
/// context with no wiki facts gives `None`, so no note gets a role.
fn wiki_declaration(context: &VaultContext) -> Option<WikiDeclaration> {
    let d = &context.declaration;
    context.has_wiki().then(|| WikiDeclaration {
        sources: d.sources.clone(),
        wiki: d.wiki.clone(),
        log: d.log.clone(),
        schema: d.schema.clone(),
        required_properties: d.required_properties.clone(),
    })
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
    pub engine: AskEngine,
    pub vault: Option<Arc<NoteVault>>,
    pub slot: Arc<ContextSlot>,
    pub question: String,
    pub history: Vec<(String, String)>,
    pub turn_id: u64,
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
/// goes without a context.
pub async fn ask(job: AskJob) {
    let AskJob {
        engine,
        vault,
        slot,
        question,
        history,
        turn_id,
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
                usage: None,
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
    let (result, mut actions, usage) = match answer(
        &engine,
        &question,
        &history,
        context.as_deref(),
        report.as_ref(),
        ingest.as_ref(),
    )
    .await
    {
        Ok(a) => (Ok((a.text, a.sources)), a.actions, a.usage),
        Err(e) => (Err(e), None, None),
    };
    // A regroup card shows what core would do, so the preview runs before the
    // card shows.
    if let (Some(group), Some(vault)) = (actions.as_mut(), vault.as_deref()) {
        prepare_regroups(group, vault).await;
    }
    let _ = tx.send(AppMessage::Ask(AskData::AnswerReady {
        turn_id,
        result,
        actions,
        review,
        usage,
    }));
}

/// The ask job of an ingest follow-up turn. It reads the note at `path` from
/// disk, so a regenerate sees what the note holds now. The Ask engine gets the
/// source and a retrieval question made from it. A note that cannot be read
/// fails the turn.
pub async fn ask_ingest(job: AskJob, path: kimun_core::nfs::VaultPath) {
    let Some(vault) = job.vault.clone() else {
        let _ = job.tx.send(AppMessage::Ask(AskData::AnswerReady {
            turn_id: job.turn_id,
            result: Err("There is no vault to read the source from.".to_string()),
            actions: None,
            review: Vec::new(),
            usage: None,
        }));
        return;
    };
    match read_source(&vault, &path).await {
        Ok(source) => {
            ask(AskJob {
                question: retrieval_question(&source),
                ingest: Some(source),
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
                usage: None,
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
/// `NoteVault::apply_action_deferring_index` as `generated_by`, which forces a
/// backup and source protection and stamps the wiki pages it changes. The
/// group refreshes the wiki index once at its end. A client step goes
/// through the clip module or core's `save_source`.
pub async fn run_actions(
    vault: Arc<NoteVault>,
    turn_id: u64,
    items: Vec<(usize, ItemAction)>,
    generated_by: String,
    tx: AppTx,
) {
    run_actions_with(
        vault,
        turn_id,
        items,
        &generated_by,
        tx,
        &FetchPolicy::strict(),
    )
    .await;
}

async fn run_actions_with(
    vault: Arc<NoteVault>,
    turn_id: u64,
    items: Vec<(usize, ItemAction)>,
    generated_by: &str,
    tx: AppTx,
    policy: &FetchPolicy,
) {
    let mut results = Vec::with_capacity(items.len());
    let mut touched = Vec::new();
    for (index, action) in items {
        let result = run_item(&vault, &action, generated_by, policy, &mut touched).await;
        let failed = result.is_err();
        results.push((index, result));
        if failed {
            break;
        }
    }
    // One refresh for the whole group, also when a failure stopped it: the
    // actions that ran stay applied.
    if !touched.is_empty()
        && let Err(e) = vault.automated().wiki_refresh_index(&touched).await
    {
        log::warn!("Could not refresh the wiki index after an Ask group: {e}");
    }
    let _ = tx.send(AppMessage::Ask(AskData::ActionsDone { turn_id, results }));
}

/// Runs one item. A vault action adds the paths it touched to `touched`, and
/// the group refreshes the wiki index once from them. A log entry reports the
/// log note it changed in `ItemDone::saved`, because the action names no path
/// and the notices need one.
async fn run_item(
    vault: &NoteVault,
    action: &ItemAction,
    generated_by: &str,
    policy: &FetchPolicy,
    touched: &mut Vec<kimun_core::nfs::VaultPath>,
) -> Result<ItemDone, String> {
    match action {
        ItemAction::Vault(a) => {
            touched.extend(
                vault
                    .apply_action_deferring_index(a, generated_by)
                    .await
                    .map_err(|e| e.to_string())?,
            );
            let saved = match a {
                kimun_core::VaultAction::AddLogEntry { .. } => vault
                    .wiki_declaration()
                    .await
                    .ok()
                    .flatten()
                    .map(|d| d.log_path()),
                _ => None,
            };
            Ok(ItemDone {
                saved,
                already: false,
            })
        }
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
/// from `ActionGroup::begin` and the group's `generated_by`.
pub fn spawn_run_actions(
    vault: Arc<NoteVault>,
    turn_id: u64,
    items: Vec<(usize, ItemAction)>,
    generated_by: String,
    tx: AppTx,
) {
    tokio::spawn(run_actions(vault, turn_id, items, generated_by, tx));
}

#[cfg(test)]
mod tests {
    use crate::agent::testing::{Script, ScriptedLlm};

    use super::*;
    use crate::ask::vault_context::CHECK_LIMIT;
    use crate::ask::{ContextSlot, NoteRole, Thread};
    use crate::test_support::temp_vault;
    use kimun_core::nfs::VaultPath;
    use kimun_core::{NoteVault, VaultAction, WikiInitOptions};

    /// The agent engine of `vault` over `llm`.
    fn agent(vault: &Arc<NoteVault>, llm: Arc<ScriptedLlm>) -> AskEngine {
        AskEngine::with_llm(vault.clone(), llm)
    }

    /// A model that answers every call with `reply` and reports a usage.
    fn fake_llm(reply: &str) -> Arc<ScriptedLlm> {
        Arc::new(ScriptedLlm::always(
            reply,
            crate::agent::llm::Usage {
                input: 100,
                cached_input: 20,
                output: 10,
            },
        ))
    }

    /// Run `job` and return the result of its turn.
    async fn run_job(job: impl FnOnce(AppTx) -> AskJob) -> AskData {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        ask(job(tx)).await;
        match rx.recv().await {
            Some(AppMessage::Ask(data)) => data,
            other => panic!("expected an Ask message, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn the_job_always_allows_actions() {
        let vault = temp_vault("ask_jobs").await;
        let llm = fake_llm("ok");
        let engine = agent(&vault, llm.clone());
        run_job(|tx| AskJob {
            engine,
            vault: None,
            slot: Arc::default(),
            question: "q".into(),
            history: vec![],
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;
        let tools = &llm.seen_chats()[0].tools;
        assert!(
            tools.contains(&crate::agent::tools::PROPOSE_TOOL),
            "{tools:?}"
        );
    }

    #[tokio::test]
    async fn an_answer_lands_with_its_turn_id_and_the_history_reaches_the_model() {
        let vault = temp_vault("ask_jobs").await;
        let llm = fake_llm("see [1]");
        let engine = agent(&vault, llm.clone());
        let history = vec![("q0".to_string(), "a0".to_string())];
        let data = run_job(|tx| AskJob {
            engine,
            vault: None,
            slot: Arc::default(),
            question: "why?".into(),
            history,
            turn_id: 42,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;
        let AskData::AnswerReady {
            turn_id, result, ..
        } = data
        else {
            panic!("expected AnswerReady");
        };
        assert_eq!(turn_id, 42);
        let (answer, _sources) = result.expect("ok");
        // The vault is empty, so the answer says no note matched first.
        assert!(answer.ends_with("see [1]"), "{answer}");
        let prompt = &llm.prompts()[0];
        assert!(prompt.contains("q0"), "{prompt}");
        assert!(prompt.contains("Question: why?"), "{prompt}");
    }

    #[tokio::test]
    async fn a_failure_lands_as_its_message() {
        let vault = temp_vault("ask_jobs").await;
        let llm = Arc::new(
            ScriptedLlm::new(vec![Script::Fail("answer job failed".into())]).failing_asks(),
        );
        let engine = agent(&vault, llm);
        let data = run_job(|tx| AskJob {
            engine,
            vault: None,
            slot: Arc::default(),
            question: "why?".into(),
            history: Vec::new(),
            turn_id: 3,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;
        let AskData::AnswerReady {
            turn_id, result, ..
        } = data
        else {
            panic!("expected AnswerReady");
        };
        assert_eq!(turn_id, 3);
        let err = result.unwrap_err();
        assert!(err.contains("answer job failed"), "{err}");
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

    /// The line the agent's system prompt holds when the vault context
    /// carries wiki facts.
    const WIKI_MARK: &str = "The user keeps a wiki in this vault.";

    /// Run one ask job on `vault` with `slot`, wait for its answer, and
    /// return the system prompt the model saw.
    async fn ask_once(vault: &Arc<NoteVault>, slot: Arc<ContextSlot>) -> String {
        let llm = fake_llm("ok");
        let engine = agent(vault, llm.clone());
        let data = run_job(|tx| AskJob {
            engine,
            vault: Some(vault.clone()),
            slot,
            question: "why?".into(),
            history: Vec::new(),
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;
        assert!(matches!(data, AskData::AnswerReady { .. }));
        llm.systems()[0].clone()
    }

    #[tokio::test]
    async fn the_first_question_builds_and_sends_the_context() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Pages are short.").await;
        let thread = Thread::default();
        let system = ask_once(&vault, thread.context_slot()).await;
        assert!(system.contains(WIKI_MARK), "{system}");
        assert!(system.contains("Pages are short."), "{system}");
    }

    #[tokio::test]
    async fn a_second_question_reuses_the_stored_context() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Old text.").await;
        let thread = Thread::default();
        let first = ask_once(&vault, thread.context_slot()).await;
        write_schema(&vault, "New text.").await;
        let second = ask_once(&vault, thread.context_slot()).await;
        for system in [first, second] {
            assert!(system.contains("Old text."), "{system}");
            assert!(!system.contains("New text."), "{system}");
        }
    }

    #[tokio::test]
    async fn regenerate_reuses_the_stored_context() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Old text.").await;
        let mut thread = Thread::default();
        let id = thread.ask("why?".into());
        ask_once(&vault, thread.context_slot()).await;
        thread.complete(id, "ok".into(), vec![], None);
        write_schema(&vault, "New text.").await;
        assert!(thread.regenerate(id).is_some());
        let system = ask_once(&vault, thread.context_slot()).await;
        assert!(system.contains("Old text."), "{system}");
    }

    #[tokio::test]
    async fn clearing_the_thread_builds_a_new_context() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Old text.").await;
        let mut thread = Thread::default();
        let first = ask_once(&vault, thread.context_slot()).await;
        write_schema(&vault, "New text.").await;
        thread.clear();
        let second = ask_once(&vault, thread.context_slot()).await;
        assert!(first.contains("Old text."), "{first}");
        assert!(second.contains("New text."), "{second}");
    }

    #[tokio::test]
    async fn a_plain_vault_sends_no_context() {
        let vault = temp_vault("ask_jobs").await;
        let thread = Thread::default();
        let first = ask_once(&vault, thread.context_slot()).await;
        // The stored `None` holds for the thread, even after the vault
        // becomes a wiki.
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        let second = ask_once(&vault, thread.context_slot()).await;
        for system in [first, second] {
            assert!(!system.contains(WIKI_MARK), "{system}");
        }
    }

    #[tokio::test]
    async fn two_questions_at_once_build_one_context() {
        let vault = wiki_vault().await;
        let slot = Thread::default().context_slot();
        let (a, b) = tokio::join!(slot.get_or_build(&vault), slot.get_or_build(&vault));
        let (a, b) = (a.expect("built"), b.expect("built"));
        assert!(Arc::ptr_eq(&a, &b), "one build serves both questions");
    }

    fn roles(sources: &[AskSource]) -> Vec<(String, Option<NoteRole>)> {
        sources
            .iter()
            .map(|s| (s.path.to_string(), s.role))
            .collect()
    }

    /// A wiki vault with a wiki page, a source and another note that all
    /// match the word `honey`.
    async fn mixed_vault() -> (tempfile::TempDir, Arc<NoteVault>) {
        let (dir, vault) = wiki_dir_vault().await;
        for path in ["wiki/bees", "wiki/sources/article", "inbox/idea"] {
            vault
                .create_note(&np(path), "honey from the hive")
                .await
                .unwrap();
        }
        (dir, vault)
    }

    #[tokio::test]
    async fn answer_marks_the_roles_of_the_sources() {
        let (_dir, vault) = mixed_vault().await;
        let context = crate::ask::vault_context::build(&vault, CHECK_LIMIT)
            .await
            .expect("a wiki has a context");
        let engine = agent(&vault, fake_llm("ok"));
        let sources = answer(&engine, "honey", &[], Some(&context), None, None)
            .await
            .expect("ok")
            .sources;
        let got = roles(&sources);
        assert_eq!(got.len(), 3, "{got:?}");
        for (path, role) in got {
            let expected = if path.contains("sources") {
                Some(NoteRole::Source)
            } else if path.starts_with("/wiki") {
                Some(NoteRole::WikiPage)
            } else {
                None
            };
            assert_eq!(role, expected, "{path}");
        }
    }

    #[tokio::test]
    async fn without_a_context_answer_marks_nothing() {
        let (_dir, vault) = mixed_vault().await;
        let engine = agent(&vault, fake_llm("ok"));
        let sources = answer(&engine, "honey", &[], None, None, None)
            .await
            .expect("ok")
            .sources;
        assert!(!sources.is_empty());
        assert!(sources.iter().all(|s| s.role.is_none()), "{sources:?}");
    }

    #[tokio::test]
    async fn without_a_vault_no_context_is_sent() {
        let vault = wiki_vault().await;
        let llm = fake_llm("ok");
        let engine = agent(&vault, llm.clone());
        run_job(|tx| AskJob {
            engine,
            vault: None,
            slot: Arc::default(),
            question: "why?".into(),
            history: Vec::new(),
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;
        let system = &llm.systems()[0];
        assert!(!system.contains(WIKI_MARK), "{system}");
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
        run_actions(vault.clone(), 7, items, "kimun/test".into(), tx).await;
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
        run_actions(vault, 1, items, "kimun/test".into(), tx).await;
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
        run_actions_with(
            vault.clone(),
            1,
            items,
            "kimun/test",
            tx,
            &FetchPolicy::for_tests(),
        )
        .await;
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
        assert!(
            path.to_bare_string().starts_with("/wiki/sources/"),
            "{path:?}"
        );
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
        run_actions_with(
            vault.clone(),
            1,
            items,
            "kimun/test",
            tx,
            &FetchPolicy::for_tests(),
        )
        .await;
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
        run_actions(vault, 2, items, "kimun/test".into(), tx).await;
        assert_eq!(
            done(&mut rx).await.1[0].1,
            Err(crate::clip::ClipError::PrivateAddress("127.0.0.1".into()).to_string()),
            "the strict policy refuses the private address"
        );
    }

    fn wiki_page(name: &str) -> (usize, ItemAction) {
        (
            0,
            ItemAction::Vault(VaultAction::CreateNote {
                path: np(&format!("wiki/{name}")),
                text: format!("---\ntype: Topic\ndescription: About {name}.\n---\n# {name}\n"),
            }),
        )
    }

    async fn run_group(
        vault: &Arc<NoteVault>,
        items: Vec<(usize, ItemAction)>,
    ) -> Vec<(usize, Result<ItemDone, String>)> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let items = items
            .into_iter()
            .enumerate()
            .map(|(i, (_, a))| (i, a))
            .collect();
        run_actions_with(
            vault.clone(),
            1,
            items,
            "kimun/test",
            tx,
            &FetchPolicy::for_tests(),
        )
        .await;
        done(&mut rx).await.1
    }

    #[tokio::test]
    async fn a_group_refreshes_the_index_once() {
        let (_dir, vault) = wiki_dir_vault().await;
        run_group(&vault, vec![wiki_page("a"), wiki_page("b"), wiki_page("c")]).await;
        let index = vault.get_note_text(&np("wiki/index")).await.unwrap();
        for name in ["a", "b", "c"] {
            assert!(index.contains(&format!("({name}")), "{name}: {index}");
        }
    }

    #[tokio::test]
    async fn a_failed_group_still_refreshes_what_ran() {
        let (_dir, vault) = wiki_dir_vault().await;
        let failing = (
            0,
            ItemAction::Vault(VaultAction::RenameNote {
                from: np("wiki/missing"),
                to: np("wiki/elsewhere"),
            }),
        );
        let results = run_group(&vault, vec![wiki_page("a"), wiki_page("b"), failing]).await;
        assert_eq!(results.len(), 3, "{results:?}");
        assert!(results[2].1.is_err(), "{results:?}");
        let index = vault.get_note_text(&np("wiki/index")).await.unwrap();
        for name in ["a", "b"] {
            assert!(index.contains(&format!("({name}.md)")), "{name}: {index}");
        }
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
        assert!(
            path.to_bare_string().starts_with("/wiki/sources/"),
            "{path:?}"
        );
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
            .get_notes(&VaultPath::new("wiki/sources"), false)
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

    #[tokio::test]
    async fn run_actions_stamps_generated_with_the_model() {
        let (_dir, vault) = wiki_dir_vault().await;
        let propose = crate::agent::llm::ModelToolCall::new(
            "c1",
            crate::agent::tools::PROPOSE_TOOL,
            serde_json::json!({
                "kind": "create_note",
                "path": "wiki/memory.md",
                "text": "---\ntype: Concept\ntitle: Memory\ndescription: How memory works.\n---\n# Memory\n",
            }),
        );
        let llm = Arc::new(ScriptedLlm::new(vec![
            crate::agent::testing::Script::Reply(
                crate::agent::llm::ModelReply::Calls {
                    text: String::new(),
                    calls: vec![propose],
                },
                crate::agent::llm::Usage::default(),
            ),
        ]));
        let answered = answer(&agent(&vault, llm), "memory", &[], None, None, None)
            .await
            .expect("ok");
        let mut group = answered.actions.expect("a group");
        assert_eq!(group.generated_by, "kimun/test-model");
        let items = group.begin().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        run_actions(vault.clone(), 1, items, group.generated_by.clone(), tx).await;
        let (_, results) = done(&mut rx).await;
        assert!(results[0].1.is_ok(), "{results:?}");
        let text = vault.get_note_text(&np("wiki/memory")).await.unwrap();
        assert!(text.contains("by: \"kimun/test-model\""), "{text}");
    }

    #[tokio::test]
    async fn a_log_entry_reports_the_log_note_it_changed() {
        let (_dir, vault) = wiki_dir_vault().await;
        let items = vec![(
            0,
            ItemAction::Vault(VaultAction::AddLogEntry {
                text: "Ingested wozniak.".into(),
            }),
        )];
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        run_actions(vault.clone(), 1, items, "kimun/m".into(), tx).await;
        let (_, mut results) = done(&mut rx).await;
        let done = results.remove(0).1.unwrap();
        let log = vault.wiki_declaration().await.unwrap().unwrap().log_path();
        assert_eq!(done.saved, Some(log.clone()));
        assert!(
            vault
                .get_note_text(&log)
                .await
                .unwrap()
                .contains("* Ingested wozniak.")
        );
    }

    /// Run a lint job and return the result of the turn.
    async fn lint_run(
        stub: &Arc<ScriptedLlm>,
        vault: &Arc<NoteVault>,
        question: &str,
        lint: LintMode,
    ) -> Result<(String, Vec<AskSource>), String> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        ask(AskJob {
            engine: agent(vault, stub.clone()),
            vault: Some(vault.clone()),
            slot: Arc::default(),
            question: question.into(),
            history: vec![("old q".into(), "old a".into())],
            turn_id: 1,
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
        let stub = fake_llm("ok");
        lint_run(&stub, &vault, "Lint wiki", LintMode::Command)
            .await
            .unwrap();
        let calls = stub.prompts();
        assert!(!calls.is_empty());
        assert!(calls[0].contains(LINT_QUESTION), "{}", calls[0]);
        assert!(calls[0].contains("old q"), "{}", calls[0]);
        assert!(
            calls[0].contains("Notes checked:"),
            "a report: {}",
            calls[0]
        );
        assert!(calls[0].contains("/wiki/lonely.md"), "{}", calls[0]);
    }

    #[tokio::test]
    async fn a_command_lint_turn_in_a_vault_without_a_wiki_fails_the_turn_and_never_calls_the_model()
     {
        let vault = temp_vault("ask_jobs").await;
        let stub = fake_llm("ok");
        let err = lint_run(&stub, &vault, "Lint wiki", LintMode::Command)
            .await
            .unwrap_err();
        assert_eq!(err, "This vault has no wiki. Lint needs a wiki.");
        assert!(stub.prompts().is_empty());
    }

    #[tokio::test]
    async fn a_typed_lint_in_a_vault_without_a_wiki_is_a_normal_question() {
        let vault = temp_vault("ask_jobs").await;
        let stub = fake_llm("ok");
        lint_run(&stub, &vault, "lint", LintMode::Typed)
            .await
            .unwrap();
        let calls = stub.prompts();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].contains("Question: lint"), "{}", calls[0]);
        assert!(!calls[0].contains("Notes checked:"), "{}", calls[0]);
    }

    #[tokio::test]
    async fn a_typed_lint_in_a_wiki_vault_sends_the_report() {
        let vault = wiki_vault().await;
        let stub = fake_llm("ok");
        lint_run(&stub, &vault, "lint", LintMode::Typed)
            .await
            .unwrap();
        let calls = stub.prompts();
        assert!(calls[0].contains(LINT_QUESTION), "{}", calls[0]);
        assert!(calls[0].contains("Notes checked:"), "{}", calls[0]);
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
    async fn a_failed_check_fails_the_turn_and_never_calls_the_model() {
        let vault = wiki_vault().await;
        break_declaration(&vault);
        let stub = fake_llm("ok");
        let e = lint_run(&stub, &vault, "Lint wiki", LintMode::Command)
            .await
            .unwrap_err();
        assert!(e.starts_with("The wiki check failed:"), "{e}");
        assert!(stub.prompts().is_empty());
    }

    #[tokio::test]
    async fn a_typed_lint_with_a_broken_declaration_fails_the_turn() {
        let vault = wiki_vault().await;
        break_declaration(&vault);
        let stub = fake_llm("ok");
        let e = lint_run(&stub, &vault, "lint", LintMode::Typed)
            .await
            .unwrap_err();
        assert!(e.starts_with("The wiki check failed:"), "{e}");
        assert!(stub.prompts().is_empty());
    }

    #[tokio::test]
    async fn an_empty_report_is_still_sent() {
        let vault = wiki_vault().await;
        let stub = fake_llm("ok");
        lint_run(&stub, &vault, "Lint wiki", LintMode::Command)
            .await
            .unwrap();
        let calls = stub.prompts();
        assert!(
            calls[0].contains("Notes checked:"),
            "an empty report is a report: {}",
            calls[0]
        );
    }

    #[tokio::test]
    async fn agent_answer_maps_sources_to_ask_sources() {
        let (_dir, vault) = wiki_dir_vault().await;
        vault
            .create_note(&np("wiki/bees"), "honey bees make honey in the hive")
            .await
            .unwrap();
        vault
            .create_note(&np("garden/plan"), "tomatoes along the fence")
            .await
            .unwrap();
        let context = crate::ask::vault_context::build(&vault, CHECK_LIMIT)
            .await
            .expect("a wiki has a context");
        let llm = fake_llm("Bees make honey [1].");
        let answered = answer(
            &agent(&vault, llm.clone()),
            "honey bees",
            &[],
            Some(&context),
            None,
            None,
        )
        .await
        .expect("ok");
        assert_eq!(answered.text, "Bees make honey [1].");
        let first = answered
            .sources
            .first()
            .expect("the first search found the note");
        assert_eq!(first.ordinal, 1);
        assert!(first.path.is_like(&np("wiki/bees")), "{:?}", first.path);
        assert_eq!(first.role, Some(NoteRole::WikiPage));
        assert!(answered.actions.is_none());
        assert_eq!(
            answered.usage,
            Some(crate::agent::llm::Usage {
                input: 100,
                cached_input: 20,
                output: 10,
            })
        );
        // The agent got the wiki facts and the folder tree.
        let systems = llm.systems();
        assert!(
            systems[0].contains("The user keeps a wiki"),
            "{}",
            systems[0]
        );
        assert!(systems[0].contains("/garden (1)"), "{}", systems[0]);
    }

    #[tokio::test]
    async fn an_agent_turn_lands_with_its_usage() {
        let (_dir, vault) = dir_vault().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        ask(AskJob {
            engine: agent(&vault, fake_llm("ok")),
            vault: Some(vault.clone()),
            slot: Arc::default(),
            question: "why?".into(),
            history: vec![],
            turn_id: 5,
            lint: LintMode::Off,
            ingest: None,
            tx,
        })
        .await;
        let Some(AppMessage::Ask(AskData::AnswerReady { usage, result, .. })) = rx.recv().await
        else {
            panic!("expected AnswerReady");
        };
        assert!(result.is_ok());
        assert_eq!(usage.map(|u| u.output), Some(10));
    }

    /// Run one agent job on `vault` and return what the model was shown on
    /// its first call.
    async fn agent_first_prompt(
        vault: &Arc<NoteVault>,
        job: impl FnOnce(AskJob) -> AskJob,
    ) -> String {
        let llm = fake_llm("ok");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let base = AskJob {
            engine: agent(vault, llm.clone()),
            vault: Some(vault.clone()),
            slot: Arc::default(),
            question: "q".into(),
            history: vec![],
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            tx,
        };
        let job = job(base);
        if let Some(path) = job.ingest.as_ref().map(|s| VaultPath::new(&s.path)) {
            ask_ingest(
                AskJob {
                    ingest: None,
                    ..job
                },
                path,
            )
            .await;
        } else {
            ask(job).await;
        }
        let Some(AppMessage::Ask(AskData::AnswerReady { result, .. })) = rx.recv().await else {
            panic!("expected AnswerReady");
        };
        assert!(result.is_ok(), "{result:?}");
        llm.prompts()[0].clone()
    }

    #[tokio::test]
    async fn a_command_lint_turn_hands_the_report_to_the_agent() {
        let (_dir, vault) = wiki_dir_vault().await;
        vault
            .save_note(&VaultPath::new("/wiki/lonely.md"), "Nobody links here.")
            .await
            .unwrap();
        let prompt = agent_first_prompt(&vault, |job| AskJob {
            lint: LintMode::Command,
            ..job
        })
        .await;
        assert!(prompt.contains("Notes checked:"), "{prompt}");
        assert!(prompt.contains("/wiki/lonely.md"), "{prompt}");
    }

    #[tokio::test]
    async fn an_ingest_turn_hands_the_source_to_the_agent() {
        let (_dir, vault) = wiki_dir_vault().await;
        let from = np("notes/idea");
        vault
            .create_note(&from, "# My Idea\n\nplant more clover")
            .await
            .unwrap();
        // The job reads the note itself; the source here only names the path.
        let prompt = agent_first_prompt(&vault, |job| AskJob {
            ingest: Some(IngestSource {
                path: from.to_string(),
                ..IngestSource::default()
            }),
            ..job
        })
        .await;
        assert!(prompt.contains("Source title: My Idea"), "{prompt}");
        assert!(prompt.contains("plant more clover"), "{prompt}");
        // A wiki follow-up gives the path and the id, for cite_source and the
        // footnote.
        assert!(
            prompt.contains(&format!("Source path: {from}\nSource id: idea\n")),
            "{prompt}"
        );
    }
}
