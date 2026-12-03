// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::error::VaultError;
use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::{NoteVault, VaultConfig, WikiDeclaration, WikiInitOptions, WikiRule};
use tempfile::TempDir;

const ROOT_FRONTMATTER: &str = "---\nokf_version: \"0.3\"\ntitle: \"wiki\"\n---\n";

/// A vault with the default declaration: the wiki in `/wiki`, the sources in
/// `/wiki/sources`. No folder or note is made.
async fn declared_vault() -> (TempDir, NoteVault) {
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

async fn text_of(vault: &NoteVault, path: &str) -> String {
    vault.get_note_text(&VaultPath::new(path)).await.unwrap()
}

fn index(folder: &str) -> VaultPath {
    VaultPath::new(folder).append(&VaultPath::note_path_from("index"))
}

#[tokio::test]
async fn root_index_has_the_okf_frontmatter_and_sorted_pages() {
    let (_d, vault) = declared_vault().await;
    add(
        &vault,
        "/wiki/zeta.md",
        "---\ntitle: Zeta\ndescription: Last.\n---\nbody\n",
    )
    .await;
    add(
        &vault,
        "/wiki/alpha.md",
        "---\ntitle: Alpha\ndescription: First.\n---\nbody\n",
    )
    .await;
    add(&vault, "/wiki/my page.md", "---\ntitle: beta\n---\nbody\n").await;

    let report = vault.wiki_index().await.unwrap();

    assert_eq!(report.written, vec![index("/wiki")]);
    assert_eq!(
        text_of(&vault, "/wiki/index.md").await,
        format!(
            "{ROOT_FRONTMATTER}\n# Pages\n* [Alpha](alpha.md) - First.\n* [beta](my%20page.md)\n* [Zeta](zeta.md) - Last.\n"
        )
    );
}

#[tokio::test]
async fn group_folder_lists_its_pages_and_the_root_lists_the_topic() {
    let (_d, vault) = declared_vault().await;
    add(
        &vault,
        "/wiki/bees/bees.md",
        "---\ntitle: Bees\ndescription: All about bees.\n---\nbody\n",
    )
    .await;
    add(
        &vault,
        "/wiki/bees/queen.md",
        "---\ntitle: Queen\n---\nbody\n",
    )
    .await;

    vault.wiki_index().await.unwrap();

    assert_eq!(
        text_of(&vault, "/wiki/index.md").await,
        format!("{ROOT_FRONTMATTER}\n# Topics\n* [Bees](bees/) - All about bees.\n")
    );
    assert_eq!(
        text_of(&vault, "/wiki/bees/index.md").await,
        "# Pages\n* [Queen](queen.md)\n"
    );
}

#[tokio::test]
async fn folder_with_no_group_page_has_a_topic_line_with_no_description() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/top.md", "---\ntitle: Top\n---\nbody\n").await;
    add(&vault, "/wiki/ants/deep/worker.md", "# Worker\n").await;

    vault.wiki_index().await.unwrap();

    assert_eq!(
        text_of(&vault, "/wiki/index.md").await,
        format!("{ROOT_FRONTMATTER}\n# Pages\n* [Top](top.md)\n\n# Topics\n* [ants](ants/)\n")
    );
    // A folder that holds pages only in a subfolder gets an index too.
    assert_eq!(
        text_of(&vault, "/wiki/ants/index.md").await,
        "# Topics\n* [deep](deep/)\n"
    );
    assert_eq!(
        text_of(&vault, "/wiki/ants/deep/index.md").await,
        "# Pages\n* [worker](worker.md)\n"
    );
}

#[tokio::test]
async fn sources_get_no_index_and_are_not_listed() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/page.md", "# Page\n").await;
    add(&vault, "/wiki/sources/a.md", "# A\n").await;
    add(&vault, "/wiki/sources/sub/b.md", "# B\n").await;

    let report = vault.wiki_index().await.unwrap();

    assert_eq!(report.written, vec![index("/wiki")]);
    assert!(!vault.exists(&index("/wiki/sources")).await);
    assert!(!vault.exists(&index("/wiki/sources/sub")).await);
    assert_eq!(
        text_of(&vault, "/wiki/index.md").await,
        format!("{ROOT_FRONTMATTER}\n# Pages\n* [page](page.md)\n")
    );
}

#[tokio::test]
async fn second_run_writes_nothing() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/page.md", "# Page\n").await;
    add(&vault, "/wiki/bees/queen.md", "# Queen\n").await;

    let first = vault.wiki_index().await.unwrap();
    assert_eq!(first.written.len(), 2);
    let second = vault.wiki_index().await.unwrap();

    assert!(second.written.is_empty(), "{second:?}");
    assert!(second.removed.is_empty(), "{second:?}");
    assert_eq!(second.unchanged, 2);
}

#[tokio::test]
async fn index_in_a_folder_with_no_pages_is_removed() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/page.md", "# Page\n").await;
    add(&vault, "/wiki/old/index.md", "# Pages\n* [Gone](gone.md)\n").await;
    // An index in the sources folder is not Kimün's file. It stays.
    add(&vault, "/wiki/sources/index.md", "# A source\n").await;

    let report = vault.wiki_index().await.unwrap();

    assert_eq!(report.removed, vec![index("/wiki/old")]);
    assert!(!vault.exists(&index("/wiki/old")).await);
    assert!(vault.exists(&index("/wiki/sources")).await);
}

#[tokio::test]
async fn index_without_a_declaration_is_refused() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let vault = NoteVault::new(VaultConfig::new(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    assert!(matches!(
        vault.wiki_index().await,
        Err(VaultError::WikiNotDeclared)
    ));
}

#[tokio::test]
async fn refresh_ignores_a_path_outside_the_wiki() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/page.md", "# Page\n").await;
    add(&vault, "/notes/other.md", "# Other\n").await;

    vault
        .wiki_refresh_index(&[VaultPath::new("/notes/other.md")])
        .await
        .unwrap();
    assert!(!vault.exists(&index("/wiki")).await);

    // A deleted page counts by its path.
    vault
        .wiki_refresh_index(&[VaultPath::new("/wiki/gone.md")])
        .await
        .unwrap();
    assert!(vault.exists(&index("/wiki")).await);
}

#[tokio::test]
async fn refresh_ignores_a_source() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/page.md", "# Page\n").await;
    add(&vault, "/wiki/sources/a.md", "# A\n").await;

    vault
        .wiki_refresh_index(&[VaultPath::new("/wiki/sources/a.md")])
        .await
        .unwrap();
    assert!(!vault.exists(&index("/wiki")).await);
}

#[tokio::test]
async fn refresh_without_a_declaration_does_nothing() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let vault = NoteVault::new(VaultConfig::new(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    vault
        .wiki_refresh_index(&[VaultPath::new("/wiki/page.md")])
        .await
        .unwrap();
    assert!(!vault.exists(&index("/wiki")).await);
}

fn stale_paths(report: &crate::WikiReport) -> Vec<VaultPath> {
    report
        .findings
        .iter()
        .filter(|f| f.rule == WikiRule::StaleIndex)
        .map(|f| f.path.clone())
        .collect()
}

#[tokio::test]
async fn stale_index_is_reported_after_a_hand_edit() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/page.md", "# Page\n").await;
    add(&vault, "/wiki/bees/queen.md", "# Queen\n").await;
    vault.wiki_index().await.unwrap();

    vault
        .save_note(&index("/wiki"), "# Pages\n* [Hand](hand.md)\n")
        .await
        .unwrap();
    vault.delete_note(&index("/wiki/bees")).await.unwrap();
    add(&vault, "/wiki/old/index.md", "# Pages\n").await;

    let report = vault.wiki_check().await.unwrap();
    assert_eq!(
        stale_paths(&report),
        // Sorted by path, slice by slice.
        vec![index("/wiki/bees"), index("/wiki"), index("/wiki/old")]
    );
    let finding = report
        .findings
        .iter()
        .find(|f| f.rule == WikiRule::StaleIndex)
        .unwrap();
    assert_eq!(
        finding.message,
        "The index does not match the pages. Run kimun wiki index to rewrite it."
    );
    assert_eq!(finding.severity, crate::Severity::Problem);
}

#[tokio::test]
async fn fresh_index_gives_no_finding() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/page.md", "# Page\n").await;
    add(&vault, "/wiki/bees/queen.md", "# Queen\n").await;
    vault.wiki_index().await.unwrap();

    let report = vault.wiki_check().await.unwrap();
    assert!(stale_paths(&report).is_empty(), "{report:?}");
}

#[tokio::test]
async fn crlf_index_is_not_stale() {
    let (dir, vault) = declared_vault().await;
    add(&vault, "/wiki/page.md", "# Page\n").await;
    vault.wiki_index().await.unwrap();

    // An editor or a checkout on Windows turns the endings into CRLF.
    let file = dir.path().join("wiki").join("index.md");
    let crlf = std::fs::read_to_string(&file)
        .unwrap()
        .replace('\n', "\r\n");
    std::fs::write(&file, &crlf).unwrap();

    let report = vault.wiki_check().await.unwrap();
    assert!(stale_paths(&report).is_empty(), "{report:?}");
    let index_report = vault.wiki_index().await.unwrap();
    assert!(index_report.written.is_empty(), "{index_report:?}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), crlf);
}

#[tokio::test]
async fn init_writes_the_root_index() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let vault = NoteVault::new(VaultConfig::new(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();

    let report = vault.wiki_init(WikiInitOptions::default()).await.unwrap();

    assert_eq!(text_of(&vault, "/wiki/index.md").await, ROOT_FRONTMATTER);
    assert!(report
        .entries
        .iter()
        .any(|e| e.what == format!("note {}", index("/wiki")) && e.created));
    let again = vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    assert!(again.entries.iter().all(|e| !e.created), "{again:?}");
    let check = vault.wiki_check().await.unwrap();
    assert!(stale_paths(&check).is_empty(), "{check:?}");
}

fn orphan_paths(report: &crate::WikiReport) -> Vec<VaultPath> {
    report
        .findings
        .iter()
        .filter(|f| f.rule == WikiRule::Orphan)
        .map(|f| f.path.clone())
        .collect()
}

#[tokio::test]
async fn index_links_do_not_save_an_orphan() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/lonely.md", "# Lonely\n").await;
    vault.wiki_index().await.unwrap();

    let report = vault.wiki_check().await.unwrap();
    assert_eq!(
        orphan_paths(&report),
        vec![VaultPath::new("/wiki/lonely.md")]
    );
}

#[tokio::test]
async fn a_page_linked_from_another_page_is_no_orphan_after_index() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/hub.md", "# Hub\n\n[Leaf](leaf.md)\n").await;
    add(&vault, "/wiki/leaf.md", "# Leaf\n\n[Hub](hub.md)\n").await;
    vault.wiki_index().await.unwrap();

    let report = vault.wiki_check().await.unwrap();
    assert!(orphan_paths(&report).is_empty(), "{report:?}");
}

#[tokio::test]
async fn index_line_escapes_brackets_and_joins_lines() {
    let (_d, vault) = declared_vault().await;
    add(
        &vault,
        "/wiki/odd.md",
        "---\ntitle: 'A [b] c\\d'\ndescription: |\n  First  line.\n  Second line.\n---\nbody\n",
    )
    .await;

    vault.wiki_index().await.unwrap();

    assert_eq!(
        text_of(&vault, "/wiki/index.md").await,
        format!(
            "{ROOT_FRONTMATTER}\n# Pages\n* [A \\[b\\] c\\\\d](odd.md) - First  line. Second line.\n"
        )
    );
}

#[tokio::test]
async fn init_backs_up_an_existing_index() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let vault = NoteVault::new(VaultConfig::new(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    add(&vault, "/wiki/index.md", "# My own index\n").await;
    add(&vault, "/wiki/old/index.md", "# Another hand index\n").await;

    vault.wiki_init(WikiInitOptions::default()).await.unwrap();

    assert_eq!(text_of(&vault, "/wiki/index.md").await, ROOT_FRONTMATTER);
    assert!(!vault.exists(&index("/wiki/old")).await);
    let date = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let backups = dir.path().join(".kimun").join("backups").join(date);
    assert_eq!(
        std::fs::read_to_string(backups.join("wiki").join("index.md")).unwrap(),
        "# My own index\n"
    );
    assert_eq!(
        std::fs::read_to_string(backups.join("wiki").join("old").join("index.md")).unwrap(),
        "# Another hand index\n"
    );
}

#[tokio::test]
async fn a_routine_index_run_makes_no_backup() {
    let (dir, vault) = declared_vault().await;
    add(&vault, "/wiki/index.md", "# Old\n").await;
    vault.wiki_index().await.unwrap();
    assert!(!dir.path().join(".kimun").join("backups").exists());
}
