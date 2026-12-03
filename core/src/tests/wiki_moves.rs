// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

//! Renames and folder moves keep the `sources` entries of wiki pages
//! pointing at their notes.

use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::note::properties::NoteProperties;
use crate::note::FrontmatterFormat;
use crate::wiki_okf::{read_sources, resolve_resource};
use crate::{NoteVault, VaultConfig, WikiDeclaration, WikiRule};
use tempfile::TempDir;

/// A vault with the default wiki layout: pages in `/wiki`, sources in
/// `/wiki/sources`.
async fn wiki_vault() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    write_wiki_declaration(&ws, &WikiDeclaration::defaults())
        .await
        .unwrap();
    let vault = NoteVault::new(VaultConfig::new(ws)).await.unwrap();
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

/// A wiki page with every default required property. `sources` follows
/// `sources:` as written.
fn page(sources: &str) -> String {
    format!(
        "---\ntype: Concept\ndescription: A page.\ngenerated: {{ by: \"test/1\", at: \"2026-01-01\" }}\nsources:{sources}\n---\nBody.\n"
    )
}

/// The targets of the `sources` entries of the page at `path`.
async fn cited(vault: &NoteVault, path: &str) -> Vec<Option<VaultPath>> {
    let page = VaultPath::new(path);
    let text = text(vault, path).await;
    let node = NoteProperties::new(&text, FrontmatterFormat::Yaml)
        .node("sources")
        .unwrap();
    read_sources(&node)
        .unwrap()
        .into_iter()
        .map(|s| s.resource.and_then(|r| resolve_resource(&page, &r)))
        .collect()
}

#[tokio::test]
async fn renaming_a_source_rewrites_the_pages_that_cite_it() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/a.md", "Text\n").await;
    add(&vault, "/wiki/p.md", &page("\n  - resource: sources/a.md")).await;
    add(
        &vault,
        "/wiki/bees/q.md",
        &page("\n  - resource: ../sources/a.md"),
    )
    .await;

    vault
        .rename_note(
            &VaultPath::new("/wiki/sources/a.md"),
            &VaultPath::new("/wiki/sources/2026/b.md"),
        )
        .await
        .unwrap();

    let new = Some(VaultPath::new("/wiki/sources/2026/b.md"));
    assert_eq!(cited(&vault, "/wiki/p.md").await, vec![new.clone()]);
    assert_eq!(cited(&vault, "/wiki/bees/q.md").await, vec![new]);
    let report = vault.wiki_check().await.unwrap();
    assert!(
        report
            .findings
            .iter()
            .all(|f| f.rule != WikiRule::MissingSource),
        "{:?}",
        report.findings
    );
}

#[tokio::test]
async fn a_source_rename_keeps_the_other_keys() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/a.md", "Text\n").await;
    add(
        &vault,
        "/wiki/p.md",
        "---\ntype: Concept\nsources:\n  - id: a\n    resource: sources/a.md\n    title: The A\n# kept\ntags: [x, y]\n---\nBody.\n",
    )
    .await;

    vault
        .rename_note(
            &VaultPath::new("/wiki/sources/a.md"),
            &VaultPath::new("/wiki/sources/2026/b.md"),
        )
        .await
        .unwrap();

    let after = text(&vault, "/wiki/p.md").await;
    let properties = NoteProperties::new(&after, FrontmatterFormat::Yaml);
    let sources = read_sources(&properties.node("sources").unwrap()).unwrap();
    assert_eq!(sources[0].id.as_deref(), Some("a"));
    assert_eq!(sources[0].resource.as_deref(), Some("sources/2026/b.md"));
    assert!(
        after.contains("    title: \"The A\"\n") || after.contains("    title: The A\n"),
        "{after}"
    );
    assert!(after.contains("\n# kept\ntags: [x, y]\n"), "{after}");
    assert!(after.starts_with("---\ntype: Concept\n"), "{after}");
    assert!(after.ends_with("---\nBody.\n"), "{after}");
}

#[tokio::test]
async fn a_page_that_does_not_cite_the_source_is_not_written() {
    let (dir, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/a.md", "Text\n").await;
    add(&vault, "/wiki/sources/b.md", "Text\n").await;
    add(&vault, "/wiki/p.md", &page("\n  - resource: sources/a.md")).await;
    // Names the file `a.md` in its text but cites another source.
    let other = page("\n  - resource: sources/b.md\n    title: not a.md");
    add(&vault, "/wiki/q.md", &other).await;
    let file = dir.path().join("wiki").join("q.md");
    let before = std::fs::metadata(&file).unwrap().modified().unwrap();

    vault
        .rename_note(
            &VaultPath::new("/wiki/sources/a.md"),
            &VaultPath::new("/wiki/sources/2026/a.md"),
        )
        .await
        .unwrap();

    assert_eq!(text(&vault, "/wiki/q.md").await, other);
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        before
    );
    assert_eq!(
        cited(&vault, "/wiki/p.md").await,
        vec![Some(VaultPath::new("/wiki/sources/2026/a.md"))]
    );
}

#[tokio::test]
async fn renaming_a_note_outside_the_sources_scans_nothing() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/a.md", "Text\n").await;
    // A page whose entry names the old path of the renamed page by mistake.
    let stray = page("\n  - resource: p.md");
    add(&vault, "/wiki/q.md", &stray).await;
    add(&vault, "/wiki/p.md", &page("\n  - resource: sources/a.md")).await;

    vault
        .rename_note(
            &VaultPath::new("/wiki/p.md"),
            &VaultPath::new("/wiki/bees/p.md"),
        )
        .await
        .unwrap();

    assert_eq!(text(&vault, "/wiki/q.md").await, stray);
    // The moved page still names its own source, as before.
    assert_eq!(
        cited(&vault, "/wiki/bees/p.md").await,
        vec![Some(VaultPath::new("/wiki/sources/a.md"))]
    );
}

#[tokio::test]
async fn a_page_that_links_and_cites_the_source_gets_both_changes() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/a.md", "Text\n").await;
    add(
        &vault,
        "/wiki/p.md",
        "---\ntype: Concept\nsources:\n  - resource: sources/a.md\n---\nSee [the source](sources/a.md).\n",
    )
    .await;

    vault
        .rename_note(
            &VaultPath::new("/wiki/sources/a.md"),
            &VaultPath::new("/wiki/sources/2026/b.md"),
        )
        .await
        .unwrap();

    assert_eq!(
        text(&vault, "/wiki/p.md").await,
        "---\ntype: Concept\nsources:\n  - resource: \"sources/2026/b.md\"\n---\nSee [the source](sources/2026/b.md).\n"
    );
}

#[tokio::test]
async fn a_page_whose_sources_refuse_the_edit_is_left_and_the_rename_succeeds() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/a.md", "Text\n").await;
    let loose = page("\n  - sources/a.md\n  - resource: sources/a.md");
    add(&vault, "/wiki/q.md", &loose).await;
    add(&vault, "/wiki/p.md", &page("\n  - resource: sources/a.md")).await;

    vault
        .rename_note(
            &VaultPath::new("/wiki/sources/a.md"),
            &VaultPath::new("/wiki/sources/2026/b.md"),
        )
        .await
        .unwrap();

    assert_eq!(text(&vault, "/wiki/q.md").await, loose);
    assert_eq!(
        cited(&vault, "/wiki/p.md").await,
        vec![Some(VaultPath::new("/wiki/sources/2026/b.md"))]
    );
}

#[tokio::test]
async fn a_vault_without_a_declaration_renames_as_before() {
    let dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::new(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    add(&vault, "/wiki/sources/a.md", "Text\n").await;
    let cites = page("\n  - resource: sources/a.md");
    add(&vault, "/wiki/p.md", &cites).await;

    vault
        .rename_note(
            &VaultPath::new("/wiki/sources/a.md"),
            &VaultPath::new("/wiki/sources/2026/b.md"),
        )
        .await
        .unwrap();

    assert_eq!(text(&vault, "/wiki/p.md").await, cites);
}

#[tokio::test]
async fn a_page_that_encodes_part_of_the_source_name_follows_its_rename() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/my file (1).md", "Text\n").await;
    add(&vault, "/wiki/sources/café.md", "Text\n").await;
    // Partly encoded: the spaces are, the brackets are not.
    add(
        &vault,
        "/wiki/p.md",
        &page("\n  - resource: sources/my%20file%20(1).md"),
    )
    .await;
    // Fully encoded Unicode.
    add(
        &vault,
        "/wiki/q.md",
        &page("\n  - resource: sources/caf%C3%A9.md"),
    )
    .await;

    for name in ["my file (1).md", "café.md"] {
        vault
            .rename_note(
                &VaultPath::new(format!("/wiki/sources/{name}")),
                &VaultPath::new(format!("/wiki/sources/2026/{name}")),
            )
            .await
            .unwrap();
    }

    assert_eq!(
        cited(&vault, "/wiki/p.md").await,
        vec![Some(VaultPath::new("/wiki/sources/2026/my file (1).md"))]
    );
    assert_eq!(
        cited(&vault, "/wiki/q.md").await,
        vec![Some(VaultPath::new("/wiki/sources/2026/café.md"))]
    );
}

/// The `missing_source` findings of a `wiki check`.
async fn missing_sources(vault: &NoteVault) -> Vec<VaultPath> {
    vault
        .wiki_check()
        .await
        .unwrap()
        .findings
        .into_iter()
        .filter(|f| f.rule == WikiRule::MissingSource)
        .map(|f| f.path)
        .collect()
}

#[tokio::test]
async fn moving_a_page_folder_deeper_keeps_its_sources() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/a.md", "Text\n").await;
    add(
        &vault,
        "/wiki/bees/queen.md",
        &page("\n  - resource: ../sources/a.md"),
    )
    .await;

    vault
        .rename_directory(
            &VaultPath::new("/wiki/bees"),
            &VaultPath::new("/wiki/insects/bees"),
        )
        .await
        .unwrap();

    let after = text(&vault, "/wiki/insects/bees/queen.md").await;
    let properties = NoteProperties::new(&after, FrontmatterFormat::Yaml);
    let sources = read_sources(&properties.node("sources").unwrap()).unwrap();
    assert_eq!(sources[0].resource.as_deref(), Some("../../sources/a.md"));
    assert_eq!(missing_sources(&vault).await, Vec::<VaultPath>::new());
    // The index holds the rewritten text under the new path.
    let rows = vault
        .index
        .search_note_by_path(&VaultPath::new("/wiki/insects/bees/queen.md"))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1.hash, crate::nfs::hash_text(&after));
}

#[tokio::test]
async fn moving_a_page_folder_sideways_writes_nothing() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/a.md", "Text\n").await;
    let queen = page("\n  - resource: ../sources/a.md");
    add(&vault, "/wiki/bees/queen.md", &queen).await;

    vault
        .rename_directory(&VaultPath::new("/wiki/bees"), &VaultPath::new("/wiki/ants"))
        .await
        .unwrap();

    assert_eq!(text(&vault, "/wiki/ants/queen.md").await, queen);
}

#[tokio::test]
async fn moving_a_sources_subfolder_rewrites_the_citing_pages() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/2026/a.md", "Text\n").await;
    add(
        &vault,
        "/wiki/p.md",
        &page("\n  - resource: sources/2026/a.md"),
    )
    .await;
    add(
        &vault,
        "/wiki/bees/q.md",
        &page("\n  - resource: ../sources/2026/a.md"),
    )
    .await;

    vault
        .rename_directory(
            &VaultPath::new("/wiki/sources/2026"),
            &VaultPath::new("/wiki/sources/archive/2026"),
        )
        .await
        .unwrap();

    let after = text(&vault, "/wiki/p.md").await;
    let properties = NoteProperties::new(&after, FrontmatterFormat::Yaml);
    let sources = read_sources(&properties.node("sources").unwrap()).unwrap();
    assert_eq!(
        sources[0].resource.as_deref(),
        Some("sources/archive/2026/a.md")
    );
    let new = Some(VaultPath::new("/wiki/sources/archive/2026/a.md"));
    assert_eq!(cited(&vault, "/wiki/bees/q.md").await, vec![new]);
    assert_eq!(missing_sources(&vault).await, Vec::<VaultPath>::new());
}

#[tokio::test]
async fn moving_the_sources_folder_rewrites_the_citing_pages() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/a.md", "Text\n").await;
    add(&vault, "/wiki/p.md", &page("\n  - resource: sources/a.md")).await;

    vault
        .rename_directory(
            &VaultPath::new("/wiki/sources"),
            &VaultPath::new("/wiki/raw"),
        )
        .await
        .unwrap();

    assert_eq!(
        cited(&vault, "/wiki/p.md").await,
        vec![Some(VaultPath::new("/wiki/raw/a.md"))]
    );
    // The declaration still names `/wiki/sources`. The check has no rule
    // for a missing sources folder today. It reads the moved source as a
    // wiki page, so the findings are about that page and its new folder.
    let report = vault.wiki_check().await.unwrap();
    let found: Vec<(WikiRule, String)> = report
        .findings
        .iter()
        .map(|f| (f.rule, f.path.to_string()))
        .collect();
    let raw = |rule| (rule, "/wiki/raw/a.md".to_string());
    assert_eq!(
        found,
        vec![
            (WikiRule::Orphan, "/wiki/p.md".to_string()),
            raw(WikiRule::Orphan),
            raw(WikiRule::MissingProperty),
            raw(WikiRule::MissingProperty),
            raw(WikiRule::MissingProperty),
            raw(WikiRule::MissingProperty),
            (WikiRule::MissingGroupPage, "/wiki/raw".to_string()),
            (WikiRule::StaleIndex, "/wiki/index.md".to_string()),
            (WikiRule::StaleIndex, "/wiki/raw/index.md".to_string()),
        ]
    );
}

#[tokio::test]
async fn no_declaration_changes_nothing() {
    let dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::new(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    add(&vault, "/src/a.md", "Text\n").await;
    add(&vault, "/notes/p.md", &page("\n  - resource: ../src/a.md")).await;

    // A note rename keeps today's `move_sources` behavior.
    vault
        .rename_note(
            &VaultPath::new("/notes/p.md"),
            &VaultPath::new("/notes/deep/p.md"),
        )
        .await
        .unwrap();
    let moved = text(&vault, "/notes/deep/p.md").await;
    assert_eq!(moved, page("\n  - resource: \"../../src/a.md\""));

    // A folder rename changes no text.
    vault
        .rename_directory(&VaultPath::new("/notes"), &VaultPath::new("/archive/notes"))
        .await
        .unwrap();
    assert_eq!(text(&vault, "/archive/notes/deep/p.md").await, moved);
}

#[tokio::test]
async fn a_folder_move_backs_up_each_rewritten_note() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    write_wiki_declaration(&ws, &WikiDeclaration::defaults())
        .await
        .unwrap();
    let vault = NoteVault::new(VaultConfig::new(ws).with_backup(true))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    add(&vault, "/wiki/sources/2026/a.md", "Text\n").await;
    let cites = page("\n  - resource: sources/2026/a.md");
    add(&vault, "/wiki/p.md", &cites).await;
    let other = page("\n  - resource: https://e.com/a.md");
    add(&vault, "/wiki/q.md", &other).await;

    vault
        .rename_directory(
            &VaultPath::new("/wiki/sources/2026"),
            &VaultPath::new("/wiki/sources/old"),
        )
        .await
        .unwrap();

    let date = crate::dates::format_iso_date(chrono::Utc::now().date_naive());
    let day = dir.path().join(".kimun").join("backups").join(date);
    let wiki = day.join("wiki");
    assert_eq!(std::fs::read_to_string(wiki.join("p.md")).unwrap(), cites);
    assert!(!wiki.join("q.md").exists(), "q.md has nothing to change");
    assert_eq!(
        cited(&vault, "/wiki/p.md").await,
        vec![Some(VaultPath::new("/wiki/sources/old/a.md"))]
    );
}

#[tokio::test]
async fn an_encoded_source_follows_its_rename_beside_a_bad_escape() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/café.md", "Text\n").await;
    // `%FF` alone decodes to a byte that is not UTF-8. It must not hide
    // the encoded source name on another line.
    let body = page("\n  - resource: sources/caf%C3%A9.md").replace("Body.", "Odd %FF byte.");
    add(&vault, "/wiki/p.md", &body).await;

    vault
        .rename_note(
            &VaultPath::new("/wiki/sources/café.md"),
            &VaultPath::new("/wiki/sources/2026/café.md"),
        )
        .await
        .unwrap();

    assert_eq!(
        cited(&vault, "/wiki/p.md").await,
        vec![Some(VaultPath::new("/wiki/sources/2026/café.md"))]
    );
}

#[tokio::test]
async fn moving_a_sources_folder_rewrites_a_page_citing_only_a_file_in_it() {
    let (dir, vault) = wiki_vault().await;
    let folder = dir.path().join("wiki").join("sources").join("2026");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("paper.pdf"), b"%PDF-1.4 stub").unwrap();
    add(
        &vault,
        "/wiki/p.md",
        &page("\n  - resource: sources/2026/paper.pdf"),
    )
    .await;

    vault
        .rename_directory(
            &VaultPath::new("/wiki/sources/2026"),
            &VaultPath::new("/wiki/sources/archive/2026"),
        )
        .await
        .unwrap();

    assert_eq!(
        cited(&vault, "/wiki/p.md").await,
        vec![Some(VaultPath::new("/wiki/sources/archive/2026/paper.pdf"))]
    );
}

#[tokio::test]
async fn a_folder_move_reindexes_the_citing_pages_and_keeps_crlf() {
    let (_d, vault) = wiki_vault().await;
    add(&vault, "/wiki/sources/2026/a.md", "Text\n").await;
    add(
        &vault,
        "/wiki/p.md",
        &page("\n  - resource: sources/2026/a.md"),
    )
    .await;
    let crlf = page("\n  - resource: sources/2026/a.md").replace('\n', "\r\n");
    add(&vault, "/wiki/w.md", &crlf).await;

    vault
        .rename_directory(
            &VaultPath::new("/wiki/sources/2026"),
            &VaultPath::new("/wiki/sources/archive/2026"),
        )
        .await
        .unwrap();

    let new = Some(VaultPath::new("/wiki/sources/archive/2026/a.md"));
    for path in ["/wiki/p.md", "/wiki/w.md"] {
        assert_eq!(cited(&vault, path).await, vec![new.clone()], "{path}");
        let after = text(&vault, path).await;
        let rows = vault
            .index
            .search_note_by_path(&VaultPath::new(path))
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "{path}");
        assert_eq!(rows[0].1.hash, crate::nfs::hash_text(&after), "{path}");
    }
    let raw = text(&vault, "/wiki/w.md").await;
    // Every line still ends with CRLF.
    assert!(raw.contains("archive/2026/a.md"), "{raw:?}");
    assert_eq!(
        raw.matches('\n').count(),
        raw.matches("\r\n").count(),
        "{raw:?}"
    );
}
