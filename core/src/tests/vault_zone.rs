// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::{NoteVault, VaultConfig, WikiDeclaration, Zone};
use tempfile::TempDir;

async fn vault_with(declared: bool) -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    if declared {
        let declaration = WikiDeclaration::with_folders(
            &VaultPath::new("/wiki/sources"),
            &VaultPath::new("/wiki"),
        );
        write_wiki_declaration(&ws, &declaration).await.unwrap();
    }
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

async fn zone(vault: &NoteVault, path: &str) -> Zone {
    vault
        .zone_of(&VaultPath::note_path_from(path))
        .await
        .unwrap()
}

#[tokio::test]
async fn zone_of_a_source_page_and_a_free_note() {
    let (_d, vault) = vault_with(true).await;
    assert_eq!(zone(&vault, "/wiki/sources/a").await, Zone::Sources);
    assert_eq!(zone(&vault, "/wiki/topic").await, Zone::Wiki);
    assert_eq!(zone(&vault, "/ideas/b").await, Zone::General);
    // The schema note is a normal note for the user.
    assert_eq!(zone(&vault, "/wiki/schema").await, Zone::General);
}

#[tokio::test]
async fn zone_of_everything_is_general_without_a_wiki() {
    let (_d, vault) = vault_with(false).await;
    for p in ["/wiki/sources/a", "/wiki/topic", "/wiki/log", "/x"] {
        assert_eq!(zone(&vault, p).await, Zone::General, "{p}");
    }
}

#[tokio::test]
async fn sources_win_over_wiki_inside_the_wiki_folder() {
    let (_d, vault) = vault_with(true).await;
    assert_eq!(zone(&vault, "/wiki/sources/deep/page").await, Zone::Sources);
    // A reserved name inside the sources folder is still a source.
    assert_eq!(zone(&vault, "/wiki/sources/index").await, Zone::Sources);
}

#[tokio::test]
async fn zone_of_the_log_and_index_notes_is_wiki() {
    let (_d, vault) = vault_with(true).await;
    for p in ["/wiki/log", "/wiki/index", "/wiki/group/index"] {
        assert_eq!(zone(&vault, p).await, Zone::Wiki, "{p}");
    }
}

#[tokio::test]
async fn zone_of_a_path_with_different_case_matches() {
    let (_d, vault) = vault_with(true).await;
    assert_eq!(zone(&vault, "/WIKI/Sources/A").await, Zone::Sources);
    assert_eq!(zone(&vault, "/Wiki/Topic").await, Zone::Wiki);
    assert_eq!(zone(&vault, "/WIKI/LOG").await, Zone::Wiki);
}

#[tokio::test]
async fn zone_of_non_note_paths_under_sources_is_sources() {
    let (_d, vault) = vault_with(true).await;
    for p in [
        "/wiki/sources/x.pdf",
        "/wiki/sources/sub",
        "/wiki/sources/new/later",
    ] {
        let zone = vault.zone_of(&VaultPath::new(p)).await.unwrap();
        assert_eq!(zone, Zone::Sources, "{p}");
    }
}

#[test]
fn zone_labels_are_plain_words() {
    assert_eq!(Zone::Sources.to_string(), "sources");
    assert_eq!(Zone::Wiki.to_string(), "wiki");
    assert_eq!(Zone::General.to_string(), "your notes");
}
