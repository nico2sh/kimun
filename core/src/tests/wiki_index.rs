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
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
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
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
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
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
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
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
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

/// Creates `path` and refreshes the index notes with it, as an MCP write does.
async fn add_and_refresh(vault: &NoteVault, path: &str, text: &str) {
    add(vault, path, text).await;
    vault
        .wiki_refresh_index(&[VaultPath::new(path)])
        .await
        .unwrap();
}

#[tokio::test]
async fn refresh_rewrites_only_the_affected_folders() {
    let (_d, vault) = declared_vault().await;
    add(
        &vault,
        "/wiki/bees/bees.md",
        "---\ntitle: Bees\n---\nbody\n",
    )
    .await;
    add(&vault, "/wiki/other/thing.md", "# Thing\n").await;
    vault.wiki_index().await.unwrap();
    let hand = "# Pages\n* [By hand](thing.md)\n";
    vault.save_note(&index("/wiki/other"), hand).await.unwrap();

    add_and_refresh(&vault, "/wiki/bees/queen.md", "# Queen\n").await;

    assert_eq!(
        text_of(&vault, "/wiki/bees/index.md").await,
        "# Pages\n* [queen](queen.md)\n"
    );
    assert_eq!(
        text_of(&vault, "/wiki/index.md").await,
        format!("{ROOT_FRONTMATTER}\n# Topics\n* [Bees](bees/)\n* [other](other/)\n")
    );
    assert_eq!(text_of(&vault, "/wiki/other/index.md").await, hand);
}

#[tokio::test]
async fn refresh_after_the_last_page_leaves_a_folder() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/a/page.md", "# Page\n").await;
    add(&vault, "/wiki/top.md", "# Top\n").await;
    vault.wiki_index().await.unwrap();
    assert!(vault.exists(&index("/wiki/a")).await);

    let (from, to) = (
        VaultPath::new("/wiki/a/page.md"),
        VaultPath::new("/wiki/b/page.md"),
    );
    vault.rename_note(&from, &to).await.unwrap();
    vault.wiki_refresh_index(&[from, to]).await.unwrap();

    assert!(!vault.exists(&index("/wiki/a")).await);
    assert_eq!(
        text_of(&vault, "/wiki/b/index.md").await,
        "# Pages\n* [page](page.md)\n"
    );
    assert_eq!(
        text_of(&vault, "/wiki/index.md").await,
        format!("{ROOT_FRONTMATTER}\n# Pages\n* [top](top.md)\n\n# Topics\n* [b](b/)\n")
    );
}

#[tokio::test]
async fn refresh_after_a_group_page_edit_updates_the_parent_topic() {
    let (_d, vault) = declared_vault().await;
    add(
        &vault,
        "/wiki/bees/bees.md",
        "---\ntitle: Bees\ndescription: Old.\n---\nbody\n",
    )
    .await;
    add(&vault, "/wiki/bees/queen.md", "# Queen\n").await;
    vault.wiki_index().await.unwrap();

    let group = VaultPath::new("/wiki/bees/bees.md");
    vault
        .save_note(&group, "---\ntitle: Bees\ndescription: New.\n---\nbody\n")
        .await
        .unwrap();
    vault.wiki_refresh_index(&[group]).await.unwrap();

    assert_eq!(
        text_of(&vault, "/wiki/index.md").await,
        format!("{ROOT_FRONTMATTER}\n# Topics\n* [Bees](bees/) - New.\n")
    );
}

#[tokio::test]
async fn refresh_does_not_walk_the_folder() {
    let (dir, vault) = declared_vault().await;
    add(&vault, "/wiki/other/thing.md", "# Thing\n").await;
    add(&vault, "/wiki/bees/bees.md", "# Bees\n").await;
    vault.wiki_index().await.unwrap();
    // Another program writes a note behind Kimün's back, in a folder the
    // refresh rewrites. An added file does not make the refresh fall back.
    std::fs::write(
        dir.path().join("wiki").join("bees").join("foreign.md"),
        "# Foreign\n",
    )
    .unwrap();

    add_and_refresh(&vault, "/wiki/bees/queen.md", "# Queen\n").await;
    // A page in the root folder too, so the refresh rewrites the root.
    add_and_refresh(&vault, "/wiki/top.md", "# Top\n").await;

    assert_eq!(
        text_of(&vault, "/wiki/bees/index.md").await,
        "# Pages\n* [queen](queen.md)\n"
    );
    let report = vault.wiki_check().await.unwrap();
    assert_eq!(stale_paths(&report), vec![index("/wiki/bees")]);
}

#[tokio::test]
async fn refresh_falls_back_when_a_page_is_gone() {
    let (dir, vault) = declared_vault().await;
    add(&vault, "/wiki/top.md", "# Top\n").await;
    add(&vault, "/wiki/bees/queen.md", "# Queen\n").await;
    vault.wiki_index().await.unwrap();
    // Another program deletes a root page behind Kimün's back.
    std::fs::remove_file(dir.path().join("wiki").join("top.md")).unwrap();

    add_and_refresh(&vault, "/wiki/bees/drone.md", "# Drone\n").await;

    let report = vault.wiki_check().await.unwrap();
    assert!(stale_paths(&report).is_empty(), "{report:?}");
}

#[tokio::test]
async fn refresh_writes_every_index_when_the_root_index_is_missing() {
    let (_d, vault) = declared_vault().await;
    add(&vault, "/wiki/other/thing.md", "# Thing\n").await;
    add(&vault, "/wiki/top.md", "# Top\n").await;

    add_and_refresh(&vault, "/wiki/bees/queen.md", "# Queen\n").await;

    assert_eq!(
        text_of(&vault, "/wiki/other/index.md").await,
        "# Pages\n* [thing](thing.md)\n"
    );
    let report = vault.wiki_check().await.unwrap();
    assert!(stale_paths(&report).is_empty(), "{report:?}");
}

#[tokio::test]
async fn refresh_and_full_rewrite_agree() {
    let (_d, vault) = declared_vault().await;
    vault.wiki_index().await.unwrap();
    let path = VaultPath::new;
    add_and_refresh(&vault, "/wiki/top.md", "# Top\n").await;
    add_and_refresh(
        &vault,
        "/wiki/bees/bees.md",
        "---\ntitle: Bees\ndescription: All about bees.\n---\nbody\n",
    )
    .await;
    add_and_refresh(&vault, "/wiki/bees/queen.md", "---\ntitle: Queen\n---\n").await;
    add_and_refresh(&vault, "/wiki/bees/hive/comb.md", "# Comb\n").await;
    add_and_refresh(&vault, "/wiki/ants/deep/worker.md", "# Worker\n").await;
    add_and_refresh(&vault, "/wiki/sources/paper.md", "# Paper\n").await;

    // A move to a new folder, then a move that empties a folder.
    for (from, to) in [
        ("/wiki/bees/queen.md", "/wiki/wasps/queen.md"),
        ("/wiki/ants/deep/worker.md", "/wiki/bees/hive/worker.md"),
    ] {
        vault.rename_note(&path(from), &path(to)).await.unwrap();
        vault
            .wiki_refresh_index(&[path(from), path(to)])
            .await
            .unwrap();
    }

    // A description edit on a page and on a group page.
    for (page, text) in [
        (
            "/wiki/top.md",
            "---\ntitle: Top\ndescription: The top.\n---\n",
        ),
        (
            "/wiki/bees/bees.md",
            "---\ntitle: Bees\ndescription: Bees, revised.\n---\n",
        ),
    ] {
        vault.save_note(&path(page), text).await.unwrap();
        vault.wiki_refresh_index(&[path(page)]).await.unwrap();
    }

    // A delete that empties a nested folder.
    vault
        .delete_note(&path("/wiki/bees/hive/comb.md"))
        .await
        .unwrap();
    vault
        .delete_note(&path("/wiki/bees/hive/worker.md"))
        .await
        .unwrap();
    vault
        .wiki_refresh_index(&[
            path("/wiki/bees/hive/comb.md"),
            path("/wiki/bees/hive/worker.md"),
        ])
        .await
        .unwrap();

    let check = vault.wiki_check().await.unwrap();
    assert!(stale_paths(&check).is_empty(), "{check:?}");
    let report = vault.wiki_index().await.unwrap();
    assert!(report.written.is_empty(), "{report:?}");
    assert!(report.removed.is_empty(), "{report:?}");
    assert!(!vault.exists(&index("/wiki/ants")).await);
    assert!(!vault.exists(&index("/wiki/bees/hive")).await);
}

#[tokio::test]
async fn stamp_writes_no_index() {
    let (dir, vault) = declared_vault().await;
    add(&vault, "/wiki/top.md", "# Top\n").await;
    add(&vault, "/wiki/bees/queen.md", "# Queen\n").await;
    vault.wiki_index().await.unwrap();
    let read = |folder: &str| {
        let mut file = dir.path().to_path_buf();
        for part in folder.split('/').filter(|p| !p.is_empty()) {
            file.push(part);
        }
        std::fs::read_to_string(file.join("index.md")).unwrap()
    };
    let before = (read("/wiki"), read("/wiki/bees"));

    add(&vault, "/wiki/sources/new.md", "# New source\n").await;
    let stamp = vault.wiki_stamp().await.unwrap();

    assert_eq!(stamp.stamped, vec![VaultPath::new("/wiki/sources/new.md")]);
    assert_eq!((read("/wiki"), read("/wiki/bees")), before);
    let report = vault.wiki_index().await.unwrap();
    assert!(report.written.is_empty(), "{report:?}");
    assert!(report.removed.is_empty(), "{report:?}");
}

// ---- Backups of index notes Kimün did not write ----

/// [`declared_vault`] with backups on.
async fn backed_up_vault() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    write_wiki_declaration(&ws, &WikiDeclaration::defaults())
        .await
        .unwrap();
    let mut vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
    vault.backup = true;
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

/// The backup of `parts` (the note's path, one part per folder) made today.
fn backup_of(dir: &TempDir, parts: &[&str]) -> std::path::PathBuf {
    let date = chrono::Utc::now().format("%Y-%m-%d").to_string();
    parts.iter().fold(
        dir.path().join(".kimun").join("backups").join(date),
        |path, part| path.join(part),
    )
}

#[tokio::test]
async fn an_index_run_backs_up_an_index_note_kimun_did_not_write() {
    let (dir, vault) = backed_up_vault().await;
    add(&vault, "/wiki/page.md", "# Page\n").await;
    add(&vault, "/wiki/a/b.md", "# B\n").await;
    add(&vault, "/wiki/index.md", "# My own index\n").await;
    // Kimün's shape, with one line added by hand.
    let edited = "# Pages\n* [b](b.md)\nMy note about b.\n";
    add(&vault, "/wiki/a/index.md", edited).await;

    vault.wiki_index().await.unwrap();

    assert_eq!(
        std::fs::read_to_string(backup_of(&dir, &["wiki", "index.md"])).unwrap(),
        "# My own index\n"
    );
    assert_eq!(
        std::fs::read_to_string(backup_of(&dir, &["wiki", "a", "index.md"])).unwrap(),
        edited
    );
    assert_eq!(
        text_of(&vault, "/wiki/a/index.md").await,
        "# Pages\n* [b](b.md)\n"
    );
}

#[tokio::test]
async fn an_index_run_does_not_back_up_its_own_index_note() {
    let (dir, vault) = backed_up_vault().await;
    add(&vault, "/wiki/page.md", "---\ndescription: A page.\n---\n").await;
    add(&vault, "/wiki/a/b.md", "# B\n").await;
    add(&vault, "/wiki/c/d.md", "# D\n").await;
    vault.wiki_index().await.unwrap();
    assert!(vault.exists(&index("/wiki/c")).await);

    // The refresh overwrites the `/wiki/a` index note. The full run
    // overwrites the root one and deletes the one of `/wiki/c`. A rename
    // would back up the index notes that link to the moved page, so the
    // page is deleted instead.
    add_and_refresh(&vault, "/wiki/a/e.md", "# E\n").await;
    vault
        .delete_note(&VaultPath::new("/wiki/c/d.md"))
        .await
        .unwrap();
    vault.wiki_index().await.unwrap();

    assert!(!vault.exists(&index("/wiki/c")).await);
    // The delete backs up the page, but no index note is backed up.
    for parts in [
        &["wiki", "index.md"][..],
        &["wiki", "a", "index.md"],
        &["wiki", "c", "index.md"],
    ] {
        assert!(!backup_of(&dir, parts).exists(), "{parts:?}");
    }
}

#[tokio::test]
async fn an_index_run_backs_up_a_hand_written_index_note_it_deletes() {
    let (dir, vault) = backed_up_vault().await;
    add(&vault, "/wiki/page.md", "# Page\n").await;
    add(&vault, "/wiki/old/index.md", "# My notes on old things\n").await;
    add(&vault, "/wiki/a/b.md", "# B\n").await;
    vault.wiki_index().await.unwrap();
    assert!(!vault.exists(&index("/wiki/old")).await);
    assert_eq!(
        std::fs::read_to_string(backup_of(&dir, &["wiki", "old", "index.md"])).unwrap(),
        "# My notes on old things\n"
    );

    // The refresh path: the last page leaves a folder whose index note
    // has a line by hand.
    let edited = "# Pages\n* [b](b.md) - Hand text.\n\nSee also the other folder.\n";
    // Edited outside Kimün, as in a plain editor, so no backup is made here.
    std::fs::write(dir.path().join("wiki").join("a").join("index.md"), edited).unwrap();
    // Deleted, not renamed: a rename would back up the index note as a
    // note that links to the page.
    let page = VaultPath::new("/wiki/a/b.md");
    vault.delete_note(&page).await.unwrap();
    vault.wiki_refresh_index(&[page]).await.unwrap();

    assert!(!vault.exists(&index("/wiki/a")).await);
    assert_eq!(
        std::fs::read_to_string(backup_of(&dir, &["wiki", "a", "index.md"])).unwrap(),
        edited
    );
}
