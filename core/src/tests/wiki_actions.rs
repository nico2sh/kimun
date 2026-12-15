// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use chrono::{NaiveDate, TimeZone, Utc};

use crate::error::VaultError;
use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::note::properties::NoteProperties;
use crate::note::FrontmatterFormat;
use crate::wiki_okf::{read_generated, read_sources, SourceEntry};
use crate::{NoteVault, VaultAction, VaultConfig, WikiDeclaration};
use tempfile::TempDir;

const ACTOR: &str = "kimun/0.1 (test-model)";

/// A wiki vault with `/wiki` for pages and `/wiki/sources` for sources.
async fn vault() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/wiki/sources"), &VaultPath::new("/wiki"));
    write_wiki_declaration(&ws, &declaration).await.unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

async fn add(vault: &NoteVault, path: &str, text: &str) {
    vault
        .create_note(&VaultPath::new(path), text)
        .await
        .unwrap();
}

async fn text(vault: &NoteVault, path: &str) -> String {
    vault.get_note_text(&VaultPath::new(path)).await.unwrap()
}

async fn sources_of(vault: &NoteVault, path: &str) -> Vec<SourceEntry> {
    let text = text(vault, path).await;
    let node = NoteProperties::new(&text, FrontmatterFormat::Yaml)
        .node("sources")
        .unwrap();
    read_sources(&node).unwrap()
}

fn source(resource: &str, id: &str) -> SourceEntry {
    SourceEntry {
        resource: Some(resource.to_string()),
        id: Some(id.to_string()),
    }
}

const PAGE: &str = "/wiki/bees/a.md";
const SOURCE: &str = "/wiki/sources/2026-12-03-x.md";

#[tokio::test]
async fn cite_source_adds_a_relative_resource_and_an_id() {
    let (_d, vault) = vault().await;
    add(&vault, SOURCE, "raw").await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;

    vault
        .wiki_cite_source(&VaultPath::new(PAGE), &VaultPath::new(SOURCE))
        .await
        .unwrap();

    assert_eq!(
        sources_of(&vault, PAGE).await,
        vec![source("../sources/2026-12-03-x.md", "2026-12-03-x")]
    );
    // Other keys keep their text.
    assert!(text(&vault, PAGE).await.starts_with("---\ntype: Topic\n"));
}

#[tokio::test]
async fn cite_source_twice_writes_once() {
    let (_d, vault) = vault().await;
    add(&vault, SOURCE, "raw").await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    let page = VaultPath::new(PAGE);
    let src = VaultPath::new(SOURCE);

    vault.wiki_cite_source(&page, &src).await.unwrap();
    let once = text(&vault, PAGE).await;
    vault.wiki_cite_source(&page, &src).await.unwrap();

    assert_eq!(text(&vault, PAGE).await, once);
    assert_eq!(sources_of(&vault, PAGE).await.len(), 1);
}

#[tokio::test]
async fn cite_source_refuses_a_note_outside_the_sources() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    add(&vault, "/wiki/bees/b.md", "---\ntype: Topic\n---\n# B\n").await;
    add(&vault, SOURCE, "raw").await;
    add(&vault, "/notes/plain.md", "plain").await;
    let before = text(&vault, PAGE).await;

    let err = vault
        .wiki_cite_source(&VaultPath::new(PAGE), &VaultPath::new("/wiki/bees/b.md"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("sources folder"), "{err}");
    assert_eq!(text(&vault, PAGE).await, before);

    // A page outside the wiki cannot cite either.
    let err = vault
        .wiki_cite_source(&VaultPath::new("/notes/plain.md"), &VaultPath::new(SOURCE))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not a wiki page"), "{err}");
    assert_eq!(text(&vault, "/notes/plain.md").await, "plain");
}

#[tokio::test]
async fn cite_source_makes_a_taken_id_unique() {
    let (_d, vault) = vault().await;
    add(&vault, SOURCE, "raw").await;
    add(
        &vault,
        PAGE,
        "---\nsources:\n  - resource: \"../sources/old.md\"\n    id: \"2026-12-03-x\"\n  - resource: \"https://e.com\"\n    id: \"2026-12-03-x-2\"\n---\n# A\n",
    )
    .await;

    vault
        .wiki_cite_source(&VaultPath::new(PAGE), &VaultPath::new(SOURCE))
        .await
        .unwrap();

    let sources = sources_of(&vault, PAGE).await;
    assert_eq!(sources.len(), 3);
    assert_eq!(
        sources[2],
        source("../sources/2026-12-03-x.md", "2026-12-03-x-3")
    );
}

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
}

#[tokio::test]
async fn log_entry_goes_under_today_at_the_top() {
    let (_d, vault) = vault().await;
    add(
        &vault,
        "/wiki/log.md",
        "# Wiki log\n\n## 2026-12-02\n\n* Old entry.\n",
    )
    .await;

    vault
        .wiki_add_log_entry_on("**Update**: Added\nbees.", day(3))
        .await
        .unwrap();

    assert_eq!(
        text(&vault, "/wiki/log.md").await,
        "# Wiki log\n\n## 2026-12-03\n\n* **Update**: Added bees.\n\n## 2026-12-02\n\n* Old entry.\n"
    );
}

#[tokio::test]
async fn log_entry_joins_an_existing_heading() {
    let (_d, vault) = vault().await;
    add(
        &vault,
        "/wiki/log.md",
        "# Wiki log\n\n## 2026-12-03\n\n* First.\n\n## 2026-12-02\n\n* Old.\n",
    )
    .await;

    vault
        .wiki_add_log_entry_on("Second.", day(3))
        .await
        .unwrap();

    assert_eq!(
        text(&vault, "/wiki/log.md").await,
        "# Wiki log\n\n## 2026-12-03\n\n* Second.\n* First.\n\n## 2026-12-02\n\n* Old.\n"
    );
}

#[tokio::test]
async fn log_entry_without_a_heading_goes_at_the_end() {
    let (_d, vault) = vault().await;
    add(&vault, "/wiki/log.md", "# Wiki log\n").await;

    vault.wiki_add_log_entry_on("New.", day(3)).await.unwrap();

    assert_eq!(
        text(&vault, "/wiki/log.md").await,
        "# Wiki log\n\n## 2026-12-03\n\n* New.\n"
    );
}

#[tokio::test]
async fn log_entry_creates_a_missing_log_from_the_template() {
    let (_d, vault) = vault().await;
    vault
        .delete_note(&VaultPath::new("/wiki/log.md"))
        .await
        .ok();

    vault.wiki_add_log_entry_on("New.", day(3)).await.unwrap();

    assert_eq!(
        text(&vault, "/wiki/log.md").await,
        "# Wiki log\n\n## 2026-12-03\n\n* New.\n* **Creation**: Set up the wiki.\n"
    );
}

#[tokio::test]
async fn log_entry_action_stamps_nothing() {
    let (_d, vault) = vault().await;
    vault
        .apply_action(
            &VaultAction::AddLogEntry {
                text: "Hello.".into(),
            },
            ACTOR,
        )
        .await
        .unwrap();
    let log = text(&vault, "/wiki/log.md").await;
    assert!(log.contains("* Hello.\n"), "{log}");
    assert!(!log.starts_with("---"), "{log}");
}

fn generated_of(text: &str) -> crate::wiki_okf::Generated {
    let node = NoteProperties::new(text, FrontmatterFormat::Yaml)
        .node("generated")
        .expect("a generated key");
    read_generated(&node).unwrap()
}

#[tokio::test]
async fn action_on_a_wiki_page_stamps_generated() {
    let (_d, vault) = vault().await;
    vault
        .apply_action(
            &VaultAction::CreateNote {
                path: VaultPath::new(PAGE),
                text: "---\ntype: Topic\ngenerated:\n  by: model\n  at: 2020-01-01\n---\n# A\n"
                    .into(),
                source: None,
            },
            ACTOR,
        )
        .await
        .unwrap();
    let g = generated_of(&text(&vault, PAGE).await);
    assert_eq!(g.by.as_deref(), Some(ACTOR));
    assert!(g.at.is_some(), "{:?}", g.at_text);

    // An exact time through the `_at` variant, after a property edit.
    let now = Utc.with_ymd_and_hms(2026, 12, 3, 10, 0, 0).unwrap();
    vault
        .apply_action_at(
            &VaultAction::SetProperty {
                path: VaultPath::new(PAGE),
                key: "description".into(),
                value: "About bees.".into(),
            },
            ACTOR,
            now,
        )
        .await
        .unwrap();
    let page = text(&vault, PAGE).await;
    assert_eq!(
        generated_of(&page).at_text.as_deref(),
        Some("2026-12-03T10:00:00Z")
    );
    assert!(page.starts_with("---\ntype: Topic\n"), "{page}");
}

#[tokio::test]
async fn set_property_on_a_bare_wiki_page_writes_yaml_and_stamps() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "# A\n").await;
    let now = Utc.with_ymd_and_hms(2026, 12, 3, 10, 0, 0).unwrap();
    vault
        .apply_action_at(
            &VaultAction::SetProperty {
                path: VaultPath::new(PAGE),
                key: "type".into(),
                value: "Topic".into(),
            },
            ACTOR,
            now,
        )
        .await
        .unwrap();
    let page = text(&vault, PAGE).await;
    assert!(page.starts_with("---\n"), "{page}");
    assert!(page.ends_with("# A\n"), "{page}");
    let properties = NoteProperties::new(&page, FrontmatterFormat::Yaml);
    assert!(properties.parses(), "{page}");
    assert!(properties.node("type").is_some(), "{page}");
    let g = generated_of(&page);
    assert_eq!(g.by.as_deref(), Some(ACTOR));
    assert_eq!(g.at_text.as_deref(), Some("2026-12-03T10:00:00Z"));

    // A plain note outside the wiki still gets a TOML block.
    let plain = VaultPath::new("/notes/plain.md");
    vault.create_note(&plain, "body\n").await.unwrap();
    vault
        .apply_action(
            &VaultAction::SetProperty {
                path: plain.clone(),
                key: "status".into(),
                value: "raw".into(),
            },
            ACTOR,
        )
        .await
        .unwrap();
    let plain_text = vault.get_note_text(&plain).await.unwrap();
    assert!(plain_text.starts_with("+++\n"), "{plain_text}");
}

#[tokio::test]
async fn cite_source_action_stamps_the_page() {
    let (_d, vault) = vault().await;
    add(&vault, SOURCE, "raw").await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    vault
        .apply_action(
            &VaultAction::CiteSource {
                page: VaultPath::new(PAGE),
                source: VaultPath::new(SOURCE),
            },
            ACTOR,
        )
        .await
        .unwrap();
    let page = text(&vault, PAGE).await;
    assert_eq!(generated_of(&page).by.as_deref(), Some(ACTOR));
    assert_eq!(sources_of(&vault, PAGE).await.len(), 1);
    // The source itself is untouched.
    assert_eq!(text(&vault, SOURCE).await, "raw");
}

#[tokio::test]
async fn action_on_a_plain_note_stamps_nothing() {
    let (_d, vault) = vault().await;
    vault
        .apply_action(
            &VaultAction::CreateNote {
                path: VaultPath::new("/notes/plain.md"),
                text: "plain\n".into(),
                source: None,
            },
            ACTOR,
        )
        .await
        .unwrap();
    assert_eq!(text(&vault, "/notes/plain.md").await, "plain\n");

    // Nor on the log note, which is reserved.
    vault
        .apply_action(
            &VaultAction::AppendNote {
                path: VaultPath::new("/wiki/log.md"),
                text: "* More.".into(),
            },
            ACTOR,
        )
        .await
        .unwrap();
    assert!(!text(&vault, "/wiki/log.md").await.starts_with("---"));
}

#[tokio::test]
async fn action_on_a_wiki_page_refreshes_the_index() {
    let (_d, vault) = vault().await;
    vault
        .apply_action(
            &VaultAction::CreateNote {
                path: VaultPath::new("/wiki/bees.md"),
                text: "---\ntype: Topic\ndescription: All about bees.\n---\n# Bees\n".into(),
                source: None,
            },
            ACTOR,
        )
        .await
        .unwrap();
    let index = text(&vault, "/wiki/index.md").await;
    assert!(index.contains("(bees.md) - All about bees."), "{index}");

    vault
        .apply_action(
            &VaultAction::RenameNote {
                from: VaultPath::new("/wiki/bees.md"),
                to: VaultPath::new("/wiki/honey-bees.md"),
            },
            ACTOR,
        )
        .await
        .unwrap();
    let index = text(&vault, "/wiki/index.md").await;
    assert!(index.contains("(honey-bees.md)"), "{index}");
    assert!(!index.contains("(bees.md)"), "{index}");
}

#[tokio::test]
async fn set_generated_leaves_a_toml_block_alone() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "+++\ntitle = \"A\"\n+++\n# A\n").await;
    vault
        .set_generated(&VaultPath::new(PAGE), ACTOR, Utc::now())
        .await
        .unwrap();
    assert_eq!(text(&vault, PAGE).await, "+++\ntitle = \"A\"\n+++\n# A\n");
}

#[tokio::test]
async fn set_generated_gives_a_bare_note_a_yaml_block() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "# A\n").await;
    let now = Utc.with_ymd_and_hms(2026, 12, 3, 10, 0, 0).unwrap();
    vault
        .set_generated(&VaultPath::new(PAGE), ACTOR, now)
        .await
        .unwrap();
    let page = text(&vault, PAGE).await;
    assert!(page.starts_with("---\n"), "{page}");
    assert_eq!(
        generated_of(&page).at_text.as_deref(),
        Some("2026-12-03T10:00:00Z")
    );
    assert!(page.ends_with("# A\n"), "{page}");
}

#[tokio::test]
async fn cite_source_without_a_declaration_is_refused() {
    let dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    let err = vault
        .wiki_cite_source(&VaultPath::new(PAGE), &VaultPath::new(SOURCE))
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::WikiNotDeclared), "{err}");
}

#[tokio::test]
async fn cite_source_action_that_changes_nothing_keeps_the_stamp() {
    let (_d, vault) = vault().await;
    add(&vault, SOURCE, "raw").await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    let cite = VaultAction::CiteSource {
        page: VaultPath::new(PAGE),
        source: VaultPath::new(SOURCE),
    };
    let first = Utc.with_ymd_and_hms(2026, 12, 3, 10, 0, 0).unwrap();
    let later = Utc.with_ymd_and_hms(2026, 12, 4, 10, 0, 0).unwrap();
    vault.apply_action_at(&cite, ACTOR, first).await.unwrap();
    let once = text(&vault, PAGE).await;
    vault.apply_action_at(&cite, "other", later).await.unwrap();
    assert_eq!(text(&vault, PAGE).await, once);
}

/// A new citation goes at the end of the list. The entries above it keep
/// every byte: a number, a boolean and a comment between items.
#[tokio::test]
async fn cite_source_appends_without_rewriting_the_list() {
    let (_d, vault) = vault().await;
    add(&vault, SOURCE, "raw").await;
    let head = "---\nsources:\n  - resource: ../sources/a.md\n    id: 12\n    primary: true\n  # the second one\n  - resource: https://e.com # web\n    id: web\n";
    add(&vault, PAGE, &format!("{head}tags: [x]\n---\n# A\n")).await;

    vault
        .wiki_cite_source(&VaultPath::new(PAGE), &VaultPath::new(SOURCE))
        .await
        .unwrap();

    assert_eq!(
        text(&vault, PAGE).await,
        format!(
            "{head}  - resource: \"../sources/2026-12-03-x.md\"\n    id: \"2026-12-03-x\"\ntags: [x]\n---\n# A\n"
        )
    );
}

#[tokio::test]
async fn cite_source_keeps_the_other_entry_keys() {
    let (_d, vault) = vault().await;
    add(&vault, SOURCE, "raw").await;
    add(
        &vault,
        PAGE,
        "---\nsources:\n  - resource: \"../sources/a.md\"\n    id: \"a\"\n    title: Foo\n---\n# A\n",
    )
    .await;

    vault
        .wiki_cite_source(&VaultPath::new(PAGE), &VaultPath::new(SOURCE))
        .await
        .unwrap();

    let page = text(&vault, PAGE).await;
    let node = NoteProperties::new(&page, FrontmatterFormat::Yaml)
        .node("sources")
        .unwrap();
    let crate::note::properties::YamlNode::List(items) = node else {
        panic!("{page}");
    };
    assert_eq!(items.len(), 2, "{page}");
    let crate::note::properties::YamlNode::Map(first) = &items[0] else {
        panic!("{page}");
    };
    assert!(
        first
            .iter()
            .any(|(k, v)| k == "title"
                && *v == crate::note::properties::YamlNode::Scalar("Foo".into())),
        "{page}"
    );
    assert_eq!(
        sources_of(&vault, PAGE).await[1],
        source("../sources/2026-12-03-x.md", "2026-12-03-x")
    );
}

#[tokio::test]
async fn cite_source_keeps_a_non_map_item() {
    let (_d, vault) = vault().await;
    add(&vault, SOURCE, "raw").await;
    add(&vault, PAGE, "---\nsources:\n  - \"[[old]]\"\n---\n# A\n").await;

    vault
        .wiki_cite_source(&VaultPath::new(PAGE), &VaultPath::new(SOURCE))
        .await
        .unwrap();

    let page = text(&vault, PAGE).await;
    let node = NoteProperties::new(&page, FrontmatterFormat::Yaml)
        .node("sources")
        .unwrap();
    let crate::note::properties::YamlNode::List(items) = node else {
        panic!("{page}");
    };
    assert_eq!(
        items[0],
        crate::note::properties::YamlNode::Scalar("[[old]]".into()),
        "{page}"
    );
    assert_eq!(items.len(), 2, "{page}");
    assert_eq!(
        sources_of(&vault, PAGE).await[1],
        source("../sources/2026-12-03-x.md", "2026-12-03-x")
    );
}

#[tokio::test]
async fn cite_source_refuses_sources_that_is_not_a_list() {
    let (_d, vault) = vault().await;
    add(&vault, SOURCE, "raw").await;
    let cases = [
        ("/wiki/scalar.md", "---\nsources: one\n---\n# A\n"),
        (
            "/wiki/map.md",
            "---\nsources:\n  resource: x.md\n---\n# A\n",
        ),
    ];
    for (page, before) in cases {
        add(&vault, page, before).await;
        let err = vault
            .wiki_cite_source(&VaultPath::new(page), &VaultPath::new(SOURCE))
            .await
            .unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains("sources") && message.contains("must be a list"),
            "{message}"
        );
        assert_eq!(text(&vault, page).await, before);
    }
}

#[tokio::test]
async fn deferring_apply_returns_the_touched_paths_and_writes_no_index() {
    let (_d, vault) = vault().await;
    let touched = vault
        .apply_action_deferring_index(
            &VaultAction::CreateNote {
                path: VaultPath::new("/wiki/bees.md"),
                text: "---\ntype: Topic\ndescription: All about bees.\n---\n# Bees\n".into(),
                source: None,
            },
            ACTOR,
        )
        .await
        .unwrap();
    assert_eq!(touched, vec![VaultPath::new("/wiki/bees.md")]);
    // The page is stamped, but the index does not list it yet.
    generated_of(&text(&vault, "/wiki/bees.md").await);
    let index = vault.get_note_text(&VaultPath::new("/wiki/index.md")).await;
    assert!(
        index.map_or(true, |t| !t.contains("(bees.md)")),
        "the deferring variant must not refresh the index"
    );

    vault.wiki_refresh_index(&touched).await.unwrap();
    let index = text(&vault, "/wiki/index.md").await;
    assert!(index.contains("(bees.md) - All about bees."), "{index}");

    // An action that changes nothing touches nothing.
    let add = VaultAction::AddToList {
        path: VaultPath::new("/wiki/bees.md"),
        key: "tags".into(),
        item: "x".into(),
    };
    let first = vault
        .apply_action_deferring_index(&add, ACTOR)
        .await
        .unwrap();
    assert_eq!(first.len(), 1);
    let again = vault
        .apply_action_deferring_index(&add, ACTOR)
        .await
        .unwrap();
    assert!(again.is_empty(), "{again:?}");
}

async fn stamp(vault: &NoteVault, path: &str) {
    let now = Utc.with_ymd_and_hms(2026, 12, 3, 10, 0, 0).unwrap();
    vault
        .set_generated(&VaultPath::new(path), ACTOR, now)
        .await
        .unwrap();
}

#[tokio::test]
async fn set_generated_writes_the_body_hash() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n\nBody.\n").await;
    stamp(&vault, PAGE).await;
    let page = text(&vault, PAGE).await;
    let g = generated_of(&page);
    assert_eq!(
        g.hash.as_deref(),
        Some(crate::wiki::body_hash(&page).as_str())
    );
    assert_eq!(g.hash.as_deref().map(str::len), Some(16));
}

#[tokio::test]
async fn is_hand_edited_is_false_right_after_an_action() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    stamp(&vault, PAGE).await;
    assert!(!vault.is_hand_edited(&VaultPath::new(PAGE)).await.unwrap());

    // A bare page with no frontmatter before the stamp.
    add(&vault, "/wiki/bare.md", "# Bare\n").await;
    stamp(&vault, "/wiki/bare.md").await;
    assert!(!vault
        .is_hand_edited(&VaultPath::new("/wiki/bare.md"))
        .await
        .unwrap());
}

#[tokio::test]
async fn is_hand_edited_is_true_after_a_body_edit() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    stamp(&vault, PAGE).await;
    let page = text(&vault, PAGE).await;
    vault
        .save_note(&VaultPath::new(PAGE), format!("{page}Added by hand.\n"))
        .await
        .unwrap();
    assert!(vault.is_hand_edited(&VaultPath::new(PAGE)).await.unwrap());
}

#[tokio::test]
async fn is_hand_edited_is_false_for_a_page_without_a_hash() {
    let (_d, vault) = vault().await;
    add(
        &vault,
        PAGE,
        "---\ntype: Topic\ngenerated:\n  by: model\n  at: 2020-01-01\n---\n# A\n",
    )
    .await;
    assert!(!vault.is_hand_edited(&VaultPath::new(PAGE)).await.unwrap());
    // No generated at all.
    add(&vault, "/wiki/plain.md", "# P\n").await;
    assert!(!vault
        .is_hand_edited(&VaultPath::new("/wiki/plain.md"))
        .await
        .unwrap());
}

async fn hand_edit(vault: &NoteVault, path: &str) {
    let page = text(vault, path).await;
    vault
        .save_note(&VaultPath::new(path), format!("{page}Added by hand.\n"))
        .await
        .unwrap();
}

#[tokio::test]
async fn ensure_not_hand_edited_refuses_a_hand_edited_page() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    stamp(&vault, PAGE).await;
    hand_edit(&vault, PAGE).await;
    let err = vault
        .ensure_not_hand_edited(&VaultPath::new(PAGE))
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::HandEditedPage { .. }), "{err:?}");
    assert!(err.to_string().contains("edited by hand"));
}

#[tokio::test]
async fn ensure_not_hand_edited_allows_a_page_right_after_an_action() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    stamp(&vault, PAGE).await;
    vault
        .ensure_not_hand_edited(&VaultPath::new(PAGE))
        .await
        .unwrap();
}

#[tokio::test]
async fn ensure_not_hand_edited_allows_a_page_without_a_hash() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    hand_edit(&vault, PAGE).await;
    vault
        .ensure_not_hand_edited(&VaultPath::new(PAGE))
        .await
        .unwrap();
}

#[tokio::test]
async fn revise_of_a_hand_edited_page_is_allowed() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    stamp(&vault, PAGE).await;
    hand_edit(&vault, PAGE).await;
    vault
        .apply_action(
            &VaultAction::ReviseNote {
                path: VaultPath::new(PAGE),
                old: "Added by hand.".into(),
                new: "Revised.".into(),
            },
            ACTOR,
        )
        .await
        .unwrap();
    assert!(text(&vault, PAGE).await.contains("Revised."));
    // The revise must not bless the hand edit: the page stays flagged.
    assert!(vault.is_hand_edited(&VaultPath::new(PAGE)).await.unwrap());
}

fn overwrite(path: &str, text: &str) -> VaultAction {
    VaultAction::OverwriteNote {
        path: VaultPath::new(path),
        text: text.into(),
        expected_hash: None,
    }
}

#[tokio::test]
async fn revise_then_overwrite_of_a_hand_edited_page_in_one_group_is_refused() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    stamp(&vault, PAGE).await;
    hand_edit(&vault, PAGE).await;
    let mut rec = crate::UndoRecord::default();
    vault
        .apply_action_recorded(
            &VaultAction::ReviseNote {
                path: VaultPath::new(PAGE),
                old: "# A".into(),
                new: "# B".into(),
            },
            ACTOR,
            &mut rec,
        )
        .await
        .unwrap();
    let err = vault
        .apply_action_recorded(
            &overwrite(PAGE, "---\ntype: Topic\n---\nAll new.\n"),
            ACTOR,
            &mut rec,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::HandEditedPage { .. }), "{err:?}");
    assert!(text(&vault, PAGE).await.contains("Added by hand."));
}

#[tokio::test]
async fn each_small_action_keeps_a_hand_edit_flagged() {
    let actions = [
        VaultAction::AppendNote {
            path: VaultPath::new(PAGE),
            text: "More.".into(),
        },
        VaultAction::SetProperty {
            path: VaultPath::new(PAGE),
            key: "status".into(),
            value: "draft".into(),
        },
        VaultAction::AddToList {
            path: VaultPath::new(PAGE),
            key: "tags".into(),
            item: "x".into(),
        },
    ];
    for action in actions {
        let (_d, vault) = vault().await;
        add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
        stamp(&vault, PAGE).await;
        hand_edit(&vault, PAGE).await;
        vault.apply_action(&action, ACTOR).await.unwrap();
        assert!(
            vault.is_hand_edited(&VaultPath::new(PAGE)).await.unwrap(),
            "{action:?} blessed the hand edit"
        );
    }
}

#[tokio::test]
async fn an_action_still_stamps_a_page_that_was_not_hand_edited() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    stamp(&vault, PAGE).await;
    vault
        .apply_action(
            &VaultAction::ReviseNote {
                path: VaultPath::new(PAGE),
                old: "# A".into(),
                new: "# B".into(),
            },
            ACTOR,
        )
        .await
        .unwrap();
    assert!(!vault.is_hand_edited(&VaultPath::new(PAGE)).await.unwrap());
    // And a create of a new page is stamped.
    vault
        .apply_action(
            &VaultAction::CreateNote {
                path: VaultPath::new("/wiki/new.md"),
                text: "---\ntype: Topic\n---\n# N\n".into(),
                source: None,
            },
            ACTOR,
        )
        .await
        .unwrap();
    assert!(generated_of(&text(&vault, "/wiki/new.md").await)
        .hash
        .is_some());
}

const LINKER: &str = "/wiki/linker.md";

fn rename_page() -> VaultAction {
    VaultAction::RenameNote {
        from: VaultPath::new(PAGE),
        to: VaultPath::new("/wiki/bees/c.md"),
    }
}

#[tokio::test]
async fn a_rename_keeps_linking_pages_not_hand_edited() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    add(&vault, LINKER, "---\ntype: Topic\n---\nSee [[a]].\n").await;
    stamp(&vault, PAGE).await;
    stamp(&vault, LINKER).await;
    vault.apply_action(&rename_page(), ACTOR).await.unwrap();
    let linker = text(&vault, LINKER).await;
    assert!(!linker.contains("[[a]]"), "the link moved: {linker}");
    assert!(!vault.is_hand_edited(&VaultPath::new(LINKER)).await.unwrap());
    assert!(!vault
        .is_hand_edited(&VaultPath::new("/wiki/bees/c.md"))
        .await
        .unwrap());
}

#[tokio::test]
async fn a_rename_keeps_a_hand_edited_linking_page_flagged() {
    let (_d, vault) = vault().await;
    add(&vault, PAGE, "---\ntype: Topic\n---\n# A\n").await;
    add(&vault, LINKER, "---\ntype: Topic\n---\nSee [[a]].\n").await;
    stamp(&vault, PAGE).await;
    stamp(&vault, LINKER).await;
    hand_edit(&vault, LINKER).await;
    hand_edit(&vault, PAGE).await;
    vault.apply_action(&rename_page(), ACTOR).await.unwrap();
    assert!(!text(&vault, LINKER).await.contains("[[a]]"));
    assert!(vault.is_hand_edited(&VaultPath::new(LINKER)).await.unwrap());
    assert!(vault
        .is_hand_edited(&VaultPath::new("/wiki/bees/c.md"))
        .await
        .unwrap());
}
