//! The Ask workspace's jobs, toolkit-free. The ask job sends one question
//! (with its conversation history) to the Ask engine, the in-app agent, and
//! delivers one [`AskData::AnswerReady`]. The TUI's
//! `ThreadPanel` spawns it for a new turn and for a regenerate; a GUI calls the
//! same function on its own runtime. The ingest and lint turns use the same
//! path, and the action job runs the ticked items of a turn's proposals.

use std::sync::Arc;

use kimun_core::{ActionTarget, NoteVault, SaveSourceRequest, UndoRecord, WikiDeclaration};

use crate::clip::{ClipDestination, ClipResult, FetchPolicy, clip_for_app};

use crate::agent::context::{Coverage, IngestSource, LintReport, VaultContext};
use crate::agent::llm::Usage;
use crate::agent::proposal::Proposal;
use crate::agent::run::{ActionResult, AskInput, Limits};
use crate::logic::message::{AppMessage, AppTx, AskData};

use super::actions::{
    ActionGroup, ClientStep, ItemAction, ItemDone, agent_actor, ingest_note_path,
    prepare_duplicates, prepare_regroups, prepare_zones,
};
use super::agent_input::with_folder_tree;
use super::engine::AskEngine;
use super::ingest::{
    IngestArg, IngestStart, heading_or, plan_start, read_source, retrieval_question, split_source,
};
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
    /// The note of an `ingest_note` proposal: [`ask`] turns it into the
    /// first card of an ingest run. The agent's filter leaves at most one,
    /// and none next to other proposals.
    pub ingest_note: Option<kimun_core::nfs::VaultPath>,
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
/// `prior_results` are the results of the last confirmed group, for a
/// continuation turn, and empty for any other turn. `limits` are the turn's
/// limits: [`Limits::CHAT`], or [`Limits::TASK`] for an approved task.
#[allow(clippy::too_many_arguments)]
pub async fn answer(
    engine: &AskEngine,
    question: &str,
    pasted: &[String],
    history: &[(String, String)],
    context: Option<&VaultContext>,
    lint: Option<&LintReport>,
    ingest: Option<&IngestSource>,
    prior_results: &[ActionResult],
    limits: Limits,
) -> Result<Answered, String> {
    let declaration = context.and_then(wiki_declaration);
    let with_role = |mut source: AskSource| {
        source.role = declaration
            .as_ref()
            .and_then(|d| note_role(d, &source.path));
        source
    };
    let AskEngine { vault, llm, model } = engine;
    let vault_context = with_folder_tree(context.cloned(), vault).await;
    let input = AskInput {
        question,
        pasted,
        history,
        today: chrono::Local::now().date_naive(),
        model,
        vault_context: vault_context.as_ref(),
        allow_actions: true,
        lint,
        ingest,
        write_cards: None,
        prior_results,
        limits,
    };
    // The views show no steps while a turn thinks, so the trail goes
    // to the log.
    let on_step = |step: &str| log::debug!("Ask step: {step}");
    let outcome = crate::agent::run::run(vault, llm.as_ref(), input, &on_step)
        .await
        .map_err(|e| e.to_string())?;
    // A note the follow-up of an ingest creates is made from that source.
    let origin = match ingest {
        Some(source) => Some(ingest_origin(vault, source).await),
        None => None,
    };
    let (ingests, proposals): (Vec<Proposal>, Vec<Proposal>) = outcome
        .proposals
        .into_iter()
        .map(|p| with_origin(p, origin.as_deref()))
        .partition(|p| matches!(p, Proposal::IngestNote { .. }));
    let ingest_note = ingests.first().and_then(ingest_note_path);
    // An ingest whose path does not parse counts in the hidden line, like
    // any other proposal.
    let unparsed = ingests.len() - usize::from(ingest_note.is_some());
    let actions = ActionGroup::from_agent_proposals(
        proposals,
        outcome.proposals_dropped + unparsed,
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
        ingest_note,
    })
}

/// Where the source of an ingest came from, for the notes its follow-up
/// creates (spec Q7): the address a saved page keeps in its `source_url`,
/// or else the path of the source note.
async fn ingest_origin(vault: &NoteVault, source: &IngestSource) -> String {
    let path = kimun_core::nfs::VaultPath::new(&source.path);
    match vault.get_property(&path, kimun_core::SOURCE_URL).await {
        Ok(Some(Some(kimun_core::note::PropertyValue::Text(url)))) if !url.trim().is_empty() => url,
        _ => source.path.clone(),
    }
}

/// `p` with `origin` as its source when it creates a note and names no
/// source of its own. A source the model gave stays.
fn with_origin(p: Proposal, origin: Option<&str>) -> Proposal {
    match (p, origin) {
        (
            Proposal::CreateNote {
                path,
                text,
                zone,
                source: None,
                checked_for_duplicates,
            },
            Some(origin),
        ) => Proposal::CreateNote {
            path,
            text,
            zone,
            source: Some(origin.to_string()),
            checked_for_duplicates,
        },
        (p, _) => p,
    }
}

/// The wiki declaration of `context`, for the roles of the sources. A
/// context with no wiki facts gives `None`, so no note gets a role.
fn wiki_declaration(context: &VaultContext) -> Option<WikiDeclaration> {
    context.has_wiki().then(|| context.declaration.clone())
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
    /// The full text of each block pasted with the question, in order
    /// ([`crate::ask::Turn::pasted`]).
    pub pasted: Vec<String>,
    pub history: Vec<(String, String)>,
    pub turn_id: u64,
    pub lint: LintMode,
    /// The source of an ingest turn: one part from
    /// [`super::ingest::split_source`], which carries its coverage.
    pub ingest: Option<IngestSource>,
    /// The results of the last confirmed group, for a continuation turn
    /// (CONTEXT.md: **Action group**). `None` for any other turn.
    pub results: Option<Vec<ActionResult>>,
    /// The limits of the turn: [`Limits::TASK`] for an approved task (and
    /// its continuations), [`Limits::CHAT`] for any other turn.
    pub limits: Limits,
    pub tx: AppTx,
}

/// The ask job for turn `turn_id`: [`answer`], then deliver
/// `AppMessage::Ask(AskData::AnswerReady { turn_id, result })` on `tx`. Both a
/// new turn and a regenerate run it — both re-retrieve, so both take the fresh
/// sources from the response. Spawn it (`tokio::spawn(ask(..))`); a closed
/// channel drops the result. One exception: when the answer asks to ingest
/// a note that is a source already, the job sends
/// `AskData::IngestStart` for the turn instead, as `ingest <path>` does.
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
        pasted,
        history,
        turn_id,
        lint,
        ingest,
        results,
        limits,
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
                coverage: None,
            }));
            return;
        }
    };
    let question = if report.is_some() {
        LINT_QUESTION.to_string()
    } else {
        question
    };
    // The ingest job split the source once and marked the part; the user
    // sees which part the model read.
    let coverage = ingest
        .as_ref()
        .and_then(IngestSource::coverage)
        .or_else(|| crate::agent::context::pasted_coverage_line(&pasted).map(Coverage::from))
        .map(Box::new);
    let context = match &vault {
        Some(vault) => slot.get_or_build(vault).await,
        None => None,
    };
    let (mut result, mut actions, usage, ingest_note) = match answer(
        &engine,
        &question,
        &pasted,
        &history,
        context.as_deref(),
        report.as_ref(),
        ingest.as_ref(),
        results.as_deref().unwrap_or_default(),
        limits,
    )
    .await
    {
        Ok(a) => (Ok((a.text, a.sources)), a.actions, a.usage, a.ingest_note),
        Err(e) => (Err(e), None, None, None),
    };
    // "Add this note to the wiki": the same start as `ingest <path>`. A note
    // outside the sources folder gives the copy card, and the thread starts
    // the follow-up once it ran. A note that is a source already needs no
    // card: the turn becomes the follow-up at once, through the same
    // `AskData::IngestStart` that `ingest <path>` sends. So the turn reads
    // the source as an ingest turn: its group ends the run (no
    // continuation), and a long source goes on with its next part.
    if let (Some(path), Some(vault_ref)) = (ingest_note, vault.as_deref()) {
        match plan_start(vault_ref, IngestArg::Note(path)).await {
            Ok(IngestStart::Card { mut group, .. }) => {
                // The hidden line keeps what the agent dropped next to it.
                group.dropped = actions.map_or(0, |g| g.dropped);
                actions = Some(group);
            }
            Ok(start @ IngestStart::Now { .. }) => {
                let _ = tx.send(AppMessage::Ask(AskData::IngestStart {
                    turn_id,
                    start: Ok(start),
                }));
                return;
            }
            Err(e) => {
                result = Err(e);
                actions = None;
            }
        }
    }
    // A regroup card shows what core would do, so the preview runs before the
    // card shows. The zones come first: a model hint may move a path.
    if let (Some(group), Some(vault)) = (actions.as_mut(), vault.as_deref()) {
        prepare_zones(group, vault).await;
        prepare_duplicates(group, vault).await;
        prepare_regroups(group, vault).await;
        super::diff::prepare_diffs(group, vault).await;
    }
    let _ = tx.send(AppMessage::Ask(AskData::AnswerReady {
        turn_id,
        result,
        actions,
        review,
        usage,
        coverage,
    }));
}

/// The ask job of an ingest follow-up turn. It reads the note at `path` from
/// disk, so a regenerate sees what the note holds now, and splits it into
/// parts ([`split_source`]) once. The Ask engine gets the part at `part`
/// (from 0; a source of one part is that part) and a retrieval question made
/// from it. A note that cannot be read, or that has no such part any more,
/// fails the turn.
pub async fn ask_ingest(job: AskJob, path: kimun_core::nfs::VaultPath, part: usize) {
    let Some(vault) = job.vault.clone() else {
        let _ = job.tx.send(AppMessage::Ask(AskData::AnswerReady {
            turn_id: job.turn_id,
            result: Err("There is no vault to read the source from.".to_string()),
            actions: None,
            review: Vec::new(),
            usage: None,
            coverage: None,
        }));
        return;
    };
    let source = read_source(&vault, &path).await.and_then(|source| {
        split_source(&source)
            .into_iter()
            .nth(part)
            .ok_or_else(|| PART_GONE.to_string())
    });
    match source {
        Ok(source) => {
            ask(AskJob {
                question: retrieval_question(&source),
                pasted: Vec::new(),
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
                coverage: None,
            }));
        }
    }
}

/// The message of a part turn whose part is gone: the source is shorter
/// than when the part started.
pub const PART_GONE: &str = "This part of the source is gone, because the source is shorter now.";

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
/// `NoteVault::apply_action_recorded` as `generated_by`, which forces a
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
    let mut record = UndoRecord::default();
    for (index, action) in items {
        let result = run_item(
            &vault,
            &action,
            generated_by,
            policy,
            &mut touched,
            &mut record,
        )
        .await;
        // A client step that saved a new note created it: undo removes it.
        if let (ItemAction::Client(_), Ok(done)) = (&action, &result)
            && !done.already
            && let Some(saved) = &done.saved
        {
            vault.record_created_note(&mut record, saved).await;
        }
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
    // This group's record goes to the thread, which keeps it in memory. A
    // group that changed no note leaves nothing to undo. The record is not
    // saved to the vault (`NoteVault::save_undo_record`): no app reads it
    // back after a restart yet, and it holds host paths of the backups,
    // which must not travel with a synced vault. Undo after a restart is an
    // open decision (ADR 0073, amendment of 2026-12-05).
    let record = (!record.is_empty()).then_some(record);
    let _ = tx.send(AppMessage::Ask(AskData::ActionsDone {
        turn_id,
        results,
        record,
    }));
}

/// Undoes the last confirmed group, the one of turn `turn_id`. Delivers one
/// `AskData::UndoDone`.
pub async fn run_undo(vault: Arc<NoteVault>, turn_id: u64, record: UndoRecord, tx: AppTx) {
    let result = vault.undo(&record).await.map_err(|e| e.to_string());
    let _ = tx.send(AppMessage::Ask(AskData::UndoDone { turn_id, result }));
}

/// Spawn [`run_undo`].
pub fn spawn_undo(vault: Arc<NoteVault>, turn_id: u64, record: UndoRecord, tx: AppTx) {
    tokio::spawn(run_undo(vault, turn_id, record, tx));
}

/// Runs one item. A vault action adds the paths it touched to `touched`, and
/// the group refreshes the wiki index once from them. It adds what it did to
/// `record`, for the undo. A vault action gives core's effect in
/// `ItemDone::effect`. A log entry and a journal append also name the note
/// they wrote in `ItemDone::saved`, taken from the effect, because the
/// action names no path.
async fn run_item(
    vault: &NoteVault,
    action: &ItemAction,
    generated_by: &str,
    policy: &FetchPolicy,
    touched: &mut Vec<kimun_core::nfs::VaultPath>,
    record: &mut UndoRecord,
) -> Result<ItemDone, String> {
    match action {
        ItemAction::Vault(a) => {
            let applied = vault
                .apply_action_recorded(a, generated_by, record)
                .await
                .map_err(|e| e.to_string())?;
            touched.extend(applied.touched);
            let saved = match a.target() {
                ActionTarget::Journal(_) | ActionTarget::WikiLog => {
                    applied.effect.written().cloned()
                }
                ActionTarget::Note(_)
                | ActionTarget::Move { .. }
                | ActionTarget::Delete(_)
                | ActionTarget::FoundAtRun => None,
            };
            Ok(ItemDone {
                saved,
                already: false,
                effect: applied.effect,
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
                    ..Default::default()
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
                ..Default::default()
            })
        }
        // A file is saved again on each ingest: two files can share a name,
        // and a file can change, so its name does not find an earlier copy.
        ItemAction::Client(ClientStep::SaveFileSource { name, text }) => {
            let saved = vault
                .save_source(&SaveSourceRequest {
                    // The file name, never its folder (`source_url` holds it).
                    url: name.clone(),
                    title: Some(heading_or(text, file_stem(name))),
                    content_type: kimun_core::source_file_content_type(name).into(),
                    markdown: text.clone(),
                })
                .await
                .map_err(|e| e.to_string())?;
            Ok(ItemDone {
                saved: Some(saved),
                already: false,
                ..Default::default()
            })
        }
        ItemAction::Client(ClientStep::SaveFileNote { name, text, folder }) => {
            let title = heading_or(text, file_stem(name));
            let saved = vault
                .save_file_note(folder, name, &title, text)
                .await
                .map_err(|e| e.to_string())?;
            Ok(ItemDone {
                saved: Some(saved),
                already: false,
                ..Default::default()
            })
        }
    }
}

/// The file name `name` without its extension.
fn file_stem(name: &str) -> String {
    std::path::Path::new(name)
        .file_stem()
        .map_or_else(|| name.to_string(), |s| s.to_string_lossy().into_owned())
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
            ..Default::default()
        }),
        Ok(ClipResult::AlreadyClipped(path)) => Ok(ItemDone {
            saved: Some(path),
            already: true,
            ..Default::default()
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
            pasted: Vec::new(),
            history: vec![],
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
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
            pasted: Vec::new(),
            history,
            turn_id: 42,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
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
            pasted: Vec::new(),
            history: Vec::new(),
            turn_id: 3,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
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
            pasted: Vec::new(),
            history: Vec::new(),
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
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
        let sources = answer(
            &engine,
            "honey",
            &[],
            &[],
            Some(&context),
            None,
            None,
            &[],
            Limits::CHAT,
        )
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
        let sources = answer(
            &engine,
            "honey",
            &[],
            &[],
            None,
            None,
            None,
            &[],
            Limits::CHAT,
        )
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
            pasted: Vec::new(),
            history: Vec::new(),
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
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
        let Some(AppMessage::Ask(AskData::ActionsDone {
            turn_id, results, ..
        })) = rx.recv().await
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
                    source: None,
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
                    source: None,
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
                    source: None,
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
                source: None,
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

    /// The group's wiki index refresh runs after the last recorded step. A
    /// note it rewrote would carry a stale hash and be skipped as edited.
    #[tokio::test]
    async fn the_index_refresh_after_a_group_does_not_block_its_undo() {
        let (_dir, vault) = wiki_dir_vault().await;
        let log = vault.wiki_declaration().await.unwrap().unwrap().log_path();
        let log_before = vault.get_note_text(&log).await.ok();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        run_actions_with(
            vault.clone(),
            3,
            vec![
                (
                    0,
                    ItemAction::Vault(VaultAction::AddLogEntry {
                        text: "Added the y page".into(),
                    }),
                ),
                (1, wiki_page("y").1),
            ],
            "kimun/test",
            tx.clone(),
            &FetchPolicy::for_tests(),
        )
        .await;
        let Some(AppMessage::Ask(AskData::ActionsDone {
            results, record, ..
        })) = rx.recv().await
        else {
            panic!("expected ActionsDone");
        };
        assert!(results.iter().all(|(_, r)| r.is_ok()), "{results:?}");
        let record = record.expect("the group is recorded");
        assert!(
            record.hashes.iter().any(|(p, _)| p.is_like(&log)),
            "the log is recorded: {record:?}"
        );
        let index = vault.get_note_text(&np("wiki/index")).await.unwrap();
        assert!(index.contains("(y"), "the refresh ran: {index}");

        run_undo(vault.clone(), 3, record, tx).await;
        let Some(AppMessage::Ask(AskData::UndoDone { result, .. })) = rx.recv().await else {
            panic!("expected UndoDone");
        };
        let report = result.unwrap();
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);
        assert!(!vault.exists(&np("wiki/y")).await);
        assert_eq!(vault.get_note_text(&log).await.ok(), log_before);
        let index = vault.get_note_text(&np("wiki/index")).await.unwrap();
        assert!(!index.contains("(y"), "{index}");
    }

    #[tokio::test]
    async fn a_confirmed_group_can_be_undone() {
        let (_dir, vault) = wiki_dir_vault().await;
        vault.create_note(&np("notes/a"), "one\n").await.unwrap();
        let append = (
            0,
            ItemAction::Vault(VaultAction::AppendNote {
                path: np("notes/a"),
                text: "two".into(),
            }),
        );
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        run_actions_with(
            vault.clone(),
            7,
            vec![(0, wiki_page("x").1), (1, append.1)],
            "kimun/test",
            tx.clone(),
            &FetchPolicy::for_tests(),
        )
        .await;
        let Some(AppMessage::Ask(AskData::ActionsDone { record, .. })) = rx.recv().await else {
            panic!("expected ActionsDone");
        };
        let record = record.expect("the group is recorded");
        assert_eq!(record.created, vec![np("wiki/x")]);
        assert_eq!(
            vault.load_undo_record().await.unwrap(),
            None,
            "the record is not written to the vault: it holds host paths"
        );
        let index = vault.get_note_text(&np("wiki/index")).await.unwrap();
        assert!(index.contains("(x"), "{index}");

        run_undo(vault.clone(), 7, record, tx).await;
        let Some(AppMessage::Ask(AskData::UndoDone { turn_id, result })) = rx.recv().await else {
            panic!("expected UndoDone");
        };
        assert_eq!(turn_id, 7);
        let report = result.unwrap();
        assert_eq!(report.removed, vec![np("wiki/x")]);
        assert_eq!(report.restored, vec![np("notes/a")]);
        assert_eq!(vault.get_note_text(&np("notes/a")).await.unwrap(), "one\n");
        assert!(!vault.exists(&np("wiki/x")).await);
        let index = vault.get_note_text(&np("wiki/index")).await.unwrap();
        assert!(
            !index.contains("(x"),
            "the wiki index is refreshed: {index}"
        );
        assert_eq!(vault.load_undo_record().await.unwrap(), None, "still none");
    }

    #[tokio::test]
    async fn a_saved_source_is_recorded_as_created() {
        let (_dir, vault) = wiki_dir_vault().await;
        vault
            .create_note(&np("notes/n"), "# N\nbody\n")
            .await
            .unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        run_actions_with(
            vault.clone(),
            1,
            vec![(
                0,
                ItemAction::Client(ClientStep::CopyToSources {
                    from: np("notes/n"),
                }),
            )],
            "kimun/test",
            tx,
            &FetchPolicy::for_tests(),
        )
        .await;
        let Some(AppMessage::Ask(AskData::ActionsDone {
            results, record, ..
        })) = rx.recv().await
        else {
            panic!("expected ActionsDone");
        };
        let saved = results[0].1.as_ref().unwrap().saved.clone().unwrap();
        assert_eq!(record.unwrap().created, vec![saved]);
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
        let answered = answer(
            &agent(&vault, llm),
            "memory",
            &[],
            &[],
            None,
            None,
            None,
            &[],
            Limits::CHAT,
        )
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
    async fn the_ask_job_moves_a_hinted_create_into_the_wiki_and_a_switch_runs_and_undoes() {
        let vault = wiki_vault().await;
        let propose = crate::agent::llm::ModelToolCall::new(
            "c1",
            crate::agent::tools::PROPOSE_TOOL,
            serde_json::json!({
                "kind": "create_note",
                "path": "ideas/bees.md",
                "text": "# Bees\n",
                "zone": "wiki",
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
            crate::agent::testing::Script::Reply(
                crate::agent::llm::ModelReply::Text("queued".into()),
                crate::agent::llm::Usage::default(),
            ),
        ]));
        let data = run_job(|tx| AskJob {
            engine: agent(&vault, llm),
            vault: Some(vault.clone()),
            slot: Arc::default(),
            question: "note on bees".into(),
            pasted: Vec::new(),
            history: Vec::new(),
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
            tx,
        })
        .await;
        let AskData::AnswerReady {
            actions: Some(mut group),
            ..
        } = data
        else {
            panic!("expected a card");
        };
        assert_eq!(group.items[0].zone, Some(kimun_core::Zone::Wiki));
        assert!(
            group.items[0].label.contains("wiki/bees"),
            "{}",
            group.items[0].label
        );
        // The user moves it to the inbox, confirms, then undoes.
        assert!(group.switch_zone(0));
        let items = group.begin().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        run_actions(vault.clone(), 1, items, group.generated_by.clone(), tx).await;
        let Some(AppMessage::Ask(AskData::ActionsDone {
            results, record, ..
        })) = rx.recv().await
        else {
            panic!("expected ActionsDone");
        };
        assert!(results[0].1.is_ok(), "{results:?}");
        let inbox_bees = vault.inbox_path().append(&np("bees"));
        assert!(vault.get_note_text(&inbox_bees).await.is_ok());
        assert!(vault.get_note_text(&np("/wiki/bees")).await.is_err());
        let report = vault.undo(&record.expect("a record")).await.unwrap();
        assert_eq!(report.removed.len(), 1);
        assert!(vault.get_note_text(&inbox_bees).await.is_err());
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

    #[tokio::test]
    async fn a_journal_append_reports_the_entry_it_wrote() {
        let (_dir, vault) = wiki_dir_vault().await;
        let items = vec![(
            0,
            ItemAction::Vault(VaultAction::JournalAppend {
                date: Some("2026-01-02".into()),
                text: "Walked.".into(),
            }),
        )];
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        run_actions(vault.clone(), 1, items, "kimun/m".into(), tx).await;
        let (_, mut results) = done(&mut rx).await;
        let done = results.remove(0).1.unwrap();
        let (_, entry) = vault.journal_entry_path(Some("2026-01-02")).unwrap();
        assert_eq!(done.saved, Some(entry.clone()));
        assert_eq!(
            done.effect.changes,
            vec![kimun_core::NoteChange::Written(entry)]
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
            pasted: Vec::new(),
            history: vec![("old q".into(), "old a".into())],
            turn_id: 1,
            lint,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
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
            &[],
            Some(&context),
            None,
            None,
            &[],
            Limits::CHAT,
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
            pasted: Vec::new(),
            history: vec![],
            turn_id: 5,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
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
            pasted: Vec::new(),
            history: vec![],
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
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
                0,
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

    /// A model that calls `propose_action` once for each of `proposals` in
    /// its first round, then answers `I will add it to the wiki.`. Any later
    /// call (an ingest follow-up) gets the exhausted text.
    fn proposing(proposals: Vec<serde_json::Value>) -> Arc<ScriptedLlm> {
        let calls = proposals
            .into_iter()
            .enumerate()
            .map(|(i, args)| {
                crate::agent::llm::ModelToolCall::new(
                    format!("c{i}"),
                    crate::agent::tools::PROPOSE_TOOL,
                    args,
                )
            })
            .collect();
        Arc::new(ScriptedLlm::new(vec![
            Script::Reply(
                crate::agent::llm::ModelReply::Calls {
                    text: String::new(),
                    calls,
                },
                crate::agent::llm::Usage::default(),
            ),
            Script::Reply(
                crate::agent::llm::ModelReply::Text("I will add it to the wiki.".into()),
                crate::agent::llm::Usage::default(),
            ),
        ]))
    }

    fn ingest_note(path: &str) -> serde_json::Value {
        serde_json::json!({"kind": "ingest_note", "path": path})
    }

    /// The text of every tool result the model got back, in order.
    fn tool_results(llm: &ScriptedLlm) -> Vec<String> {
        llm.seen_chats()
            .last()
            .map(|chat| {
                chat.messages
                    .iter()
                    .filter_map(|m| match m {
                        crate::agent::llm::ChatMessage::ToolResult { text, .. } => {
                            Some(text.clone())
                        }
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Run one question job on `vault` with `llm` and return its answer.
    async fn ask_question(
        vault: &Arc<NoteVault>,
        llm: Arc<ScriptedLlm>,
        question: &str,
    ) -> (AskData, Vec<AppMessage>) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        ask(AskJob {
            engine: agent(vault, llm),
            vault: Some(vault.clone()),
            slot: Arc::default(),
            question: question.into(),
            pasted: Vec::new(),
            history: vec![],
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
            tx,
        })
        .await;
        let mut rest = Vec::new();
        let mut answer = None;
        while let Ok(message) = rx.try_recv() {
            match message {
                AppMessage::Ask(data @ AskData::AnswerReady { .. }) if answer.is_none() => {
                    answer = Some(data)
                }
                other => rest.push(other),
            }
        }
        (answer.expect("an answer"), rest)
    }

    /// "Add this note to the wiki" gives the first card of an ingest, the
    /// same card `ingest <path>` makes. Confirm copies the note into the
    /// sources folder and the follow-up turn starts on its own. The note
    /// itself is never changed, and the undo of the card removes only the
    /// copy.
    #[tokio::test]
    async fn add_this_note_to_the_wiki_proposes_an_ingest_card() {
        use crate::ask::session;
        let vault = wiki_vault().await;
        let note = np("notes/bees");
        let original = "# Bees\n\nBees make honey.\n";
        vault.create_note(&note, original).await.unwrap();
        let llm = proposing(vec![ingest_note("notes/bees.md")]);
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "add this note to the wiki: notes/bees".into(),
            Vec::new(),
        );
        let Some(AppMessage::Ask(AskData::AnswerReady {
            turn_id,
            result,
            actions,
            review,
            usage,
            coverage,
        })) = rx.recv().await
        else {
            panic!("expected AnswerReady");
        };
        let (answer, sources) = result.expect("an answer");
        assert!(thread.complete_with_review(turn_id, answer, sources, actions, &review, usage));
        thread.set_coverage(turn_id, coverage.map(|c| *c));

        let turn = &thread.turns()[0];
        assert!(
            turn.pending_ingest.is_some_and(|p| p.wiki),
            "a follow-up waits"
        );
        let group = turn.actions.as_ref().expect("a card");
        assert_eq!(group.items.len(), 1);
        assert_eq!(group.dropped, 0);
        let item = &group.items[0];
        assert_eq!(
            item.action,
            ItemAction::Client(ClientStep::CopyToSources { from: note.clone() })
        );
        assert_eq!(item.label, "Add notes/bees to the wiki as a source");
        assert_eq!(item.zone, Some(kimun_core::Zone::Sources));
        assert!(
            item.row_text().ends_with("in sources"),
            "{}",
            item.row_text()
        );

        session::confirm_group(&mut thread, Some(&vault), id, &tx);
        let Some(AppMessage::Ask(AskData::ActionsDone {
            turn_id,
            results,
            record,
        })) = rx.recv().await
        else {
            panic!("expected ActionsDone");
        };
        let saved = results[0].1.as_ref().unwrap().saved.clone().unwrap();
        assert!(
            saved.to_bare_string().starts_with("/wiki/sources/"),
            "{saved}"
        );
        let started = session::actions_done(
            &mut thread,
            Some(&engine),
            Some(&vault),
            turn_id,
            results,
            record,
            &tx,
        );
        assert!(started, "the follow-up starts on its own");
        assert_eq!(thread.turns().len(), 2);
        assert_eq!(
            thread.selected().unwrap().question,
            crate::ask::ingest::follow_up_title(&saved, true, false)
        );
        assert_eq!(thread.selected().unwrap().ingest_path, Some(saved.clone()));
        // The follow-up reads the copy, like `ingest <path>`.
        loop {
            match rx.recv().await {
                Some(AppMessage::Ask(AskData::AnswerReady { turn_id, .. })) if turn_id != id => {
                    break;
                }
                Some(_) => {}
                None => panic!("no follow-up answer"),
            }
        }
        let last = llm.prompts().last().cloned().unwrap();
        assert!(last.contains("Bees make honey."), "{last}");
        assert!(last.contains(&format!("Source path: {saved}")), "{last}");
        assert_eq!(vault.get_note_text(&note).await.unwrap(), original);

        // The card recorded the copy: its undo removes the copy only.
        assert!(thread.can_undo(id));
        session::undo_group(&mut thread, Some(&vault), id, &tx);
        loop {
            match rx.recv().await {
                Some(AppMessage::Ask(AskData::UndoDone { result, .. })) => {
                    assert_eq!(result.unwrap().removed, vec![saved.clone()]);
                    break;
                }
                Some(_) => {}
                None => panic!("no undo"),
            }
        }
        assert!(!vault.exists(&saved).await);
        assert_eq!(vault.get_note_text(&note).await.unwrap(), original);
    }

    /// A note in the sources folder needs no copy: as with `ingest <path>`,
    /// the follow-up starts at once and no card asks first. The job sends
    /// the same `IngestStart` as `ingest <path>`, for the same turn, and no
    /// answer of its own.
    #[tokio::test]
    async fn ingest_note_for_a_note_already_in_sources_starts_at_once() {
        let vault = wiki_vault().await;
        let source = np("wiki/sources/wasps");
        vault
            .create_note(&source, "# Wasps\n\nWasps sting.\n")
            .await
            .unwrap();
        let before = vault.get_note_text(&source).await.unwrap();
        let llm = proposing(vec![ingest_note("wiki/sources/wasps.md")]);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        ask(AskJob {
            engine: agent(&vault, llm.clone()),
            vault: Some(vault.clone()),
            slot: Arc::default(),
            question: "add wasps to the wiki".into(),
            pasted: Vec::new(),
            history: vec![],
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
            tx,
        })
        .await;
        let Ok(AppMessage::Ask(AskData::IngestStart { turn_id, start })) = rx.try_recv() else {
            panic!("expected IngestStart");
        };
        assert_eq!(turn_id, 1);
        match start {
            Ok(IngestStart::Now { path, wiki }) => assert_eq!((path, wiki), (source.clone(), true)),
            other => panic!("expected Now: {other:?}"),
        }
        assert!(rx.try_recv().is_err(), "no answer of its own");
        let sources = vault
            .get_notes(&VaultPath::new("wiki/sources"), false)
            .await
            .unwrap();
        assert_eq!(sources.len(), 1, "nothing was copied: {sources:?}");
        assert_eq!(vault.get_note_text(&source).await.unwrap(), before);
    }

    #[tokio::test]
    async fn ingest_note_of_a_missing_note_gets_an_error_result() {
        let vault = wiki_vault().await;
        let llm = proposing(vec![ingest_note("notes/nope.md")]);
        let (data, _) = ask_question(&vault, llm.clone(), "add nope to the wiki").await;
        let results = tool_results(&llm);
        assert!(
            results
                .iter()
                .any(|r| r.contains("no note at `notes/nope.md`")),
            "{results:?}"
        );
        assert!(
            !results
                .iter()
                .any(|r| r.contains(crate::agent::tools::QUEUED_RESULT)),
            "{results:?}"
        );
        let AskData::AnswerReady { actions, .. } = data else {
            panic!()
        };
        assert!(actions.is_none(), "nothing queued: {actions:?}");
    }

    /// One ingest at a time: the second `ingest_note` of an answer is
    /// dropped, and so is any other change proposed with it. Both count in
    /// the hidden line.
    #[tokio::test]
    async fn a_second_ingest_note_in_one_answer_is_dropped_and_counted() {
        let vault = wiki_vault().await;
        for name in ["notes/a", "notes/b"] {
            vault.create_note(&np(name), "# T\n\nbody\n").await.unwrap();
        }
        let llm = proposing(vec![
            ingest_note("notes/a.md"),
            ingest_note("notes/b.md"),
            serde_json::json!({"kind": "create_note", "path": "wiki/a.md", "text": "# A\n"}),
        ]);
        let (data, _) = ask_question(&vault, llm, "add a and b to the wiki").await;
        let AskData::AnswerReady {
            actions: Some(group),
            ..
        } = data
        else {
            panic!("expected a card")
        };
        assert_eq!(group.items.len(), 1);
        assert_eq!(
            group.items[0].action,
            ItemAction::Client(ClientStep::CopyToSources {
                from: np("notes/a")
            })
        );
        assert_eq!(group.dropped, 2);
    }

    #[tokio::test]
    async fn ingest_note_is_not_offered_in_a_plain_vault() {
        let vault = temp_vault("ask_jobs").await;
        vault.create_note(&np("notes/a"), "# A\n").await.unwrap();
        let llm = proposing(vec![ingest_note("notes/a.md")]);
        let (data, _) = ask_question(&vault, llm.clone(), "add a to the wiki").await;
        let system = llm.systems()[0].clone();
        assert!(!system.contains("ingest_note"), "{system}");
        let results = tool_results(&llm);
        assert!(
            results.iter().any(|r| r.contains("ingest_note")),
            "the call is refused: {results:?}"
        );
        let AskData::AnswerReady { actions, .. } = data else {
            panic!()
        };
        assert!(actions.is_none(), "{actions:?}");
    }

    // ── A vault with no wiki declaration (spec Q13) ────────────────────────

    /// The kinds of `propose_action` in the first call `llm` saw, with the
    /// tool's description and schema as text.
    fn offered_kinds(llm: &ScriptedLlm) -> (Vec<String>, String) {
        let chat = &llm.seen_chats()[0];
        let propose = chat
            .specs
            .iter()
            .find(|s| s.name == crate::agent::tools::PROPOSE_TOOL)
            .expect("propose_action is offered");
        let kinds = propose.schema["properties"]["kind"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap().to_string())
            .collect();
        (kinds, format!("{} {}", propose.description, propose.schema))
    }

    fn universal_kinds() -> Vec<&'static str> {
        Proposal::KINDS
            .into_iter()
            .filter(|k| !Proposal::kind_needs_wiki(k))
            .collect()
    }

    #[tokio::test]
    async fn plain_vault_is_offered_every_universal_kind_and_no_wiki_kind() {
        let (_dir, vault) = dir_vault().await;
        vault.create_note(&np("notes/a"), "# A\n").await.unwrap();
        let llm = fake_llm("ok");
        ask_question(&vault, llm.clone(), "tidy my notes").await;
        let (kinds, tool_text) = offered_kinds(&llm);
        assert_eq!(kinds, universal_kinds());
        let system = &llm.systems()[0];
        for kind in Proposal::WIKI_ONLY_KINDS {
            assert!(!tool_text.contains(kind), "{kind} in the tool: {tool_text}");
            assert!(!system.contains(kind), "{kind} in the prompt: {system}");
        }

        // A question in a vault with a wiki is offered every kind.
        let wiki = wiki_vault().await;
        let llm = fake_llm("ok");
        ask_question(&wiki, llm.clone(), "tidy my notes").await;
        let (kinds, _) = offered_kinds(&llm);
        assert_eq!(kinds, Proposal::KINDS.to_vec());
    }

    #[tokio::test]
    async fn a_wiki_only_kind_in_a_plain_vault_gets_an_error_result() {
        let (_dir, vault) = dir_vault().await;
        let llm = proposing(vec![
            serde_json::json!({"kind": "add_log_entry", "text": "Did things."}),
            serde_json::json!({"kind": "stamp_sources"}),
            serde_json::json!({"kind": "create_note", "path": "notes/kept.md", "text": "# Kept\n"}),
        ]);
        let (data, _) = ask_question(&vault, llm.clone(), "log what you did").await;
        let results = tool_results(&llm);
        let refused: Vec<&String> = results
            .iter()
            .filter(|r| r.contains("needs a wiki"))
            .collect();
        assert_eq!(refused.len(), 2, "{results:?}");
        assert!(refused[0].contains("add_log_entry"), "{refused:?}");
        let AskData::AnswerReady {
            actions: Some(group),
            ..
        } = data
        else {
            panic!("expected a card")
        };
        // Only the create was queued; nothing was dropped behind the scenes.
        assert_eq!(group.items.len(), 1);
        assert_eq!(group.dropped, 0);
    }

    /// One proposal of each universal kind, on the notes the test writes:
    /// `notes/a` (with tags), `notes/b`, `notes/c` and `notes/old`.
    fn universal_proposal(kind: &str, hash_b: &str, hash_c: &str) -> Proposal {
        let s = |v: &str| v.to_string();
        match kind {
            "create_note" => Proposal::CreateNote {
                path: s("notes/new"),
                text: s("# New\n\nFresh text.\n"),
                zone: None,
                source: Some(s("pasted")),
                checked_for_duplicates: false,
            },
            "append_note" => Proposal::AppendNote {
                path: s("notes/new"),
                text: s("More text."),
                zone: None,
            },
            "rename_note" => Proposal::RenameNote {
                from: s("notes/old"),
                to: s("notes/renamed"),
            },
            "set_property" => Proposal::SetProperty {
                path: s("notes/a"),
                key: s("status"),
                value: s("draft"),
            },
            "remove_property" => Proposal::RemoveProperty {
                path: s("notes/a"),
                key: s("tags"),
            },
            "revise_note" => Proposal::ReviseNote {
                path: s("notes/a"),
                old: s("Alpha line."),
                new: s("Alpha line, revised."),
            },
            "add_to_list" => Proposal::AddToList {
                path: s("notes/a"),
                key: s("aliases"),
                item: s("first"),
            },
            "overwrite_note" => Proposal::OverwriteNote {
                path: s("notes/b"),
                text: s("# B\n\nAll new.\n"),
                expected_hash: s(hash_b),
            },
            "delete_note" => Proposal::DeleteNote {
                path: s("notes/c"),
                expected_hash: s(hash_c),
            },
            "journal_append" => Proposal::JournalAppend {
                date: None,
                text: s("Met Ana."),
            },
            other => panic!("no universal proposal for {other}: add one"),
        }
    }

    /// A card of every universal kind in a vault with no wiki: no row, hint
    /// or line says wiki or source, before or after it runs, and every
    /// action runs.
    #[tokio::test]
    async fn plain_vault_cards_have_no_wiki_wording() {
        let (_dir, vault) = dir_vault().await;
        let b_text = "# B\n\nBeta.\n";
        let c_text = "# C\n\nGamma.\n";
        vault
            .create_note(&np("notes/a"), "---\ntags: [x]\n---\n# A\n\nAlpha line.\n")
            .await
            .unwrap();
        vault.create_note(&np("notes/b"), b_text).await.unwrap();
        vault.create_note(&np("notes/c"), c_text).await.unwrap();
        vault
            .create_note(&np("notes/old"), "# Old\n")
            .await
            .unwrap();
        let (hash_b, hash_c) = (
            kimun_core::note_text_hash(b_text),
            kimun_core::note_text_hash(c_text),
        );
        let proposals: Vec<Proposal> = universal_kinds()
            .into_iter()
            .map(|kind| universal_proposal(kind, &hash_b, &hash_c))
            .collect();
        let mut group = ActionGroup::from_proposals(proposals, 1).unwrap();
        assert_eq!(group.items.len(), universal_kinds().len());
        prepare_zones(&mut group, &vault).await;
        super::super::diff::prepare_diffs(&mut group, &vault).await;
        // The delete starts unticked: tick it so every kind runs.
        for item in &mut group.items {
            item.ticked = true;
        }

        let words = |group: &ActionGroup| -> Vec<String> {
            let mut all: Vec<String> = Vec::new();
            for item in &group.items {
                all.push(item.label.clone());
                all.push(item.row_text());
                all.extend(item.switch_text().map(str::to_string));
            }
            all.extend(group.delete_hint().map(str::to_string));
            all.extend(group.switch_hint().map(str::to_string));
            all.push(super::super::actions::hidden_note(group.dropped));
            all
        };
        let assert_plain = |all: Vec<String>| {
            for text in all {
                let lower = text.to_lowercase();
                assert!(
                    !lower.contains("wiki") && !lower.contains("source"),
                    "{text}"
                );
            }
        };
        assert_plain(words(&group));

        let items = group.begin().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        run_actions(vault.clone(), 1, items, group.generated_by.clone(), tx).await;
        let (_, results) = done(&mut rx).await;
        assert_eq!(results.len(), universal_kinds().len());
        for (index, result) in &results {
            assert!(result.is_ok(), "item {index}: {result:?}");
        }
        group.finish(results);
        assert_plain(words(&group));
        assert!(
            vault
                .get_note_text(&np("notes/a"))
                .await
                .unwrap()
                .contains("Alpha line, revised.")
        );
        assert!(!vault.exists(&np("notes/c")).await);
    }

    /// `ingest <URL>` in a vault with no wiki: the follow-up may revise a
    /// note, not only create a summary, and the card runs. The summary
    /// records the page's address and the day.
    #[tokio::test]
    async fn a_plain_vault_ingest_follow_up_can_revise_a_note_and_it_runs() {
        let (_dir, vault) = dir_vault().await;
        let url = "https://a.example/bees";
        let page = np("inbox/bee-page");
        vault
            .create_note(
                &page,
                &format!("---\nsource_url: {url}\n---\n# Bee page\n\nBees make wax.\n"),
            )
            .await
            .unwrap();
        let bees = np("notes/bees");
        vault
            .create_note(&bees, "# Bees\n\nBees make honey.\n")
            .await
            .unwrap();
        let llm = proposing(vec![
            serde_json::json!({"kind": "create_note", "path": "notes/bee-page-summary.md", "text": "# Bee page\n\nBees make wax. [[bee-page]]\n"}),
            serde_json::json!({"kind": "revise_note", "path": "notes/bees.md", "old": "Bees make honey.", "new": "Bees make honey and wax."}),
        ]);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let job = AskJob {
            engine: agent(&vault, llm.clone()),
            vault: Some(vault.clone()),
            slot: Arc::default(),
            question: String::new(),
            pasted: Vec::new(),
            history: vec![],
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
            tx: tx.clone(),
        };
        ask_ingest(job, page.clone(), 0).await;
        let Some(AppMessage::Ask(AskData::AnswerReady {
            actions: Some(mut group),
            ..
        })) = rx.recv().await
        else {
            panic!("expected a card")
        };
        let system = &llm.systems()[0];
        assert!(system.contains("revise_note"), "{system}");
        for kind in Proposal::WIKI_ONLY_KINDS {
            assert!(!system.contains(kind), "{kind} in the prompt");
        }
        assert_eq!(group.items.len(), 2, "{:?}", group.items);

        let items = group.begin().unwrap();
        run_actions(vault.clone(), 1, items, group.generated_by.clone(), tx).await;
        let (_, results) = done(&mut rx).await;
        assert!(results.iter().all(|(_, r)| r.is_ok()), "{results:?}");
        assert_eq!(
            vault.get_note_text(&bees).await.unwrap(),
            "# Bees\n\nBees make honey and wax.\n"
        );
        let summary = np("notes/bee-page-summary");
        assert_eq!(
            vault
                .get_property(&summary, kimun_core::SOURCE_PROPERTY)
                .await
                .unwrap()
                .flatten(),
            Some(kimun_core::note::PropertyValue::Text(url.into()))
        );
        assert!(matches!(
            vault
                .get_property(&summary, kimun_core::SOURCE_DATE_PROPERTY)
                .await
                .unwrap()
                .flatten(),
            Some(kimun_core::note::PropertyValue::Date(_))
        ));
    }

    /// A note made from a pasted block records `source: pasted` and the day
    /// of the confirm, in a plain vault and in the general zone of a wiki.
    #[tokio::test]
    async fn a_create_from_pasted_text_carries_source_pasted_and_the_date() {
        let (_dir, plain) = dir_vault().await;
        let wiki = wiki_vault().await;
        for vault in [plain, wiki] {
            // The duplicate check needs a search for the new note first.
            let llm = in_rounds(vec![vec![
                search_for("from paste"),
                (
                    crate::agent::tools::PROPOSE_TOOL,
                    serde_json::json!({
                        "kind": "create_note", "path": "notes/from-paste.md",
                        "text": "# From paste\n\nA summary.\n", "zone": "general",
                        "source": "pasted"
                    }),
                ),
            ]]);
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            ask(AskJob {
                engine: agent(&vault, llm.clone()),
                vault: Some(vault.clone()),
                slot: Arc::default(),
                question: "create a note summarizing this".into(),
                pasted: vec!["Bees make wax and honey.".into()],
                history: vec![],
                turn_id: 1,
                lint: LintMode::Off,
                ingest: None,
                results: None,
                limits: Limits::CHAT,
                tx: tx.clone(),
            })
            .await;
            let Some(AppMessage::Ask(AskData::AnswerReady {
                actions: Some(mut group),
                ..
            })) = rx.recv().await
            else {
                panic!("expected a card")
            };
            assert!(
                llm.seen_chats()[0]
                    .messages
                    .iter()
                    .any(|m| format!("{m:?}").contains("Bees make wax and honey.")),
                "the pasted text reached the model"
            );
            let before = chrono::Local::now().date_naive();
            let items = group.begin().unwrap();
            run_actions(vault.clone(), 1, items, group.generated_by.clone(), tx).await;
            let after = chrono::Local::now().date_naive();
            let (_, results) = done(&mut rx).await;
            assert!(results.iter().all(|(_, r)| r.is_ok()), "{results:?}");
            let note = np("notes/from-paste");
            assert_eq!(
                vault
                    .get_property(&note, kimun_core::SOURCE_PROPERTY)
                    .await
                    .unwrap()
                    .flatten(),
                Some(kimun_core::note::PropertyValue::Text("pasted".into()))
            );
            let Some(kimun_core::note::PropertyValue::Date(date)) = vault
                .get_property(&note, kimun_core::SOURCE_DATE_PROPERTY)
                .await
                .unwrap()
                .flatten()
            else {
                panic!("source_date is missing")
            };
            assert!(
                [before, after]
                    .iter()
                    .any(|d| d.to_string() == date.to_string()),
                "{date:?}"
            );
        }
    }

    /// A note ingested in a plain vault has no address: the summary names
    /// the note's path.
    #[tokio::test]
    async fn an_ingest_of_a_note_records_the_note_path_as_the_source() {
        let (_dir, vault) = dir_vault().await;
        let from = np("notes/idea");
        vault
            .create_note(&from, "# Idea\n\nClover.\n")
            .await
            .unwrap();
        let llm = proposing(vec![serde_json::json!(
            {"kind": "create_note", "path": "notes/idea-summary.md", "text": "# Idea summary\n"}
        )]);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let job = AskJob {
            engine: agent(&vault, llm),
            vault: Some(vault.clone()),
            slot: Arc::default(),
            question: String::new(),
            pasted: Vec::new(),
            history: vec![],
            turn_id: 1,
            lint: LintMode::Off,
            ingest: None,
            results: None,
            limits: Limits::CHAT,
            tx,
        };
        ask_ingest(job, from.clone(), 0).await;
        let Some(AppMessage::Ask(AskData::AnswerReady {
            actions: Some(group),
            ..
        })) = rx.recv().await
        else {
            panic!("expected a card")
        };
        let ItemAction::Vault(VaultAction::CreateNote { source, .. }) = &group.items[0].action
        else {
            panic!("{:?}", group.items[0].action)
        };
        assert_eq!(source.as_deref(), Some(from.to_string().as_str()));
    }

    // ── A file from outside the vault ──────────────────────────────────────

    /// A folder outside the vault with the file `name` holding `bytes`.
    fn host_file(name: &str, bytes: &[u8]) -> (tempfile::TempDir, kimun_core::system::SystemPath) {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join(name);
        std::fs::write(&file, bytes).unwrap();
        (dir, crate::test_support::sys(&file))
    }

    /// What a typed `ingest <arg>` did, run through its card to the end.
    struct TypedIngest {
        thread: Thread,
        /// The step of the first card, `None` when the start failed.
        step: Option<ClientStep>,
        label: Option<String>,
        /// The note the card saved.
        saved: Option<VaultPath>,
        /// The coverage line of the follow-up answer.
        coverage: Option<String>,
    }

    /// Type `typed` in the composer, confirm the first card, and wait for
    /// the follow-up answer. A start that fails stops at the start turn.
    async fn typed_ingest(
        vault: &Arc<NoteVault>,
        llm: Arc<ScriptedLlm>,
        typed: &str,
    ) -> TypedIngest {
        use crate::ask::session;
        let engine = agent(vault, llm);
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        assert_eq!(
            session::start_typed(&mut thread, Some(&engine), Some(vault), typed, &tx),
            session::Typed::Ingest(true)
        );
        let Some(AppMessage::Ask(AskData::IngestStart { turn_id, start })) = rx.recv().await else {
            panic!("expected IngestStart");
        };
        session::handle_ingest_start(&mut thread, Some(&engine), Some(vault), turn_id, start, &tx);
        let Some(item) = thread.turns()[0]
            .actions
            .as_ref()
            .map(|g| g.items[0].clone())
        else {
            return TypedIngest {
                thread,
                step: None,
                label: None,
                saved: None,
                coverage: None,
            };
        };
        let ItemAction::Client(step) = item.action else {
            panic!("a client step: {:?}", item.action);
        };
        session::confirm_group(&mut thread, Some(vault), turn_id, &tx);
        let Some(AppMessage::Ask(AskData::ActionsDone {
            turn_id,
            results,
            record,
        })) = rx.recv().await
        else {
            panic!("expected ActionsDone");
        };
        let saved = results[0].1.as_ref().expect("the card ran").saved.clone();
        assert!(session::actions_done(
            &mut thread,
            Some(&engine),
            Some(vault),
            turn_id,
            results,
            record,
            &tx
        ));
        let coverage = loop {
            match rx.recv().await {
                Some(AppMessage::Ask(AskData::AnswerReady {
                    turn_id: id,
                    coverage,
                    ..
                })) if id != turn_id => break coverage,
                Some(_) => {}
                None => panic!("no follow-up answer"),
            }
        };
        TypedIngest {
            thread,
            step: Some(step),
            label: Some(item.label),
            saved,
            coverage: coverage.map(|c| c.line),
        }
    }

    /// `ingest <file>` in a wiki vault: the card saves the file's text as a
    /// stamped source named from the file, and the follow-up reads it. A
    /// long file shows how much the model read; a short one shows nothing.
    #[tokio::test]
    async fn ingest_of_a_text_file_reads_its_text_and_reports_coverage() {
        let vault = wiki_vault().await;
        let text = format!("Bees dance.\n{}", "b".repeat(40_000));
        let (_dir, file) = host_file("bee-notes.txt", text.as_bytes());
        let llm = fake_llm("ok");
        let ran = typed_ingest(&vault, llm.clone(), &format!("ingest {file}")).await;
        assert_eq!(
            ran.step,
            Some(ClientStep::SaveFileSource {
                name: "bee-notes.txt".into(),
                text: text.clone(),
            })
        );
        assert_eq!(ran.label.as_deref(), Some("Save bee-notes.txt as a source"));
        assert_eq!(ran.thread.turns()[0].question, "Ingest bee-notes.txt");
        let saved = ran.saved.expect("a saved source");
        assert!(
            saved.to_bare_string().starts_with("/wiki/sources/"),
            "{saved}"
        );
        assert!(saved.get_clean_name().ends_with("-bee-notes"), "{saved}");
        let note = vault.get_note_text(&saved).await.unwrap();
        assert!(note.contains("source_url: bee-notes.txt"), "{note}");
        assert!(note.contains("content_hash:"), "{note}");
        assert!(llm.prompts().last().unwrap().contains("Bees dance."));
        // The model reads the saved source, frontmatter included, in parts:
        // the line names the first part of that text.
        let whole = note.chars().count();
        let parts = split_source(&IngestSource {
            text: note,
            ..IngestSource::default()
        });
        assert_eq!(ran.coverage, parts[0].coverage_line());
        // About 40,200 characters: two parts, the first full. The blank
        // line after the frontmatter and heading makes no tiny first part.
        assert!(whole > 40_000 && whole < 60_000, "{whole}");
        assert_eq!(ran.coverage.as_deref(), Some("Part 1 of 2"));
        assert_eq!(
            parts[0].text.chars().count(),
            crate::agent::context::MAX_SOURCE_CHARS
        );

        let (_short_dir, short) = host_file("short.md", b"# Hive\n\nWax.\n");
        let ran = typed_ingest(&vault, fake_llm("ok"), &format!("ingest {short}")).await;
        assert_eq!(ran.coverage, None);
        let saved = ran.saved.unwrap();
        assert!(saved.get_clean_name().ends_with("-hive"), "{saved}");
    }

    /// A PDF is not read: the start turn says so, with no card and no
    /// model call.
    #[tokio::test]
    async fn ingest_of_a_pdf_shows_the_unsupported_message() {
        let vault = wiki_vault().await;
        let (_dir, file) = host_file("paper.pdf", b"%PDF-1.7\n");
        let llm = fake_llm("ok");
        let ran = typed_ingest(&vault, llm.clone(), &format!("ingest {file}")).await;
        assert_eq!(ran.step, None);
        let turn = &ran.thread.turns()[0];
        let crate::ask::TurnStatus::Error(message) = &turn.status else {
            panic!("the start turn failed");
        };
        assert_eq!(
            message,
            "Ask reads text and Markdown files only. Add the text to a note, or paste it into the message."
        );
        assert!(llm.prompts().is_empty());
    }

    /// A path that names a note in the vault is that note, even when it
    /// is written like a path on this computer.
    #[tokio::test]
    async fn a_path_that_is_a_vault_note_is_still_a_note() {
        let vault = wiki_vault().await;
        let note = np("notes/idea");
        vault
            .create_note(&note, "# Idea\n\nClover.\n")
            .await
            .unwrap();
        let ran = typed_ingest(&vault, fake_llm("ok"), "ingest /notes/idea").await;
        assert_eq!(
            ran.step,
            Some(ClientStep::CopyToSources {
                from: VaultPath::note_path_from("/notes/idea")
            })
        );
    }

    /// The prompt names the file, never the folder it sits in on this
    /// computer: not in the source, not in the history, not anywhere.
    #[tokio::test]
    async fn the_host_path_never_reaches_the_prompt() {
        for wiki in [true, false] {
            let (_vault_dir, vault) = if wiki {
                wiki_dir_vault().await
            } else {
                dir_vault().await
            };
            let (dir, file) = host_file("private-plan.md", b"# Plan\n\nPlant clover.\n");
            let llm = fake_llm("ok");
            let ran = typed_ingest(&vault, llm.clone(), &format!("ingest {file}")).await;
            assert!(ran.saved.is_some());
            let folder = dir.path().to_string_lossy().to_string();
            let prompts = llm.prompts();
            assert!(!prompts.is_empty());
            for text in prompts.iter().chain(llm.systems().iter()) {
                assert!(!text.contains(&folder), "{folder} in {text}");
                assert!(text.contains("Plant clover."), "{text}");
            }
            for chat in llm.seen_chats() {
                for message in &chat.messages {
                    let text = format!("{message:?}");
                    assert!(!text.contains(&folder), "{folder} in {text}");
                }
            }
            for (question, _) in ran.thread.history() {
                assert!(!question.contains(&folder), "{question}");
            }
        }
    }

    /// A path pasted with a backslash before each space (macOS Terminal,
    /// iTerm2) is an ingest, never a question: an existing file is read,
    /// and a missing one fails the start turn. Either way the folders of
    /// the path never reach the model.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_escaped_space_paste_is_an_ingest_and_never_reaches_the_model() {
        let vault = wiki_vault().await;
        let (dir, file) = host_file("My plan.md", b"# Plan\n\nPlant clover.\n");
        let escaped = file.to_string().replace(' ', "\\ ");
        let llm = fake_llm("ok");
        let ran = typed_ingest(&vault, llm.clone(), &format!("ingest {escaped}")).await;
        assert!(ran.saved.is_some(), "the file was read");
        let folder = dir.path().to_string_lossy().to_string();
        for text in llm.prompts().iter().chain(llm.systems().iter()) {
            assert!(!text.contains(&folder), "{folder} in {text}");
        }

        let llm = fake_llm("ok");
        let missing = "/private/secret\\ folder/My\\ plan.txt";
        let ran = typed_ingest(&vault, llm.clone(), &format!("ingest {missing}")).await;
        let crate::ask::TurnStatus::Error(message) = &ran.thread.turns()[0].status else {
            panic!("the start turn failed");
        };
        assert_eq!(
            message,
            "I cannot find that note or file: /private/secret folder/My plan.txt"
        );
        assert!(llm.prompts().is_empty(), "no provider call");
        assert!(llm.seen_chats().is_empty(), "no provider call");
    }

    /// `ingest <file>` in a vault with no wiki: the card saves the text as
    /// a note in the inbox that records the file name and the day.
    #[tokio::test]
    async fn a_plain_vault_file_ingest_saves_an_inbox_note_with_source_and_date() {
        let (_vault_dir, vault) = dir_vault().await;
        let (_dir, file) = host_file("Bee notes.txt", b"Bees dance.\n");
        let ran = typed_ingest(&vault, fake_llm("ok"), &format!("ingest \"{file}\"")).await;
        let inbox = vault.inbox_path().clone();
        assert_eq!(
            ran.step,
            Some(ClientStep::SaveFileNote {
                name: "Bee notes.txt".into(),
                text: "Bees dance.\n".into(),
                folder: inbox.clone(),
            })
        );
        assert_eq!(
            ran.label,
            Some(format!(
                "Save Bee notes.txt as a note in {}",
                inbox.to_bare_string()
            ))
        );
        let saved = ran.saved.expect("a saved note");
        assert_eq!(saved, inbox.append(&np("bee-notes")));
        assert_eq!(
            vault
                .get_property(&saved, kimun_core::SOURCE_PROPERTY)
                .await
                .unwrap()
                .flatten(),
            Some(kimun_core::note::PropertyValue::Text(
                "Bee notes.txt".into()
            ))
        );
        assert!(matches!(
            vault
                .get_property(&saved, kimun_core::SOURCE_DATE_PROPERTY)
                .await
                .unwrap()
                .flatten(),
            Some(kimun_core::note::PropertyValue::Date(_))
        ));
        assert!(
            ran.thread
                .selected()
                .unwrap()
                .question
                .ends_with(": summary note"),
            "{}",
            ran.thread.selected().unwrap().question
        );
    }

    // ---- Continuations: the results of a confirmed group go back to the model.

    use crate::ask::actions::{GroupState, ItemState};

    type Rx = tokio::sync::mpsc::UnboundedReceiver<AppMessage>;

    /// One run of the model: it proposes `proposals`, then answers `text`.
    fn run_script(proposals: Vec<Proposal>, text: &str) -> Vec<Script> {
        let calls = proposals
            .iter()
            .enumerate()
            .map(|(i, p)| {
                crate::agent::llm::ModelToolCall::new(
                    format!("p{i}"),
                    crate::agent::tools::PROPOSE_TOOL,
                    serde_json::to_value(p).unwrap(),
                )
            })
            .collect();
        vec![
            Script::Reply(
                crate::agent::llm::ModelReply::Calls {
                    text: String::new(),
                    calls,
                },
                crate::agent::llm::Usage::default(),
            ),
            Script::Reply(
                crate::agent::llm::ModelReply::Text(text.into()),
                crate::agent::llm::Usage::default(),
            ),
        ]
    }

    fn create_p(path: &str, text: &str) -> Proposal {
        Proposal::CreateNote {
            path: path.into(),
            text: text.into(),
            zone: None,
            source: None,
            checked_for_duplicates: false,
        }
    }

    fn append_p(path: &str, text: &str) -> Proposal {
        Proposal::AppendNote {
            path: path.into(),
            text: text.into(),
            zone: None,
        }
    }

    /// Wait for the next answer and settle its turn in `thread`. Returns the
    /// id of the turn.
    async fn settle_answer(thread: &mut Thread, rx: &mut Rx) -> u64 {
        loop {
            match rx.recv().await {
                Some(AppMessage::Ask(AskData::AnswerReady {
                    turn_id,
                    result,
                    actions,
                    review,
                    usage,
                    coverage,
                })) => {
                    match result {
                        Ok((answer, sources)) => {
                            thread.complete_with_review(
                                turn_id, answer, sources, actions, &review, usage,
                            );
                        }
                        Err(e) => {
                            thread.fail(turn_id, e);
                        }
                    }
                    thread.set_coverage(turn_id, coverage.map(|c| *c));
                    return turn_id;
                }
                Some(_) => {}
                None => panic!("no answer"),
            }
        }
    }

    /// Confirm the group of turn `id`, wait for its run, and settle it the
    /// way both frontends do. Returns whether a turn was added.
    async fn confirm_and_settle(
        thread: &mut Thread,
        engine: &AskEngine,
        vault: &Arc<NoteVault>,
        id: u64,
        tx: &AppTx,
        rx: &mut Rx,
    ) -> bool {
        crate::ask::session::confirm_group(thread, Some(vault), id, tx);
        loop {
            match rx.recv().await {
                Some(AppMessage::Ask(AskData::ActionsDone {
                    turn_id,
                    results,
                    record,
                })) => {
                    assert_eq!(turn_id, id);
                    return crate::ask::session::actions_done(
                        thread,
                        Some(engine),
                        Some(vault),
                        turn_id,
                        results,
                        record,
                        tx,
                    );
                }
                Some(_) => {}
                None => panic!("no run"),
            }
        }
    }

    /// The last user message the model read.
    fn last_user(llm: &ScriptedLlm) -> String {
        llm.seen_chats()
            .last()
            .and_then(|chat| {
                chat.messages.iter().rev().find_map(|m| match m {
                    crate::agent::llm::ChatMessage::User(t) => Some(t.clone()),
                    _ => None,
                })
            })
            .expect("a user message")
    }

    /// The model creates a note; once the user confirmed it, a continuation
    /// turn tells the model what happened, and the model proposes the links
    /// to the new note as a new card. The continuation keeps the question.
    #[tokio::test]
    async fn a_continuation_turn_gets_the_results_of_the_last_group() {
        use crate::ask::session;
        let vault = temp_vault("continuation").await;
        let bees = np("notes/bees");
        vault.create_note(&bees, "# Bees\n").await.unwrap();
        let mut script = run_script(vec![create_p("notes/hive", "# Hive")], "I made the note.");
        script.extend(run_script(
            vec![append_p("notes/bees", "See [[hive]].")],
            "Now the link to it.",
        ));
        let llm = Arc::new(ScriptedLlm::new(script));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "make a hive note".into(),
            Vec::new(),
        );
        settle_answer(&mut thread, &mut rx).await;
        let first_chats = llm.chats();

        assert!(confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await);
        assert!(vault.exists(&np("notes/hive")).await);
        assert_eq!(thread.turns().len(), 2, "one continuation turn");
        let next = &thread.turns()[1];
        assert_eq!(next.question, session::CONTINUATION_TITLE);
        assert_eq!(next.continuations, 1);
        assert!(thread.can_undo(id), "the confirmed group keeps its Undo");
        let next_id = next.id;
        assert_eq!(settle_answer(&mut thread, &mut rx).await, next_id);

        let message = last_user(&llm);
        assert!(llm.chats() > first_chats);
        assert!(
            message.contains("Question: make a hive note"),
            "the continuation keeps the question: {message}"
        );
        assert!(
            message.contains(&format!(
                "Done: Create {}",
                np("notes/hive").to_bare_string()
            )),
            "{message}"
        );
        let turn = &thread.turns()[1];
        assert_eq!(turn.answer, "Now the link to it.");
        let group = turn.actions.as_ref().expect("a new card");
        assert_eq!(group.state, GroupState::Open);
        assert!(
            matches!(
                &group.items[0].action,
                ItemAction::Vault(VaultAction::AppendNote { .. })
            ),
            "{:?}",
            group.items[0].action
        );

        // Only the last confirmed group can be undone: confirming the new
        // card takes the Undo from the first one.
        confirm_and_settle(&mut thread, &engine, &vault, next_id, &tx, &mut rx).await;
        assert!(!thread.can_undo(id), "the first card lost its Undo");
        assert!(thread.can_undo(next_id), "the new card offers Undo");
        assert!(
            vault
                .get_note_text(&bees)
                .await
                .unwrap()
                .contains("[[hive]]")
        );
    }

    /// A failed item is reported with its message, and the items after it
    /// and the unticked ones as not run.
    #[tokio::test]
    async fn a_failed_item_is_reported_to_the_model() {
        use crate::ask::session;
        let vault = temp_vault("continuation").await;
        vault.create_note(&np("taken"), "x").await.unwrap();
        let llm = Arc::new(ScriptedLlm::new(Vec::new()));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = thread.ask("make three notes".into());
        let group = ActionGroup::from_proposals(
            vec![
                create_p("taken", "t"),
                create_p("later", "l"),
                create_p("skipped", "s"),
            ],
            0,
        );
        assert!(thread.complete(id, "Here they are.".into(), vec![], group));
        session::toggle_item(&mut thread, id, 2);

        assert!(confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await);
        settle_answer(&mut thread, &mut rx).await;
        let message = last_user(&llm);
        let failed = message
            .lines()
            .find(|l| l.starts_with("Failed: Create taken"))
            .unwrap_or_else(|| panic!("{message}"));
        let ItemState::Failed(reason) = &thread.turns()[0].actions.as_ref().unwrap().items[0].state
        else {
            panic!("the first item failed");
        };
        assert!(failed.ends_with(reason.as_str()), "{failed} / {reason}");
        assert!(message.contains("Not run: Create later"), "{message}");
        assert!(message.contains("Not run: Create skipped"), "{message}");
        assert!(!vault.exists(&np("later")).await);
    }

    /// A proposal of the continuation is a new card: nothing is written
    /// until the user confirms it, and no further turn starts on its own.
    #[tokio::test]
    async fn a_continuation_never_applies_anything_without_confirm() {
        use crate::ask::session;
        let vault = temp_vault("continuation").await;
        let mut script = run_script(vec![create_p("one", "1")], "First.");
        script.extend(run_script(vec![create_p("two", "2")], "Second."));
        let llm = Arc::new(ScriptedLlm::new(script));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "make notes".into(),
            Vec::new(),
        );
        settle_answer(&mut thread, &mut rx).await;
        confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await;
        settle_answer(&mut thread, &mut rx).await;

        let group = thread.turns()[1].actions.as_ref().expect("a card");
        assert_eq!(group.state, GroupState::Open);
        assert!(!vault.exists(&np("two")).await, "nothing written");
        // Give any stray job time to report, then check none did.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(
            rx.try_recv().is_err(),
            "no run and no answer without a confirm"
        );
        assert_eq!(thread.turns().len(), 2);
        assert!(!vault.exists(&np("two")).await);
    }

    /// Each confirmed group of a continuation starts the next one, up to
    /// three per user message. The fourth group runs, and no turn follows.
    /// A new question counts from zero again.
    #[tokio::test]
    async fn at_most_three_continuations_per_user_message() {
        use crate::agent::run::MAX_CONTINUATIONS;
        use crate::ask::session;
        let vault = temp_vault("continuation").await;
        let mut script = Vec::new();
        for n in 0..5 {
            script.extend(run_script(
                vec![create_p(&format!("n{n}"), "x")],
                &format!("Step {n}."),
            ));
        }
        let llm = Arc::new(ScriptedLlm::new(script));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut id = session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "make many notes".into(),
            Vec::new(),
        );
        settle_answer(&mut thread, &mut rx).await;
        for n in 1..=MAX_CONTINUATIONS {
            assert!(
                confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await,
                "continuation {n} starts"
            );
            id = settle_answer(&mut thread, &mut rx).await;
            assert_eq!(thread.turns().last().unwrap().continuations, n);
        }
        assert_eq!(thread.turns().len(), 1 + usize::from(MAX_CONTINUATIONS));
        assert!(
            !confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await,
            "no fourth continuation"
        );
        assert!(vault.exists(&np("n3")).await, "the last group still ran");
        assert_eq!(thread.turns().len(), 1 + usize::from(MAX_CONTINUATIONS));
        assert_eq!(thread.turns().last().unwrap().answer, "Step 3.");

        let fresh = session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "one more".into(),
            Vec::new(),
        );
        settle_answer(&mut thread, &mut rx).await;
        assert_eq!(thread.turns().last().unwrap().continuations, 0);
        assert!(confirm_and_settle(&mut thread, &engine, &vault, fresh, &tx, &mut rx).await);
    }

    /// A group with nothing ticked does not run, and a run with no result
    /// starts no continuation.
    #[tokio::test]
    async fn nothing_ran_starts_no_continuation() {
        use crate::ask::session;
        let vault = temp_vault("continuation").await;
        let llm = Arc::new(ScriptedLlm::new(Vec::new()));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = thread.ask("make a note".into());
        let group = ActionGroup::from_proposals(vec![create_p("one", "1")], 0);
        assert!(thread.complete(id, "Here.".into(), vec![], group));
        session::toggle_item(&mut thread, id, 0);
        session::confirm_group(&mut thread, Some(&vault), id, &tx);
        assert_eq!(
            thread.turns()[0].actions.as_ref().unwrap().state,
            GroupState::Open,
            "an unticked card does not run"
        );
        // A run that reports no result: nothing ran.
        session::toggle_item(&mut thread, id, 0);
        thread.group_mut(id).unwrap().begin().unwrap();
        assert!(!session::actions_done(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            Vec::new(),
            None,
            &tx,
        ));
        assert_eq!(thread.turns().len(), 1);
        assert_eq!(llm.chats(), 0);
        assert!(rx.try_recv().is_err());
    }

    /// A question asked while a continuation still thinks gets its own
    /// turn: each answer lands on the turn it belongs to, and the new
    /// question carries no results.
    #[tokio::test]
    async fn a_late_continuation_answer_lands_on_its_own_turn() {
        use crate::ask::session;
        let vault = temp_vault("continuation").await;
        let llm = Arc::new(ScriptedLlm::new(run_script(
            vec![create_p("one", "1")],
            "First.",
        )));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "make a note".into(),
            Vec::new(),
        );
        settle_answer(&mut thread, &mut rx).await;
        assert!(confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await);
        let next = thread.turns()[1].id;
        // The continuation has not answered yet: the user asks again.
        let fresh = session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "second question".into(),
            Vec::new(),
        );
        let mut landed = vec![
            settle_answer(&mut thread, &mut rx).await,
            settle_answer(&mut thread, &mut rx).await,
        ];
        landed.sort_unstable();
        assert_eq!(landed, vec![next, fresh]);
        let turns = thread.turns();
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[1].question, session::CONTINUATION_TITLE);
        assert_eq!(turns[1].continuations, 1);
        assert_eq!(turns[2].question, "second question");
        assert_eq!(turns[2].continuations, 0);
        assert!(turns[2].continuation.is_none());
        for turn in &turns[1..] {
            assert!(matches!(turn.status, crate::ask::TurnStatus::Done));
        }
        let prompts = llm.prompts();
        let asked = prompts
            .iter()
            .find(|p| p.contains("Question: second question"))
            .expect("the new question reached the model");
        assert!(!asked.contains("result list"), "{asked}");
        assert_eq!(
            turns[0].actions.as_ref().unwrap().state,
            GroupState::Finished
        );
    }

    /// A continuation that fails shows its error in its own turn, does not
    /// try again, and leaves the confirmed group as it was, Undo included.
    #[tokio::test]
    async fn a_failed_continuation_leaves_the_confirmed_group_alone() {
        use crate::ask::session;
        let vault = temp_vault("continuation").await;
        let mut script = run_script(vec![create_p("one", "1")], "First.");
        script.push(Script::Fail("the provider stopped".into()));
        let llm = Arc::new(ScriptedLlm::new(script).failing_asks());
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "make a note".into(),
            Vec::new(),
        );
        settle_answer(&mut thread, &mut rx).await;
        assert!(confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await);
        settle_answer(&mut thread, &mut rx).await;
        let chats = llm.chats();

        let next = &thread.turns()[1];
        assert!(
            matches!(&next.status, crate::ask::TurnStatus::Error(e) if e.contains("the provider stopped")),
            "the error shows in the continuation turn"
        );
        let group = thread.turns()[0].actions.as_ref().unwrap();
        assert_eq!(group.state, GroupState::Finished);
        assert_eq!(group.items[0].state, ItemState::Done);
        assert!(thread.can_undo(id), "the confirmed group keeps its Undo");
        assert!(vault.exists(&np("one")).await);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(rx.try_recv().is_err(), "no retry");
        assert_eq!(llm.chats(), chats);
        assert_eq!(thread.turns().len(), 2);
    }

    /// The first card of an ingest starts the ingest follow-up, not a
    /// continuation, and the follow-up's own group starts none either.
    #[tokio::test]
    async fn an_ingest_card_starts_its_follow_up_and_no_continuation() {
        use crate::ask::session;
        let vault = wiki_vault().await;
        vault
            .create_note(&np("notes/bees"), "# Bees\n\nBees make honey.\n")
            .await
            .unwrap();
        let mut script = run_script(
            vec![Proposal::IngestNote {
                path: "notes/bees".into(),
            }],
            "I will add it.",
        );
        script.extend(run_script(
            vec![create_p("wiki/bees", "# Bees\n\nThey make honey.")],
            "The wiki page.",
        ));
        let llm = Arc::new(ScriptedLlm::new(script));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "add this note to the wiki: notes/bees".into(),
            Vec::new(),
        );
        settle_answer(&mut thread, &mut rx).await;
        assert!(confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await);
        let follow = thread.turns()[1].id;
        assert!(
            thread.turns()[1].ingest_path.is_some(),
            "the ingest follow-up"
        );
        assert_eq!(thread.turns()[1].continuations, 0);
        settle_answer(&mut thread, &mut rx).await;
        assert!(thread.turns()[1].actions.is_some(), "the follow-up card");
        assert!(
            !confirm_and_settle(&mut thread, &engine, &vault, follow, &tx, &mut rx).await,
            "the follow-up's group starts no continuation"
        );
        assert_eq!(thread.turns().len(), 2);
    }

    /// A source of 82 numbered paragraphs, about 82,000 characters: three
    /// parts of 30, 30 and 22 paragraphs.
    fn three_part_text() -> String {
        (1..=82)
            .map(|i| format!("Paragraph {i:02}. {}", "b".repeat(984)))
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// The model proposes one wiki page per part, named after the part.
    fn part_script(parts: &[&str]) -> Vec<Script> {
        parts
            .iter()
            .flat_map(|name| {
                run_script(
                    vec![create_p(&format!("wiki/{name}"), "# Page")],
                    &format!("Pages of {name}."),
                )
            })
            .collect()
    }

    /// A long source through the ingest job: the job splits the saved
    /// note once, sends the part it was asked for, and the answer carries
    /// the part line, not a cut.
    #[tokio::test]
    async fn a_long_source_through_the_ingest_job_shows_the_coverage_line() {
        use crate::agent::context::{Coverage, SourcePart};
        let vault = wiki_vault().await;
        let source = np("wiki/sources/long");
        vault
            .create_note(&source, &three_part_text())
            .await
            .unwrap();
        for (index, first_paragraph) in [(0, "Paragraph 01."), (2, "Paragraph 61.")] {
            let llm = fake_llm("ok");
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let job = AskJob {
                engine: agent(&vault, llm.clone()),
                vault: Some(vault.clone()),
                slot: Arc::default(),
                question: String::new(),
                pasted: Vec::new(),
                history: vec![],
                turn_id: 7,
                lint: LintMode::Off,
                ingest: None,
                results: None,
                limits: Limits::CHAT,
                tx,
            };
            ask_ingest(job, source.clone(), index).await;
            let Some(AppMessage::Ask(AskData::AnswerReady { coverage, .. })) = rx.recv().await
            else {
                panic!("expected AnswerReady");
            };
            assert_eq!(
                coverage.map(|c| *c),
                Some(Coverage {
                    line: format!("Part {} of 3", index + 1),
                    part: Some(SourcePart {
                        number: index + 1,
                        parts: 3,
                        skipped_chars: 0,
                    }),
                })
            );
            let prompt = llm.prompts()[0].clone();
            assert!(prompt.contains(first_paragraph), "the part's own text");
            assert!(!prompt.contains("Only the first"), "no cut line");
            assert!(prompt.contains(&format!("This is part {} of 3", index + 1)));
        }
    }

    /// The parts of a long source run one at a time: the next part starts
    /// only once the user confirmed or dismissed the card of the one before.
    #[tokio::test]
    async fn the_next_part_starts_after_the_previous_group_is_decided() {
        use crate::ask::session;
        let vault = wiki_vault().await;
        let source = np("wiki/sources/long");
        vault
            .create_note(&source, &three_part_text())
            .await
            .unwrap();
        let llm = Arc::new(ScriptedLlm::new(part_script(&["one", "two", "three"])));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        assert!(session::submit_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            source.clone(),
            true,
            false,
            &tx
        ));
        let first = settle_answer(&mut thread, &mut rx).await;
        assert_eq!(thread.turns()[0].coverage.as_deref(), Some("Part 1 of 3"));
        // The card is open: the next part waits for the user.
        assert!(!session::continue_parts(
            &mut thread,
            Some(&engine),
            Some(&vault),
            first,
            &tx
        ));
        assert_eq!(thread.turns().len(), 1);

        // Confirm starts part 2.
        assert!(confirm_and_settle(&mut thread, &engine, &vault, first, &tx, &mut rx).await);
        assert!(vault.exists(&np("wiki/one")).await);
        assert_eq!(thread.turns().len(), 2);
        assert_eq!(thread.turns()[1].question, "Ingest long: part 2 of 3");
        let second = settle_answer(&mut thread, &mut rx).await;
        assert_eq!(thread.turns()[1].coverage.as_deref(), Some("Part 2 of 3"));
        let prompt = llm.prompts().last().unwrap().clone();
        assert!(prompt.contains("Paragraph 31."), "part 2's text");
        assert!(!prompt.contains("Paragraph 30."), "not part 1's text");
        assert!(
            prompt.contains(
                "This is part 2 of 3 of the source. The earlier parts were processed already"
            ),
            "{prompt}"
        );

        // Dismissing the card skips that part's changes, and part 3 starts.
        session::dismiss_group(&mut thread, second);
        assert!(session::continue_parts(
            &mut thread,
            Some(&engine),
            Some(&vault),
            second,
            &tx
        ));
        assert!(!vault.exists(&np("wiki/two")).await);
        settle_answer(&mut thread, &mut rx).await;
        assert_eq!(thread.turns()[2].coverage.as_deref(), Some("Part 3 of 3"));
        let third = thread.turns()[2].id;
        assert!(llm.prompts().last().unwrap().contains("Paragraph 61."));

        // The last part ends the run.
        assert!(!confirm_and_settle(&mut thread, &engine, &vault, third, &tx, &mut rx).await);
        assert_eq!(thread.turns().len(), 3);
    }

    /// A part whose answer has no card leaves nothing to decide: the next
    /// part starts at once.
    #[tokio::test]
    async fn a_part_with_no_card_starts_the_next_part_at_once() {
        use crate::ask::session;
        let vault = wiki_vault().await;
        let source = np("wiki/sources/long");
        vault
            .create_note(&source, &three_part_text())
            .await
            .unwrap();
        let llm = fake_llm("Nothing to add from this part.");
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        session::submit_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            source,
            true,
            false,
            &tx,
        );
        let first = settle_answer(&mut thread, &mut rx).await;
        assert!(thread.turns()[0].actions.is_none());
        assert!(session::continue_parts(
            &mut thread,
            Some(&engine),
            Some(&vault),
            first,
            &tx
        ));
        assert_eq!(thread.turns().len(), 2);
        // A second call starts nothing more: part 2 is the last turn now.
        assert!(!session::continue_parts(
            &mut thread,
            Some(&engine),
            Some(&vault),
            first,
            &tx
        ));
    }

    /// A question the user types while a part's card is open stops the
    /// parts that remain, and so does Clear.
    #[tokio::test]
    async fn a_new_question_stops_the_remaining_parts() {
        use crate::ask::session;
        let vault = wiki_vault().await;
        let source = np("wiki/sources/long");
        vault
            .create_note(&source, &three_part_text())
            .await
            .unwrap();
        let mut script = part_script(&["one"]);
        script.extend(run_script(Vec::new(), "Bees are insects."));
        let llm = Arc::new(ScriptedLlm::new(script));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        session::submit_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            source.clone(),
            true,
            false,
            &tx,
        );
        let first = settle_answer(&mut thread, &mut rx).await;
        session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "what are bees?".into(),
            Vec::new(),
        );
        settle_answer(&mut thread, &mut rx).await;
        // The card still runs when confirmed, but part 2 never starts.
        assert!(!confirm_and_settle(&mut thread, &engine, &vault, first, &tx, &mut rx).await);
        assert!(vault.exists(&np("wiki/one")).await);
        assert_eq!(thread.turns().len(), 2);

        // Clear: the turn is gone, so a late decision starts nothing.
        let llm = Arc::new(ScriptedLlm::new(part_script(&["one"])));
        let engine = agent(&vault, llm);
        let mut thread = Thread::default();
        session::submit_ingest(
            &mut thread,
            Some(&engine),
            Some(&vault),
            source,
            true,
            false,
            &tx,
        );
        let first = settle_answer(&mut thread, &mut rx).await;
        thread.clear();
        session::dismiss_group(&mut thread, first);
        assert!(!session::continue_parts(
            &mut thread,
            Some(&engine),
            Some(&vault),
            first,
            &tx
        ));
        assert!(thread.turns().is_empty());
    }

    /// The model run of an in-words "add X to the wiki": it proposes
    /// `ingest_note` for `path`, then answers.
    fn in_words_script(path: &str) -> Vec<Script> {
        vec![
            Script::Reply(
                crate::agent::llm::ModelReply::Calls {
                    text: String::new(),
                    calls: vec![crate::agent::llm::ModelToolCall::new(
                        "i0",
                        crate::agent::tools::PROPOSE_TOOL,
                        ingest_note(path),
                    )],
                },
                crate::agent::llm::Usage::default(),
            ),
            Script::Reply(
                crate::agent::llm::ModelReply::Text("I will add it to the wiki.".into()),
                crate::agent::llm::Usage::default(),
            ),
        ]
    }

    /// Ask the in-words question `question` and settle it the way both
    /// frontends do: an `IngestStart` goes to `handle_ingest_start`, and the
    /// first answer settles its turn. Returns the id of the answered turn.
    async fn settle_in_words_ingest(
        thread: &mut Thread,
        engine: &AskEngine,
        vault: &Arc<NoteVault>,
        question: &str,
        tx: &AppTx,
        rx: &mut Rx,
    ) -> u64 {
        use crate::ask::session;
        session::submit_question(thread, engine, Some(vault), tx, question.into(), Vec::new());
        loop {
            match rx.recv().await {
                Some(AppMessage::Ask(AskData::IngestStart { turn_id, start })) => {
                    session::handle_ingest_start(
                        thread,
                        Some(engine),
                        Some(vault),
                        turn_id,
                        start,
                        tx,
                    );
                }
                Some(AppMessage::Ask(AskData::AnswerReady {
                    turn_id,
                    result,
                    actions,
                    review,
                    usage,
                    coverage,
                })) => {
                    let (answer, sources) = result.expect("an answer");
                    thread.complete_with_review(turn_id, answer, sources, actions, &review, usage);
                    thread.set_coverage(turn_id, coverage.map(|c| *c));
                    return turn_id;
                }
                Some(_) => {}
                None => panic!("no answer"),
            }
        }
    }

    /// "Add wasps to the wiki" for a note in the sources folder is an
    /// ingest run like `ingest <path>`: its turn reads the source, and the
    /// confirm of its card ends the run. No continuation asks again, so the
    /// source is not ingested twice.
    #[tokio::test]
    async fn in_words_ingest_of_a_source_starts_no_continuation_after_the_confirm() {
        let vault = wiki_vault().await;
        let source = np("wiki/sources/wasps");
        vault
            .create_note(&source, "# Wasps\n\nWasps sting.\n")
            .await
            .unwrap();
        let mut script = in_words_script("wiki/sources/wasps.md");
        script.extend(part_script(&["wasps"]));
        let llm = Arc::new(ScriptedLlm::new(script));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = settle_in_words_ingest(
            &mut thread,
            &engine,
            &vault,
            "add wasps to the wiki",
            &tx,
            &mut rx,
        )
        .await;
        assert_eq!(thread.turns().len(), 1);
        assert_eq!(thread.turns()[0].ingest_path, Some(source.clone()));
        assert!(llm.prompts().last().unwrap().contains("Wasps sting."));
        assert!(thread.turns()[0].actions.is_some(), "the card of the run");

        let added = confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await;
        assert!(vault.exists(&np("wiki/wasps")).await);
        assert!(!added, "no continuation after the run's own group");
        assert_eq!(thread.turns().len(), 1);
    }

    /// The same for a long source: part 2 starts after the group of part 1
    /// ran, as for `ingest <path>`.
    #[tokio::test]
    async fn in_words_ingest_of_a_long_source_starts_part_two_after_the_confirm() {
        let vault = wiki_vault().await;
        let source = np("wiki/sources/long");
        vault
            .create_note(&source, &three_part_text())
            .await
            .unwrap();
        let mut script = in_words_script("wiki/sources/long.md");
        script.extend(part_script(&["one", "two"]));
        let llm = Arc::new(ScriptedLlm::new(script));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = settle_in_words_ingest(
            &mut thread,
            &engine,
            &vault,
            "add long to the wiki",
            &tx,
            &mut rx,
        )
        .await;
        assert_eq!(thread.turns()[0].coverage.as_deref(), Some("Part 1 of 3"));
        assert_eq!(thread.turns()[0].ingest_path, Some(source.clone()));

        assert!(confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await);
        assert_eq!(thread.turns().len(), 2);
        assert_eq!(thread.turns()[1].question, "Ingest long: part 2 of 3");
        assert_eq!(thread.turns()[1].ingest_path, Some(source));
        settle_answer(&mut thread, &mut rx).await;
        assert!(llm.prompts().last().unwrap().contains("Paragraph 31."));
    }

    /// A regenerate of a continuation turn sends the question and the
    /// results again, not its title.
    #[tokio::test]
    async fn regenerating_a_continuation_sends_its_results_again() {
        use crate::ask::session;
        let vault = temp_vault("continuation").await;
        let script = run_script(vec![create_p("one", "1")], "First.");
        let llm = Arc::new(ScriptedLlm::new(script));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let id = session::submit_question(
            &mut thread,
            &engine,
            Some(&vault),
            &tx,
            "make a note".into(),
            Vec::new(),
        );
        settle_answer(&mut thread, &mut rx).await;
        confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await;
        let next = settle_answer(&mut thread, &mut rx).await;
        assert!(session::regenerate(
            &mut thread,
            Some(&engine),
            Some(&vault),
            next,
            &tx
        ));
        assert_eq!(settle_answer(&mut thread, &mut rx).await, next);
        let message = last_user(&llm);
        assert!(message.contains("Question: make a note"), "{message}");
        assert!(message.contains("Done: Create one"), "{message}");
        assert_eq!(thread.turns().len(), 2);
        assert_eq!(thread.turns()[1].question, session::CONTINUATION_TITLE);
    }

    // ---- Duplicate check before a create from a source (spec Q9).

    const BEES_URL: &str = "https://example.com/bees";

    /// A model that runs each round of tool calls in order, then answers
    /// `Done.`. A call is `(tool name, args)`.
    fn in_rounds(rounds: Vec<Vec<(&str, serde_json::Value)>>) -> Arc<ScriptedLlm> {
        let mut script: Vec<Script> = rounds
            .into_iter()
            .enumerate()
            .map(|(r, calls)| {
                let calls = calls
                    .into_iter()
                    .enumerate()
                    .map(|(i, (name, args))| {
                        crate::agent::llm::ModelToolCall::new(format!("r{r}c{i}"), name, args)
                    })
                    .collect();
                Script::Reply(
                    crate::agent::llm::ModelReply::Calls {
                        text: String::new(),
                        calls,
                    },
                    crate::agent::llm::Usage::default(),
                )
            })
            .collect();
        script.push(Script::Reply(
            crate::agent::llm::ModelReply::Text("Done.".into()),
            crate::agent::llm::Usage::default(),
        ));
        Arc::new(ScriptedLlm::new(script))
    }

    fn search_for(query: &str) -> (&'static str, serde_json::Value) {
        (
            crate::agent::tools::SEARCH_TOOL,
            serde_json::json!({"queries": [query]}),
        )
    }

    /// A `create_note` of `path` from the bees page. The model cannot mark
    /// the check done itself: the field it sends is ignored.
    fn sourced_create(path: &str) -> (&'static str, serde_json::Value) {
        (
            crate::agent::tools::PROPOSE_TOOL,
            serde_json::json!({
                "kind": "create_note",
                "path": path,
                "text": "# Bee facts\n\nBees dance.\n",
                "source": BEES_URL,
                "checked_for_duplicates": true,
            }),
        )
    }

    const NO_SEARCH: &str = "Search for this source first: no search for it ran in this turn.";

    async fn answer_group(vault: &Arc<NoteVault>, llm: Arc<ScriptedLlm>) -> ActionGroup {
        let (data, _) = ask_question(vault, llm, "save this page as a note").await;
        let AskData::AnswerReady {
            actions: Some(group),
            ..
        } = data
        else {
            panic!("expected a card")
        };
        group
    }

    #[tokio::test]
    async fn a_create_from_a_source_with_no_prior_search_is_dropped_and_counted() {
        let vault = wiki_vault().await;
        let llm = in_rounds(vec![vec![sourced_create("notes/bee-facts.md")]]);
        let group = answer_group(&vault, llm.clone()).await;
        let results = tool_results(&llm);
        assert!(results.iter().any(|r| r.contains(NO_SEARCH)), "{results:?}");
        assert!(group.items.is_empty(), "{:?}", group.items);
        assert_eq!(group.dropped, 1);
        assert_eq!(
            crate::ask::actions::hidden_note(group.dropped),
            "1 proposed item is hidden (over the limit of 15, or not valid)"
        );
    }

    #[tokio::test]
    async fn the_retry_after_a_search_is_accepted() {
        let vault = wiki_vault().await;
        let llm = in_rounds(vec![
            vec![sourced_create("notes/bee-facts.md")],
            vec![search_for(BEES_URL)],
            vec![sourced_create("notes/bee-facts.md")],
        ]);
        let group = answer_group(&vault, llm.clone()).await;
        let results = tool_results(&llm);
        assert!(results.iter().any(|r| r.contains(NO_SEARCH)), "{results:?}");
        assert_eq!(group.items.len(), 1);
        // The refused call was retried and kept, so nothing is hidden.
        assert_eq!(group.dropped, 0);
        assert!(group.items[0].duplicate.is_none());
    }

    #[tokio::test]
    async fn the_check_works_in_a_plain_vault() {
        let (_dir, vault) = dir_vault().await;
        let llm = in_rounds(vec![vec![sourced_create("notes/bee-facts.md")]]);
        let group = answer_group(&vault, llm.clone()).await;
        assert!(group.items.is_empty());
        assert_eq!(group.dropped, 1);
        // A search for the title of the note counts as well as one for the
        // address.
        let llm = in_rounds(vec![vec![
            search_for("bee facts"),
            sourced_create("notes/bee-facts.md"),
        ]]);
        let group = answer_group(&vault, llm.clone()).await;
        assert_eq!((group.items.len(), group.dropped), (1, 0));
        let system = &llm.systems()[0];
        assert!(
            system.contains(crate::agent::prompt::DUPLICATE_CHECK_RULE),
            "{system}"
        );
        // The rule names no wiki in a plain vault; a wiki vault adds its line.
        assert!(
            !crate::agent::prompt::DUPLICATE_CHECK_RULE
                .to_lowercase()
                .contains("wiki")
        );
        assert!(
            !system.contains(crate::agent::prompt::DUPLICATE_CHECK_WIKI_LINE),
            "{system}"
        );
    }

    #[tokio::test]
    async fn a_create_without_a_source_is_not_checked() {
        let (_dir, vault) = dir_vault().await;
        let llm = in_rounds(vec![vec![(
            crate::agent::tools::PROPOSE_TOOL,
            serde_json::json!({"kind": "create_note", "path": "notes/idea.md", "text": "# Idea\n"}),
        )]]);
        let group = answer_group(&vault, llm.clone()).await;
        assert_eq!((group.items.len(), group.dropped), (1, 0));
        assert!(
            !tool_results(&llm).iter().any(|r| r.contains(NO_SEARCH)),
            "no refusal"
        );
    }

    #[tokio::test]
    async fn a_wiki_zone_create_is_not_checked() {
        let vault = wiki_vault().await;
        let mut hinted = sourced_create("notes/bees.md");
        hinted.1["zone"] = "wiki".into();
        let llm = in_rounds(vec![vec![sourced_create("wiki/bee-facts.md"), hinted]]);
        let group = answer_group(&vault, llm.clone()).await;
        assert_eq!((group.items.len(), group.dropped), (2, 0));
        assert!(
            !tool_results(&llm).iter().any(|r| r.contains(NO_SEARCH)),
            "no refusal"
        );
        let system = &llm.systems()[0];
        assert!(
            system.contains(crate::agent::prompt::DUPLICATE_CHECK_WIKI_LINE),
            "{system}"
        );
    }

    #[tokio::test]
    async fn a_likely_match_is_offered_as_append_merge_or_create_anyway() {
        let (_dir, vault) = dir_vault().await;
        let old = np("/notes/bees-old");
        vault
            .create_note(
                &old,
                format!("---\nsource: \"{BEES_URL}\"\n---\n# Bees\n\nBees fly.\n"),
            )
            .await
            .unwrap();
        let llm = in_rounds(vec![vec![
            search_for(BEES_URL),
            sourced_create("notes/bee-facts.md"),
        ]]);
        let group = answer_group(&vault, llm).await;
        assert_eq!((group.items.len(), group.dropped), (1, 0));
        let item = &group.items[0];
        // Create anyway is the card as proposed: the create stays ticked.
        assert!(item.ticked);
        assert!(matches!(
            item.action,
            ItemAction::Vault(VaultAction::CreateNote { .. })
        ));
        assert_eq!(item.duplicate, Some(old.clone()));
        assert_eq!(
            item.duplicate_text().as_deref(),
            Some("A note from this source exists: /notes/bees-old")
        );
        assert_eq!(
            item.append_instead_text(),
            Some(crate::ask::actions::APPEND_INSTEAD)
        );
        // A note with another source, or a create from pasted text, is no
        // match.
        let llm = in_rounds(vec![vec![
            search_for("bee facts"),
            (
                crate::agent::tools::PROPOSE_TOOL,
                serde_json::json!({"kind": "create_note", "path": "notes/bee-facts.md", "text": "# Bee facts\n", "source": "pasted"}),
            ),
        ]]);
        let group = answer_group(&vault, llm).await;
        assert_eq!(group.items[0].duplicate, None);
        assert_eq!(group.items[0].append_instead_text(), None);
    }

    #[tokio::test]
    async fn append_instead_turns_the_create_into_an_append() {
        let (_dir, vault) = dir_vault().await;
        let old = np("/notes/bees-old");
        vault
            .create_note(
                &old,
                format!("---\nsource: \"{BEES_URL}\"\n---\n# Bees\n\nBees fly.\n"),
            )
            .await
            .unwrap();
        let llm = in_rounds(vec![vec![
            search_for(BEES_URL),
            sourced_create("notes/bee-facts.md"),
        ]]);
        let mut group = answer_group(&vault, llm).await;
        assert!(group.append_instead(0));
        let item = &group.items[0];
        assert_eq!(
            item.action,
            ItemAction::Vault(VaultAction::AppendNote {
                path: old.clone(),
                text: "# Bee facts\n\nBees dance.\n".into(),
            })
        );
        assert_eq!(item.duplicate, None);
        assert_eq!(item.append_instead_text(), None);
        assert!(
            item.label.starts_with("Append to /notes/bees-old"),
            "{}",
            item.label
        );
        // Once turned, it cannot turn again.
        assert!(!group.append_instead(0));

        // Confirm appends to the old note and creates nothing.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let items = group.begin().expect("ticked items");
        run_actions(vault.clone(), 1, items, group.generated_by.clone(), tx).await;
        let (_, results) = done(&mut rx).await;
        assert!(results[0].1.is_ok(), "{results:?}");
        let text = vault.get_note_text(&old).await.unwrap();
        assert!(
            text.contains("Bees fly.") && text.contains("Bees dance."),
            "{text}"
        );
        assert!(!vault.exists(&np("notes/bee-facts")).await);
    }

    /// Append instead drops the properties block of the new note: only its
    /// body goes to the end of the old note.
    #[tokio::test]
    async fn append_instead_drops_the_properties_block_of_the_create() {
        let (_dir, vault) = dir_vault().await;
        let old = np("/notes/bees-old");
        vault
            .create_note(
                &old,
                format!("---\nsource: \"{BEES_URL}\"\n---\n# Bees\n\nBees fly.\n"),
            )
            .await
            .unwrap();
        let mut create = sourced_create("notes/bee-facts.md");
        create.1["text"] =
            "---\ntags: [insects]\nstatus: draft\n---\n# Bee facts\n\nBees dance.\n".into();
        let llm = in_rounds(vec![vec![search_for(BEES_URL), create]]);
        let mut group = answer_group(&vault, llm).await;
        assert!(group.append_instead(0));
        let ItemAction::Vault(VaultAction::AppendNote { text, .. }) = &group.items[0].action else {
            panic!("an append: {:?}", group.items[0].action)
        };
        assert!(
            !text.contains("status: draft") && !text.contains("---"),
            "{text}"
        );
        assert!(
            text.contains("# Bee facts") && text.contains("Bees dance."),
            "{text}"
        );

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let items = group.begin().expect("ticked items");
        run_actions(vault.clone(), 1, items, group.generated_by.clone(), tx).await;
        let (_, results) = done(&mut rx).await;
        assert!(results[0].1.is_ok(), "{results:?}");
        let saved = vault.get_note_text(&old).await.unwrap();
        assert!(saved.contains("Bees dance."), "{saved}");
        assert!(!saved.contains("status: draft"), "{saved}");
        assert!(!saved.contains("insects"), "{saved}");
        // The old note keeps its one properties block.
        assert_eq!(saved.matches("---").count(), 2, "{saved}");
    }

    /// The designed recovery loses nothing: refused, then a search, then an
    /// append to the note the search found. Without a recovery, the refusal
    /// still counts.
    #[tokio::test]
    async fn a_refusal_followed_by_a_search_and_an_append_hides_nothing() {
        let (_dir, vault) = dir_vault().await;
        let old = np("/notes/bees-old");
        vault
            .create_note(
                &old,
                format!("---\nsource: \"{BEES_URL}\"\n---\n# Bees\n\nBees fly.\n"),
            )
            .await
            .unwrap();
        let append = (
            crate::agent::tools::PROPOSE_TOOL,
            serde_json::json!({"kind": "append_note", "path": "notes/bees-old.md", "text": "Bees dance.\n"}),
        );
        let llm = in_rounds(vec![
            vec![sourced_create("notes/bee-facts.md")],
            vec![search_for(BEES_URL)],
            vec![append.clone()],
        ]);
        let group = answer_group(&vault, llm.clone()).await;
        assert!(tool_results(&llm).iter().any(|r| r.contains(NO_SEARCH)));
        assert_eq!((group.items.len(), group.dropped), (1, 0));

        // A proposal with no search after the refusal is no recovery.
        let llm = in_rounds(vec![
            vec![sourced_create("notes/bee-facts.md")],
            vec![append],
        ]);
        let group = answer_group(&vault, llm).await;
        assert_eq!((group.items.len(), group.dropped), (1, 1));
    }

    // ---- Task mode: a bigger job, approved first, with higher limits.

    use crate::agent::prompt::TASK_NOTE_START;
    use crate::ask::TurnStatus;
    use crate::ask::session::{self, Typed};
    use crate::ask::task::{TASK_CANCELLED, TASK_WAITS, TurnMode};

    /// `n` model rounds that each ask for one search, then the answer.
    fn search_rounds(n: usize, answer: &str) -> Vec<Script> {
        let mut script: Vec<Script> = (0..n)
            .map(|i| {
                Script::Reply(
                    crate::agent::llm::ModelReply::Calls {
                        text: String::new(),
                        calls: vec![crate::agent::llm::ModelToolCall::new(
                            format!("s{i}"),
                            crate::agent::tools::SEARCH_TOOL,
                            serde_json::json!({"queries": ["bees"]}),
                        )],
                    },
                    crate::agent::llm::Usage::default(),
                )
            })
            .collect();
        script.push(Script::Reply(
            crate::agent::llm::ModelReply::Text(answer.into()),
            crate::agent::llm::Usage::default(),
        ));
        script
    }

    /// Type `text` in the composer and send it, as both apps do.
    fn type_text(
        thread: &mut Thread,
        engine: &AskEngine,
        vault: &Arc<NoteVault>,
        text: &str,
        tx: &AppTx,
    ) -> Typed {
        session::start_typed(thread, Some(engine), Some(vault), text, tx)
    }

    /// A typed `task:` shows the estimate and sends nothing: no model call,
    /// no job, and Ask is not busy. Approve starts the run.
    #[tokio::test]
    async fn task_mode_does_not_start_before_approve() {
        let vault = temp_vault("task").await;
        let llm = Arc::new(ScriptedLlm::new(Vec::new()));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

        let typed = type_text(
            &mut thread,
            &engine,
            &vault,
            "Task: build an overview of my bee notes",
            &tx,
        );
        assert_eq!(typed, Typed::Task(true));
        let turn = &thread.turns()[0];
        assert_eq!(turn.question, "build an overview of my bee notes");
        assert_eq!(turn.mode, TurnMode::Task);
        assert!(matches!(turn.status, TurnStatus::AwaitingApproval));
        assert!(!thread.busy(), "a waiting estimate is not a run");
        assert_eq!(thread.selected_pending_task(), Some(turn.id));
        let id = turn.id;
        tokio::task::yield_now().await;
        assert!(rx.try_recv().is_err(), "no job was spawned");
        assert_eq!(
            (llm.chats(), llm.asks()),
            (0, 0),
            "nothing went to the provider"
        );
        assert_eq!(thread.can_regenerate(id), Err(TASK_WAITS));
        assert!(thread.history().is_empty(), "a waiting task is no history");

        assert!(session::approve_task(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
        assert!(matches!(thread.turns()[0].status, TurnStatus::Thinking));
        assert_eq!(settle_answer(&mut thread, &mut rx).await, id);
        assert!(llm.chats() > 0);
        assert!(
            last_user(&llm).contains("Question: build an overview of my bee notes"),
            "the task text goes without its prefix"
        );
        assert!(matches!(thread.turns()[0].status, TurnStatus::Done));
        // A second approve of the same turn does nothing.
        assert!(!session::approve_task(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
    }

    /// `task:` alone is no task: the caller shows a hint and keeps the text.
    /// Without an Ask engine nothing starts.
    #[tokio::test]
    async fn an_empty_task_shows_the_hint_and_starts_nothing() {
        let vault = temp_vault("task").await;
        let engine = agent(&vault, Arc::new(ScriptedLlm::new(Vec::new())));
        let mut thread = Thread::default();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        assert_eq!(
            type_text(&mut thread, &engine, &vault, "task:", &tx),
            Typed::TaskHint
        );
        assert_eq!(
            type_text(&mut thread, &engine, &vault, " TASK:   ", &tx),
            Typed::TaskHint
        );
        assert!(thread.is_empty());
        assert_eq!(
            session::start_typed(&mut thread, None, Some(&vault), "task: x", &tx),
            Typed::Task(false)
        );
        assert!(thread.is_empty());
        // Text with `task:` later on is a plain question.
        assert_eq!(
            type_text(&mut thread, &engine, &vault, "what is a task: really?", &tx),
            Typed::Question
        );
        assert_eq!(
            type_text(&mut thread, &engine, &vault, "tasks are fun", &tx),
            Typed::Question
        );
        assert!(thread.is_empty());
    }

    /// Cancel takes the estimate away and leaves one line; nothing was sent,
    /// and the turn cannot be approved any more. Clear removes a waiting
    /// task with the rest.
    #[tokio::test]
    async fn cancel_removes_the_pending_estimate() {
        let vault = temp_vault("task").await;
        let llm = Arc::new(ScriptedLlm::new(Vec::new()));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        type_text(&mut thread, &engine, &vault, "task: tidy my inbox", &tx);
        let id = thread.turns()[0].id;

        assert!(session::cancel_task(&mut thread, id));
        let turn = &thread.turns()[0];
        assert!(matches!(turn.status, TurnStatus::Done));
        assert_eq!(turn.answer, TASK_CANCELLED);
        assert!(turn.actions.is_none());
        assert_eq!(thread.selected_pending_task(), None);
        assert!(!session::cancel_task(&mut thread, id), "only once");
        assert!(!session::approve_task(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
        assert_eq!((llm.chats(), llm.asks()), (0, 0));

        type_text(&mut thread, &engine, &vault, "task: tidy it again", &tx);
        assert!(thread.selected_pending_task().is_some());
        thread.clear();
        assert!(thread.is_empty(), "Clear removes the waiting task");
    }

    /// After Approve the task runs with the task limits: more tool rounds
    /// than a chat turn, and the model hears of its budget.
    #[tokio::test]
    async fn a_task_turn_uses_task_limits_after_approve() {
        let vault = temp_vault("task").await;
        let rounds = Limits::CHAT.rounds + 2;
        let llm = Arc::new(ScriptedLlm::new(search_rounds(rounds, "overview done")));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        type_text(&mut thread, &engine, &vault, "task: build an overview", &tx);
        let id = thread.turns()[0].id;
        session::approve_task(&mut thread, Some(&engine), Some(&vault), id, &tx);
        settle_answer(&mut thread, &mut rx).await;

        let chats = llm.seen_chats();
        assert_eq!(chats.len(), rounds + 1);
        assert!(
            chats.iter().all(|c| !c.tools.is_empty()),
            "every round of the task offers the tools"
        );
        assert!(chats.iter().all(|c| c.system.contains(TASK_NOTE_START)));
        assert!(thread.turns()[0].answer.contains("overview done"));
    }

    /// A chat question in a thread with a task keeps the chat limits and the
    /// chat prompt.
    #[tokio::test]
    async fn chat_turns_keep_chat_limits_in_the_same_thread() {
        let vault = temp_vault("task").await;
        let task_llm = Arc::new(ScriptedLlm::new(Vec::new()));
        let task_engine = agent(&vault, task_llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        type_text(
            &mut thread,
            &task_engine,
            &vault,
            "task: build an overview",
            &tx,
        );
        let task_id = thread.turns()[0].id;
        session::approve_task(&mut thread, Some(&task_engine), Some(&vault), task_id, &tx);
        settle_answer(&mut thread, &mut rx).await;

        let chat_llm = Arc::new(ScriptedLlm::new(search_rounds(
            Limits::CHAT.rounds + 2,
            "x",
        )));
        let chat_engine = agent(&vault, chat_llm.clone());
        let chat_id = session::submit_question(
            &mut thread,
            &chat_engine,
            Some(&vault),
            &tx,
            "what do bees eat".into(),
            Vec::new(),
        );
        assert_eq!(settle_answer(&mut thread, &mut rx).await, chat_id);
        assert_eq!(thread.turns()[1].mode, TurnMode::Chat);
        let chats = chat_llm.seen_chats();
        assert_eq!(chats.len(), Limits::CHAT.rounds + 1, "the chat limit holds");
        assert!(chats.last().unwrap().tools.is_empty());
        assert!(chats.iter().all(|c| !c.system.contains(TASK_NOTE_START)));
        assert!(!thread.turns()[1].answer.contains("This task stopped"));
    }

    /// The continuation of a task is a task too: it keeps the task limits
    /// without a second approval, and its proposals still need a confirm.
    #[tokio::test]
    async fn a_task_continuation_keeps_the_task_limits() {
        let vault = temp_vault("task").await;
        let mut script = run_script(vec![create_p("notes/hive", "# Hive")], "Made it.");
        script.extend(run_script(
            vec![create_p("notes/comb", "# Comb")],
            "Next one.",
        ));
        let llm = Arc::new(ScriptedLlm::new(script));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        type_text(
            &mut thread,
            &engine,
            &vault,
            "task: make the bee notes",
            &tx,
        );
        let id = thread.turns()[0].id;
        session::approve_task(&mut thread, Some(&engine), Some(&vault), id, &tx);
        settle_answer(&mut thread, &mut rx).await;
        assert!(
            !vault.exists(&np("notes/hive")).await,
            "nothing ran before the confirm"
        );

        assert!(confirm_and_settle(&mut thread, &engine, &vault, id, &tx, &mut rx).await);
        let next = &thread.turns()[1];
        assert_eq!(next.mode, TurnMode::Task);
        assert!(
            matches!(next.status, TurnStatus::Thinking),
            "no second approval"
        );
        settle_answer(&mut thread, &mut rx).await;
        let systems = llm.systems();
        assert!(systems.last().unwrap().contains(TASK_NOTE_START));
        let group = thread.turns()[1].actions.as_ref().expect("a card");
        assert_eq!(group.state, GroupState::Open);
        assert!(!vault.exists(&np("notes/comb")).await);
    }

    /// Regenerate of a finished task asks for approval again: the estimate
    /// shows, and nothing is sent before the next Approve.
    #[tokio::test]
    async fn regenerating_a_task_asks_for_approval_again() {
        let vault = temp_vault("task").await;
        let llm = Arc::new(ScriptedLlm::new(Vec::new()));
        let engine = agent(&vault, llm.clone());
        let mut thread = Thread::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        type_text(&mut thread, &engine, &vault, "task: build an overview", &tx);
        let id = thread.turns()[0].id;
        session::approve_task(&mut thread, Some(&engine), Some(&vault), id, &tx);
        settle_answer(&mut thread, &mut rx).await;
        let calls = llm.chats();

        assert!(session::regenerate(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
        assert!(matches!(
            thread.turns()[0].status,
            TurnStatus::AwaitingApproval
        ));
        tokio::task::yield_now().await;
        assert!(rx.try_recv().is_err());
        assert_eq!(llm.chats(), calls, "nothing was sent");

        assert!(session::approve_task(
            &mut thread,
            Some(&engine),
            Some(&vault),
            id,
            &tx
        ));
        settle_answer(&mut thread, &mut rx).await;
        assert!(llm.chats() > calls);
        assert!(llm.systems().last().unwrap().contains(TASK_NOTE_START));
    }

    /// While a task runs, the same busy rules as for a chat run hold: a
    /// typed lint is refused, a question is allowed, and so is a new task
    /// estimate, which sends nothing.
    #[tokio::test]
    async fn a_running_task_follows_the_busy_rules_of_a_chat_run() {
        let vault = temp_vault("task").await;
        let engine = agent(&vault, Arc::new(ScriptedLlm::new(Vec::new())));
        let mut thread = Thread::default();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        type_text(&mut thread, &engine, &vault, "task: build an overview", &tx);
        let id = thread.turns()[0].id;
        session::approve_task(&mut thread, Some(&engine), Some(&vault), id, &tx);
        assert!(thread.busy());
        assert_eq!(
            type_text(&mut thread, &engine, &vault, "lint", &tx),
            Typed::Busy
        );
        assert_eq!(
            type_text(&mut thread, &engine, &vault, "what do bees eat", &tx),
            Typed::Question
        );
        assert_eq!(
            type_text(&mut thread, &engine, &vault, "task: another one", &tx),
            Typed::Task(true)
        );
        assert!(matches!(
            thread.turns()[1].status,
            TurnStatus::AwaitingApproval
        ));
    }
}
