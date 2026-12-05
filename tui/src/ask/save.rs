//! Turning an ask [`Turn`] into a saved vault note
//! (CONTEXT.md: **Saved answer**). The question becomes the note title, its
//! citation markers become wikilinks so the note joins the vault link graph.
//! In a vault with a wiki, the answer can become a wiki page instead (spec
//! Q25): core builds that page, with the wiki's properties and no wikilink.

use std::sync::Arc;

use kimun_core::nfs::VaultPath;
use kimun_core::nfs::filename::note_name_from_title;
use kimun_core::{AnswerCitation, NoteVault, WikiAnswer};

use super::{Turn, citations};
use crate::logic::message::{AppMessage, AppTx, AppTxExt, FileOp};

/// Where the save control puts an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveTarget {
    /// A plain note, through the create dialog.
    Note,
    /// A wiki page in the wiki folder, created at once.
    WikiPage,
}

/// The targets the save control offers. `wiki` is [`super::Thread::has_wiki`]:
/// a vault with no wiki declaration gets the note only, as before.
pub fn targets(wiki: bool) -> &'static [SaveTarget] {
    if wiki {
        &[SaveTarget::Note, SaveTarget::WikiPage]
    } else {
        &[SaveTarget::Note]
    }
}

/// The flash after an answer became a wiki page.
pub const SAVED_TO_WIKI: &str = "answer saved to the wiki";

/// Saves `turn` to `target`. The note target asks for the create dialog
/// (`FileOp::ShowCreateWithContent`), which names a free path and creates
/// the note. The wiki target creates the page on tokio with
/// [`save_to_wiki`] as `actor`, then opens it with a flash, or flashes why
/// it could not. With no vault, the wiki target does nothing.
pub fn save(
    turn: &Turn,
    target: SaveTarget,
    vault: Option<Arc<NoteVault>>,
    actor: String,
    tx: &AppTx,
) {
    match target {
        SaveTarget::Note => {
            tx.send(AppMessage::FileOp(FileOp::ShowCreateWithContent {
                path: suggested_path(&turn.title()),
                content: note_content(turn),
            }))
            .ok();
        }
        SaveTarget::WikiPage => {
            let Some(vault) = vault else {
                return;
            };
            let answer = wiki_answer(turn);
            let tx = tx.clone();
            tokio::spawn(async move {
                match create_wiki_page(&vault, &answer, &actor).await {
                    Ok(path) => {
                        tx.send(AppMessage::FlashMessage(SAVED_TO_WIKI.to_string()))
                            .ok();
                        tx.announce_and_open(path, true);
                    }
                    Err(e) => {
                        tx.send(AppMessage::FlashMessage(format!(
                            "Couldn't save to the wiki: {e}"
                        )))
                        .ok();
                    }
                }
            });
        }
    }
}

/// Creates a wiki page from `turn` and gives its path. Core builds the page
/// ([`NoteVault::wiki_answer_page`]) from the citation markers this module
/// finds, each paired with its source by ordinal, and the create runs as an
/// Ask action ([`NoteVault::apply_action`]): backup and source protection
/// on, the `generated` stamp by `actor`, the wiki index refreshed. A taken
/// name gets the next free one, so no page is overwritten.
pub async fn save_to_wiki(
    vault: &NoteVault,
    turn: &Turn,
    actor: &str,
) -> Result<VaultPath, String> {
    create_wiki_page(vault, &wiki_answer(turn), actor).await
}

/// What core needs to build the wiki page of `turn`.
fn wiki_answer(turn: &Turn) -> WikiAnswer {
    WikiAnswer {
        question: turn.title(),
        answer: turn.answer.clone(),
        citations: citations::scan(&turn.answer)
            .into_iter()
            .map(|span| AnswerCitation {
                source: turn.source_for_citation(span.index).map(|s| s.path.clone()),
                range: span.range,
            })
            .collect(),
        sources: turn.sources.iter().map(|s| s.path.clone()).collect(),
    }
}

/// The create behind [`save_to_wiki`].
async fn create_wiki_page(
    vault: &NoteVault,
    answer: &WikiAnswer,
    actor: &str,
) -> Result<VaultPath, String> {
    let action = vault
        .wiki_answer_page(answer)
        .await
        .map_err(|e| e.to_string())?;
    let kimun_core::VaultAction::CreateNote { path, .. } = &action else {
        return Err("the wiki page is not a new note".to_string());
    };
    let path = path.clone();
    vault
        .apply_action(&action, actor)
        .await
        .map_err(|e| e.to_string())?;
    Ok(path)
}

/// The default path offered when saving `question` as a note: `ask/<slug>.md`.
pub fn suggested_path(question: &str) -> VaultPath {
    VaultPath::new("ask").append(&VaultPath::note_path_from(note_name_from_title(question)))
}

/// The text "copy answer" puts on the clipboard: the turn's answer with its
/// `[n]` citation markers stripped.
pub fn copy_text(turn: &Turn) -> String {
    citations::strip(&turn.answer)
}

/// The clean source names addressed by **citation number**: `names[n - 1]` is
/// the clean name of the source whose ordinal is `n`, so `link_sources` can
/// rewrite `[n]` → `[[name]]` by the same explicit pairing the rest of Ask
/// uses. The vec is sized to the largest ordinal; a citation number with no
/// backing source (a gap) gets an empty-string sentinel `link_sources` treats
/// as out-of-range, leaving that `[n]` untouched. This is the ONE place the
/// ordinal→name mapping is built for saving — never `sources[n - 1]`.
pub fn citation_names(turn: &Turn) -> Vec<String> {
    let max = turn.sources.iter().map(|s| s.ordinal).max().unwrap_or(0);
    let mut names = vec![String::new(); max];
    for s in &turn.sources {
        if (1..=max).contains(&s.ordinal) {
            names[s.ordinal - 1] = s.path.get_clean_name();
        }
    }
    names
}

/// Renders `turn` as note content: the question as an `# ` title, the answer
/// with citation markers converted to `[[source]]` wikilinks, and a
/// `## Sources` footer.
///
/// The footer lists every one of `turn.sources` (deduped by clean name, in
/// source/rank order), not just the ones the answer actually cited: a source
/// the model retrieved but under-cited was still part of the turn's evidence,
/// and provenance must not be silently dropped (CONTEXT.md: **Saved
/// answer** — "backlinks from the sources find it").
pub fn note_content(turn: &Turn) -> String {
    // Citations resolve by ordinal (the pairing contract); the footer lists the
    // sources in vec/rank order.
    let linked = citations::link_sources(&turn.answer, &citation_names(turn));

    let mut seen = Vec::new();
    for s in &turn.sources {
        let name = s.path.get_clean_name();
        if !seen.contains(&name) {
            seen.push(name);
        }
    }

    let mut out = format!("# {}\n\n{}\n\n## Sources\n", turn.title(), linked);
    for name in &seen {
        out.push_str(&format!("- [[{name}]]\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::{AskSource, TurnStatus};

    fn turn_with(question: &str, answer: &str, sources: Vec<AskSource>) -> Turn {
        // Mirror `AskSource::from_chunk`'s fallback: a fixture source left at
        // ordinal 0 gets its 1-based vec position, so the common case reads as
        // the old position convention while ordinal-explicit tests stay exact.
        let sources = sources
            .into_iter()
            .enumerate()
            .map(|(i, mut s)| {
                if s.ordinal == 0 {
                    s.ordinal = i + 1;
                }
                s
            })
            .collect();
        Turn {
            id: 0,
            question: question.to_string(),
            pasted: Vec::new(),
            answer: answer.to_string(),
            sources,
            status: TurnStatus::Done,
            actions: None,
            lint: crate::ask::jobs::LintMode::Off,
            ingest_start: false,
            pending_ingest: None,
            ingest_path: None,
            usage: None,
            coverage: None,
            ingest_part: None,
            continuations: 0,
            continuation: None,
            mode: Default::default(),
        }
    }

    fn source(path: &str, heading: &str) -> AskSource {
        source_ord(path, heading, 0)
    }

    /// Build a source pinned to an explicit citation `ordinal` — for the pairing
    /// tests that need ordinals out of vec order or with gaps.
    fn source_ord(path: &str, heading: &str, ordinal: usize) -> AskSource {
        AskSource {
            path: VaultPath::new(path),
            heading: heading.to_string(),
            text: String::new(),
            ordinal,
            role: None,
            review: false,
        }
    }

    #[test]
    fn the_saved_answer_links_the_review_pages() {
        let mut thread = crate::ask::Thread::default();
        let id = thread.ask_lint();
        let review = vec![VaultPath::new("/wiki/old-page.md")];
        thread.complete_with_review(
            id,
            "One page is stale.".into(),
            vec![source("wiki/x.md", "h")],
            None,
            &review,
            None,
        );
        let body = note_content(thread.selected().unwrap());
        assert!(
            body.contains("Pages to review: /wiki/old-page.md [[old-page]]"),
            "{body}"
        );
        assert!(!body.contains("[2]"), "{body}");
    }

    #[test]
    fn note_content_links_citations_and_lists_sources() {
        let turn = turn_with(
            "Why kimün?",
            "Because notes [1]. And general knowledge.",
            vec![source("projects/kimun.md", "intro")],
        );
        let body = note_content(&turn);
        assert!(body.starts_with("# Why kimün?\n"));
        assert!(body.contains("Because notes [[kimun]]."));
        assert!(body.contains("## Sources"));
        assert!(body.contains("- [[kimun]]"));
    }

    #[test]
    fn note_content_lists_distinct_sources_in_first_seen_order() {
        let turn = turn_with(
            "q",
            "a [1] b [2] c [1]",
            vec![
                source("projects/alpha.md", "h1"),
                source("projects/beta.md", "h2"),
            ],
        );
        let body = note_content(&turn);
        let sources_section = body.split("## Sources").nth(1).unwrap();
        let alpha_pos = sources_section.find("[[alpha]]").unwrap();
        let beta_pos = sources_section.find("[[beta]]").unwrap();
        assert!(alpha_pos < beta_pos);
        assert_eq!(sources_section.matches("[[alpha]]").count(), 1);
    }

    #[test]
    fn note_content_lists_uncited_sources_too() {
        let turn = turn_with(
            "q",
            "only cites the first source [1]",
            vec![
                source("projects/alpha.md", "h1"),
                source("projects/beta.md", "h2"),
            ],
        );
        let body = note_content(&turn);
        let sources_section = body.split("## Sources").nth(1).unwrap();
        assert!(sources_section.contains("[[alpha]]"));
        assert!(
            sources_section.contains("[[beta]]"),
            "an uncited source must still appear in the footer: {sources_section:?}"
        );
    }

    #[test]
    fn note_content_dedupes_sources_sharing_a_clean_name() {
        let turn = turn_with(
            "q",
            "cites nothing in particular",
            vec![source("a/note.md", "h1"), source("b/note.md", "h2")],
        );
        let body = note_content(&turn);
        let sources_section = body.split("## Sources").nth(1).unwrap();
        assert_eq!(sources_section.matches("[[note]]").count(), 1);
    }

    #[test]
    fn citations_link_by_ordinal_even_when_sources_are_shuffled() {
        // Sources in vec order [c, a, b] but ordinals [3, 1, 2]: `[1]` must
        // link the ordinal-1 source (alpha), NOT the first vec element (charlie).
        let turn = turn_with(
            "q",
            "first [1] second [2] third [3]",
            vec![
                source_ord("projects/charlie.md", "h", 3),
                source_ord("projects/alpha.md", "h", 1),
                source_ord("projects/beta.md", "h", 2),
            ],
        );
        let body = note_content(&turn);
        assert!(
            body.contains("first [[alpha]]"),
            "`[1]` → ordinal-1 source: {body}"
        );
        assert!(
            body.contains("second [[beta]]"),
            "`[2]` → ordinal-2 source: {body}"
        );
        assert!(
            body.contains("third [[charlie]]"),
            "`[3]` → ordinal-3 source: {body}"
        );
    }

    #[test]
    fn a_gap_leaves_the_citation_marker_untouched() {
        // Ordinal 2 was dropped: `[2]` has no backing source and must stay `[2]`,
        // while `[1]` and `[3]` still link.
        let turn = turn_with(
            "q",
            "a [1] b [2] c [3]",
            vec![
                source_ord("projects/alpha.md", "h", 1),
                source_ord("projects/charlie.md", "h", 3),
            ],
        );
        let body = note_content(&turn);
        assert!(body.contains("a [[alpha]]"), "{body}");
        assert!(
            body.contains("b [2] c"),
            "gap `[2]` stays a literal marker: {body}"
        );
        assert!(body.contains("[[charlie]]"), "{body}");
    }

    #[test]
    fn suggested_path_nests_under_ask_and_slugs_the_question() {
        let path = suggested_path("How do I Ship v2?");
        assert_eq!(path.to_string(), "ask/how-do-i-ship-v2.md");
    }

    /// Regression test for a real bug: `suggested_path` used to build the
    /// slug with `VaultPath::new` instead of `VaultPath::note_path_from`, so
    /// it never got the `.md` extension. `ensure_note()` then rejected every
    /// save unconditionally (see `core::nfs::create_note_exclusive`), not
    /// just for long or punctuation-heavy questions as it first appeared.
    #[tokio::test]
    async fn suggested_path_can_actually_be_saved_as_a_note() {
        use kimun_core::{NoteVault, VaultConfig};

        let dir = tempfile::TempDir::new().unwrap();
        let vault = NoteVault::new(VaultConfig::new(crate::test_support::sys(dir.path())))
            .await
            .unwrap();
        vault.validate_and_init().await.unwrap();

        let path = suggested_path("David Howell (sometimes refered as David H)?");
        vault.create_note(&path, "content").await.unwrap();
    }

    /// A wiki vault holding one source and one plain note.
    async fn wiki_vault(prefix: &str) -> std::sync::Arc<kimun_core::NoteVault> {
        let vault = crate::test_support::temp_vault(prefix).await;
        vault.validate_and_init().await.unwrap();
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        vault
            .create_note(
                &VaultPath::new("/wiki/sources/bee-dances.md"),
                "---\ntitle: How bees dance\n---\nThe waggle dance.\n",
            )
            .await
            .unwrap();
        vault
            .create_note(&VaultPath::new("/notes/garden.md"), "# Garden\n")
            .await
            .unwrap();
        vault
    }

    fn bee_turn() -> Turn {
        turn_with(
            "How do bees talk?",
            "Bees dance to share food [1]. My garden has hives [2], see [[garden]].",
            vec![
                source("/wiki/sources/bee-dances.md", "h"),
                source("/notes/garden.md", "h"),
            ],
        )
    }

    #[tokio::test]
    async fn save_as_wiki_page_writes_the_required_properties_and_no_wikilinks() {
        let vault = wiki_vault("save_wiki_props").await;
        let path = save_to_wiki(&vault, &bee_turn(), "kimun/test-model")
            .await
            .unwrap();
        assert_eq!(path, VaultPath::new("/wiki/how-do-bees-talk.md"));
        let text = vault.get_note_text(&path).await.unwrap();
        assert!(!text.contains("[["), "{text}");
        assert!(!text.contains("[1]") && !text.contains("[2]"), "{text}");
        assert!(text.contains("type: Answer"), "{text}");
        assert!(
            text.contains("description: Bees dance to share food."),
            "{text}"
        );
        assert!(text.contains("sources:"), "{text}");
        assert!(text.contains("bee-dances"), "{text}");
        assert!(text.contains("by: \"kimun/test-model\""), "{text}");
        assert!(text.contains("(source: How bees dance)"), "{text}");
        // No required property is missing, and the page is a valid one.
        let report = vault.wiki_check().await.unwrap();
        let on_page: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.path.is_like(&path) && f.rule != kimun_core::WikiRule::Orphan)
            .collect();
        assert!(on_page.is_empty(), "{on_page:#?}");
    }

    #[tokio::test]
    async fn save_target_is_not_offered_without_a_wiki() {
        let plain = crate::test_support::temp_vault("save_target_plain").await;
        plain.validate_and_init().await.unwrap();
        let thread = crate::ask::Thread::default();
        thread.context_slot().get_or_build(&plain).await;
        assert_eq!(targets(thread.has_wiki()), &[SaveTarget::Note]);

        let wiki = wiki_vault("save_target_wiki").await;
        let thread = crate::ask::Thread::default();
        // Before the thread knows its vault, only the note is offered.
        assert_eq!(targets(thread.has_wiki()), &[SaveTarget::Note]);
        thread.context_slot().get_or_build(&wiki).await;
        assert_eq!(
            targets(thread.has_wiki()),
            &[SaveTarget::Note, SaveTarget::WikiPage]
        );
    }

    #[tokio::test]
    async fn save_to_the_wiki_does_not_overwrite_an_existing_page() {
        let vault = wiki_vault("save_wiki_clash").await;
        let taken = VaultPath::new("/wiki/how-do-bees-talk.md");
        let mine = "---\ntype: Concept\n---\nMy own page.\n";
        vault.create_note(&taken, mine).await.unwrap();

        let path = save_to_wiki(&vault, &bee_turn(), "kimun/test-model")
            .await
            .unwrap();
        assert!(!path.is_like(&taken), "{path}");
        assert_eq!(vault.get_note_text(&taken).await.unwrap(), mine);
        assert!(
            vault
                .get_note_text(&path)
                .await
                .unwrap()
                .contains("Bees dance")
        );
    }

    #[tokio::test]
    async fn save_to_the_wiki_without_a_wiki_says_so() {
        let plain = crate::test_support::temp_vault("save_wiki_none").await;
        plain.validate_and_init().await.unwrap();
        let err = save_to_wiki(&plain, &bee_turn(), "kimun/m")
            .await
            .unwrap_err();
        assert!(err.contains("wiki"), "{err}");
    }

    #[test]
    fn copy_text_strips_the_citation_markers() {
        let turn = turn_with(
            "q",
            "Because notes [1]. And more [2].",
            vec![source("a.md", "x"), source("b.md", "y")],
        );
        assert_eq!(copy_text(&turn), citations::strip(&turn.answer));
        assert!(!copy_text(&turn).contains("[1]"));
    }
}
