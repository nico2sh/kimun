// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::note::properties::NoteProperties;
use crate::note::FrontmatterFormat;
use crate::wiki_okf::{read_sources, SourceEntry};
use crate::{
    AnswerCitation, NoteVault, VaultAction, VaultConfig, WikiAnswer, WikiDeclaration,
    WikiInitOptions, WikiRule,
};
use tempfile::TempDir;

const ACTOR: &str = "kimun/test-model";
const SOURCE: &str = "/wiki/sources/bee-dances.md";
const NOTE: &str = "/notes/garden.md";

async fn wiki_vault() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    vault
        .create_note(
            &VaultPath::new(SOURCE),
            "---\ntitle: How bees dance\n---\nThe waggle dance.\n",
        )
        .await
        .unwrap();
    vault
        .create_note(&VaultPath::new(NOTE), "# Garden\n")
        .await
        .unwrap();
    (dir, vault)
}

/// An answer that cites the source `[1]` and the plain note `[2]`, and
/// holds a wikilink of its own.
fn answer() -> WikiAnswer {
    let text = "Bees dance to share food [1]. My garden has hives [2], see [[garden]].";
    let at = |s: &str| {
        let start = text.find(s).unwrap();
        start..start + s.len()
    };
    WikiAnswer {
        question: "How do bees talk?".to_string(),
        answer: text.to_string(),
        citations: vec![
            AnswerCitation {
                range: at("[1]"),
                source: Some(VaultPath::new(SOURCE)),
            },
            AnswerCitation {
                range: at("[2]"),
                source: Some(VaultPath::new(NOTE)),
            },
        ],
        sources: vec![VaultPath::new(SOURCE), VaultPath::new(NOTE)],
    }
}

async fn save(vault: &NoteVault, answer: &WikiAnswer) -> VaultPath {
    let action = vault.wiki_answer_page(answer).await.unwrap();
    let VaultAction::CreateNote { path, .. } = &action else {
        panic!("a create: {action:?}");
    };
    let path = path.clone();
    vault.apply_action(&action, ACTOR).await.unwrap();
    path
}

#[tokio::test]
async fn a_saved_wiki_page_raises_no_wiki_check_finding() {
    let (_d, vault) = wiki_vault().await;
    let page = save(&vault, &answer()).await;
    assert_eq!(page, VaultPath::new("/wiki/how-do-bees-talk.md"));

    let report = vault.wiki_check().await.unwrap();
    let on_page: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.path.is_like(&page))
        // A new page has no link from another page yet: the orphan rule
        // holds for every new page until one links it, which a lint
        // proposes. Every other rule must pass.
        .filter(|f| f.rule != WikiRule::Orphan)
        .collect();
    assert!(on_page.is_empty(), "{on_page:#?}");
    // The index notes list the page, so no stale index either.
    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.rule == WikiRule::StaleIndex),
        "{:#?}",
        report.findings
    );
}

#[tokio::test]
async fn only_a_note_in_the_sources_folder_becomes_a_source_entry() {
    let (_d, vault) = wiki_vault().await;
    let page = save(&vault, &answer()).await;
    let text = vault.get_note_text(&page).await.unwrap();
    let node = NoteProperties::new(&text, FrontmatterFormat::Yaml)
        .node("sources")
        .unwrap();
    assert_eq!(
        read_sources(&node).unwrap(),
        vec![SourceEntry {
            resource: Some("sources/bee-dances.md".to_string()),
            id: Some("bee-dances".to_string()),
        }],
        "{text}"
    );
    assert!(
        text.contains("Bees dance to share food (source: How bees dance)."),
        "{text}"
    );
    assert!(
        text.contains("hives (source: garden), see garden."),
        "{text}"
    );
    assert!(
        text.contains("## Sources\n\n- How bees dance\n- garden\n"),
        "{text}"
    );
}

#[tokio::test]
async fn a_required_property_of_the_users_own_is_left_for_the_user() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let mut declaration = WikiDeclaration::defaults();
    declaration.required_properties.push("owner".to_string());
    write_wiki_declaration(&ws, &declaration).await.unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    vault.wiki_init(WikiInitOptions::default()).await.unwrap();

    let page = save(
        &vault,
        &WikiAnswer {
            question: "q".to_string(),
            answer: "An answer.".to_string(),
            citations: Vec::new(),
            sources: Vec::new(),
        },
    )
    .await;
    // An empty value counts as missing, so the app writes none, and the
    // check asks the user for it. Every property the app knows is there.
    let report = vault.wiki_check().await.unwrap();
    let missing: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.path.is_like(&page) && f.rule == WikiRule::MissingProperty)
        .map(|f| f.message.clone())
        .collect();
    assert_eq!(
        missing,
        vec!["The page has no \"owner\" property.".to_string()]
    );
}

#[tokio::test]
async fn a_question_named_like_a_reserved_note_gets_another_name() {
    let (_d, vault) = wiki_vault().await;
    for question in ["index", "log", "schema"] {
        let action = vault
            .wiki_answer_page(&WikiAnswer {
                question: question.to_string(),
                answer: "An answer.".to_string(),
                citations: Vec::new(),
                sources: Vec::new(),
            })
            .await
            .unwrap();
        let VaultAction::CreateNote { path, .. } = action else {
            panic!("a create");
        };
        assert_ne!(path.get_clean_name(), question, "{path}");
    }
}

#[tokio::test]
async fn without_a_wiki_there_is_no_answer_page() {
    let dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    let result = vault.wiki_answer_page(&answer()).await;
    assert!(
        matches!(result, Err(crate::error::VaultError::WikiNotDeclared)),
        "{result:?}"
    );
}
