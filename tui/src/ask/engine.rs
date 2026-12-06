//! What answers an Ask question: the in-app agent, set up by `llm.toml` on
//! this machine. Both frontends hold one [`AskEngine`] for the thread. The
//! engine answers a [`TurnSpec`] with [`AskEngine::answer`] and gives back
//! the turn's answer with its cards ready to show. The spawned
//! [`super::jobs::ask`] calls it and delivers the result.

use std::sync::Arc;

use kimun_core::{NoteVault, WikiDeclaration};

use crate::agent::context::{Coverage, IngestSource, VaultContext};
use crate::agent::llm::{ChatClient, LlmClient, LlmSettings, Usage};
use crate::agent::prompt::AskKind;
use crate::agent::proposal::Proposal;
use crate::agent::run::AskInput;
use crate::agent::sources::AgentSource;
use crate::logic::message::AskData;

use super::actions::{
    ActionGroup, agent_actor, ingest_note_path, prepare_duplicates, prepare_regroups, prepare_zones,
};
use super::ingest::{
    IngestArg, IngestStart, plan_start, read_source, retrieval_question, split_source,
};
use super::lint::{self, LINT_LIMIT, LINT_QUESTION, LintError, LintMode};
use super::role::note_role;
use super::vault_context::with_folder_tree;
use super::{AskSource, ContextSlot, TurnKind, TurnSpec};

/// The message of a part turn whose part is gone: the source is shorter
/// than when the part started.
const PART_GONE: &str = "This part of the source is gone, because the source is shorter now.";

/// The answer of a turn that asks no model. No thread builds a request for
/// such a turn ([`super::Turn::spec`]), so no user sees it.
const NO_MODEL_TURN: &str = "This turn asks no model.";

/// What answers Ask questions: the in-app agent over the local index.
/// `model` is the model name of the LLM settings: the agent stamps it on the
/// cards it writes.
#[derive(Clone)]
pub struct AskEngine {
    pub(crate) vault: Arc<NoteVault>,
    pub(crate) llm: Arc<dyn LlmClient>,
    pub model: String,
}

/// What one agent reply brings to its turn.
struct Answered {
    text: String,
    sources: Vec<AskSource>,
    /// The action group of the proposals, `None` when there is none.
    actions: Option<ActionGroup>,
    usage: Usage,
    /// The note of an `ingest_note` proposal: [`AskEngine::answer`] turns it
    /// into the first card of an ingest run. The agent's filter leaves at
    /// most one, and none next to other proposals.
    ingest_note: Option<kimun_core::nfs::VaultPath>,
}

impl AskEngine {
    /// The agent engine for `vault`, with a chat client built from
    /// `settings`.
    pub fn agent(vault: Arc<NoteVault>, settings: &LlmSettings) -> Self {
        Self {
            vault,
            llm: Arc::new(ChatClient::new(settings)),
            model: settings.model.clone(),
        }
    }

    /// The agent engine for `vault` over a given model, as tests build it:
    /// the scripted model of [`crate::agent::testing`], for one.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_llm(vault: Arc<NoteVault>, llm: Arc<dyn LlmClient>) -> Self {
        Self {
            vault,
            llm,
            model: "test-model".to_string(),
        }
    }

    /// The answer of the turn of `spec`: an [`AskData::AnswerReady`] with
    /// the text, the freshly retrieved sources and the action group, its
    /// cards prepared to show. A failure is the error's display text in the
    /// result. One exception: when the answer asks to ingest a note that is
    /// a source already, it is the [`AskData::IngestStart`] of the turn, as
    /// `ingest <path>` sends.
    ///
    /// The vault context comes from `slot`, the slot of the thread: the
    /// first answer of a thread builds it from `vault`. Without a vault the
    /// question goes without a context and no card is prepared. A lint run
    /// sends the check report, and an ingest follow-up reads its part of the
    /// source first, so a regenerate sees what the note holds now.
    ///
    /// The passed `vault` decides the context and the card preparation;
    /// `self.vault` runs the agent's tools and gives the folder tree.
    pub async fn answer(
        &self,
        spec: TurnSpec,
        vault: Option<&NoteVault>,
        slot: &ContextSlot,
    ) -> AskData {
        debug_assert_ne!(spec.kind, TurnKind::IngestStart, "{NO_MODEL_TURN}");
        let turn_id = spec.turn_id;
        let ingest = match &spec.kind {
            TurnKind::Ingest { path, part } => {
                // The part this turn reads, from 0. The first part learns its
                // place from its answer, so it reads 0.
                let index = part.map_or(0, |p| p.number - 1);
                match read_part(vault, path, index).await {
                    Ok(source) => Some(source),
                    Err(e) => return failed(turn_id, e),
                }
            }
            TurnKind::IngestStart => return failed(turn_id, NO_MODEL_TURN.to_string()),
            TurnKind::Question | TurnKind::Lint(_) | TurnKind::Continuation(_) => None,
        };
        self.answer_with(spec, ingest, vault, slot).await
    }

    /// The rest of [`AskEngine::answer`], with the source an ingest
    /// follow-up read.
    async fn answer_with(
        &self,
        spec: TurnSpec,
        ingest: Option<IngestSource>,
        vault: Option<&NoteVault>,
        slot: &ContextSlot,
    ) -> AskData {
        let TurnSpec {
            kind,
            question,
            pasted,
            history,
            limits,
            turn_id,
        } = spec;
        // A lint run sends the fixed question with the report. The turn keeps
        // the question the user sees, and so does the history.
        let (report, review) = match lint_report(kind.lint_mode(), vault).await {
            Ok(Some(run)) => (Some(run.report), run.review),
            Ok(None) => (None, Vec::new()),
            Err(e) => return failed(turn_id, e.to_string()),
        };
        let question = match (&report, &ingest) {
            (Some(_), _) => LINT_QUESTION.to_string(),
            (None, Some(source)) => retrieval_question(source),
            (None, None) => question,
        };
        let ask_kind = match (&report, &ingest) {
            (Some(report), _) => AskKind::Lint(report),
            (None, Some(source)) => AskKind::Ingest(source),
            (None, None) => AskKind::Question,
        };
        let prior_results = match &kind {
            TurnKind::Continuation(c) => c.results.as_slice(),
            _ => &[],
        };
        // The ingest job split the source once and marked the part; the user
        // sees which part the model read.
        let coverage = ingest
            .as_ref()
            .and_then(IngestSource::coverage)
            .or_else(|| crate::agent::context::pasted_coverage_line(&pasted).map(Coverage::from))
            .map(Box::new);
        let context = match vault {
            Some(vault) => slot.get_or_build(vault).await,
            None => None,
        };
        // The agent also gets the folder tree of the vault.
        let vault_context = with_folder_tree(context.as_deref().cloned(), &self.vault).await;
        let input = AskInput {
            question: &question,
            pasted: &pasted,
            history: &history,
            today: chrono::Local::now().date_naive(),
            model: &self.model,
            vault_context: vault_context.as_ref(),
            // Both apps show the action cards, so every ask allows them.
            allow_actions: true,
            kind: ask_kind,
            write_cards: None,
            prior_results,
            limits,
        };
        let declaration = context.as_deref().and_then(wiki_declaration);
        let (mut result, mut actions, usage, ingest_note) =
            match self.ask_agent(input, declaration.as_ref()).await {
                Ok(a) => (
                    Ok((a.text, a.sources)),
                    a.actions,
                    Some(a.usage),
                    a.ingest_note,
                ),
                Err(e) => (Err(e), None, None, None),
            };
        // "Add this note to the wiki": the same start as `ingest <path>`. A
        // note outside the sources folder gives the copy card, and the thread
        // starts the follow-up once it ran. A note that is a source already
        // needs no card: the turn becomes the follow-up at once, through the
        // same `AskData::IngestStart` that `ingest <path>` sends. So the turn
        // reads the source as an ingest turn: its group ends the run (no
        // continuation), and a long source goes on with its next part.
        if let (Some(path), Some(vault)) = (ingest_note, vault) {
            match plan_start(vault, IngestArg::Note(path)).await {
                Ok(IngestStart::Card { mut group, .. }) => {
                    // The hidden line keeps what the agent dropped next to it.
                    group.dropped = actions.map_or(0, |g| g.dropped);
                    actions = Some(group);
                }
                Ok(start @ IngestStart::Now { .. }) => {
                    return AskData::IngestStart {
                        turn_id,
                        start: Ok(start),
                    };
                }
                Err(e) => {
                    result = Err(e);
                    actions = None;
                }
            }
        }
        // A regroup card shows what core would do, so the preview runs before
        // the card shows. The zones come first: a model hint may move a path.
        if let (Some(group), Some(vault)) = (actions.as_mut(), vault) {
            prepare_zones(group, vault).await;
            prepare_duplicates(group, vault).await;
            prepare_regroups(group, vault).await;
            super::diff::prepare_diffs(group, vault).await;
        }
        AskData::AnswerReady {
            turn_id,
            result,
            actions,
            review,
            usage,
            coverage,
        }
    }

    /// Run the agent on `input` and map its reply: the answer text plus its
    /// sources, each with the role of its note in `declaration`, and the
    /// proposals as the action group of the turn. The agent caps the values
    /// itself, and its sources carry the `[n]` the model saw. A failure is
    /// the error's display text.
    async fn ask_agent(
        &self,
        input: AskInput<'_>,
        declaration: Option<&WikiDeclaration>,
    ) -> Result<Answered, String> {
        let kind = input.kind;
        // The views show no steps while a turn thinks, so the trail goes
        // to the log.
        let on_step = |step: &str| log::debug!("Ask step: {step}");
        let outcome = crate::agent::run::run(&self.vault, self.llm.as_ref(), input, &on_step)
            .await
            .map_err(|e| e.to_string())?;
        // A note the follow-up of an ingest creates is made from that source.
        let origin = match kind {
            AskKind::Ingest(source) => Some(ingest_origin(&self.vault, source).await),
            AskKind::Question | AskKind::Lint(_) => None,
        };
        let (ingests, proposals): (Vec<Proposal>, Vec<Proposal>) = outcome
            .proposals
            .into_iter()
            .map(|p| with_origin(p, origin.as_deref()))
            .partition(|p| matches!(p, Proposal::IngestNote { .. }));
        let ingest_note = ingests.first().and_then(ingest_note_path);
        // The propose call refuses an ingest whose path does not parse. As a
        // fallback, one that gets here counts in the hidden line, like any
        // other proposal the card cannot convert.
        let unparsed = ingests.len() - usize::from(ingest_note.is_some());
        let actions = ActionGroup::from_agent_proposals(
            proposals,
            outcome.proposals_dropped + unparsed,
            agent_actor(&self.model),
        );
        let sources = outcome
            .sources
            .into_iter()
            .map(|s| {
                let mut source = ask_source(s);
                source.role = declaration.and_then(|d| note_role(d, &source.path));
                source
            })
            .collect();
        Ok(Answered {
            text: outcome.text,
            sources,
            actions,
            usage: outcome.usage,
            ingest_note,
        })
    }
}

impl std::fmt::Debug for AskEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AskEngine")
            .field("model", &self.model)
            .finish()
    }
}

/// `error` as the answer of turn `turn_id`.
fn failed(turn_id: u64, error: String) -> AskData {
    AskData::AnswerReady {
        turn_id,
        result: Err(error),
        actions: None,
        review: Vec::new(),
        usage: None,
        coverage: None,
    }
}

/// The part at `index` (from 0; a source of one part is that part) of the
/// note at `path`. It reads the note from disk, so a regenerate sees what the
/// note holds now, and splits it into parts ([`split_source`]) once. A note
/// that cannot be read, or that has no such part any more, is an error.
async fn read_part(
    vault: Option<&NoteVault>,
    path: &kimun_core::nfs::VaultPath,
    index: usize,
) -> Result<IngestSource, String> {
    let Some(vault) = vault else {
        return Err("There is no vault to read the source from.".to_string());
    };
    read_source(vault, path).await.and_then(|source| {
        split_source(&source)
            .into_iter()
            .nth(index)
            .ok_or_else(|| PART_GONE.to_string())
    })
}

/// The report a run of `mode` sends. `Ok(None)` means a normal question.
async fn lint_report(
    mode: Option<LintMode>,
    vault: Option<&NoteVault>,
) -> Result<Option<lint::LintRun>, LintError> {
    let Some(mode) = mode else {
        return Ok(None);
    };
    match (mode, vault) {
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

/// One source row of the answer: the passage the model saw as `[n]`. The
/// heading is the section path, or the note title for a whole note or a
/// search hit (the note name when it has no title, so a row never has an empty
/// heading).
fn ask_source(s: AgentSource) -> AskSource {
    let heading = match s.section {
        Some(section) if !section.trim().is_empty() => section,
        _ if !s.title.trim().is_empty() => s.title,
        _ => s.path.get_clean_name(),
    };
    AskSource {
        path: s.path,
        heading,
        text: s.excerpt,
        ordinal: s.n,
        role: None,
        review: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::nfs::VaultPath;

    #[test]
    fn an_agent_source_becomes_a_row_with_its_number() {
        let row = ask_source(AgentSource {
            n: 3,
            path: VaultPath::new("/notes/a.md"),
            title: "A".into(),
            section: Some("Intro › Part".into()),
            excerpt: "text".into(),
        });
        assert_eq!(row.ordinal, 3);
        assert_eq!(row.heading, "Intro › Part");
        assert_eq!(row.match_heading(), "Part");
        assert_eq!(row.text, "text");
        assert!(!row.is_review());
        let whole = ask_source(AgentSource {
            n: 1,
            path: VaultPath::new("/notes/b.md"),
            title: "B".into(),
            section: None,
            excerpt: "x".into(),
        });
        assert_eq!(whole.heading, "B");
        let untitled = ask_source(AgentSource {
            n: 2,
            path: VaultPath::new("/notes/plain.md"),
            title: String::new(),
            section: None,
            excerpt: String::new(),
        });
        assert_eq!(untitled.heading, "plain");
        assert!(!untitled.is_review());
    }
}
