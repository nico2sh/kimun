// Gated with the inner attribute, not only by `#[cfg(test)] mod tests;` in
// lib.rs: `.github/scripts/check-host-fs.py` exempts a file that carries
// `#![cfg(test)]`, and these TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::nfs::VaultPath;
use crate::system::sys;
use crate::{EditOrigin, VaultConfig};

/// A host-absolute path from a `/`-separated literal: `/tmp/ws` is
/// absolute on unix but merely rooted on Windows, where `SystemPath`
/// rejects it.
fn host(unix_style: &str) -> std::path::PathBuf {
    let trimmed = unix_style.trim_start_matches('/');
    if cfg!(windows) {
        std::path::PathBuf::from(format!("C:\\{}", trimmed.replace('/', "\\")))
    } else {
        std::path::PathBuf::from(format!("/{trimmed}"))
    }
}

#[test]
fn new_sets_workspace_index_origin_and_default_inbox() {
    let index = crate::IndexFile::in_dir(&sys(host("/var/cache")), "foo");
    let cfg = VaultConfig::new(sys(host("/tmp/ws")), index.clone(), EditOrigin::Automated);
    assert_eq!(cfg.workspace_path.as_path(), host("/tmp/ws"));
    assert_eq!(cfg.index.path(), index.path());
    assert_eq!(cfg.origin, EditOrigin::Automated);
    assert_eq!(cfg.inbox, VaultPath::new(crate::DEFAULT_INBOX_PATH));
}

#[test]
fn with_inbox_replaces_the_inbox() {
    let cfg = VaultConfig::for_test(sys(host("/tmp/ws"))).with_inbox(VaultPath::new("/capture"));
    assert_eq!(cfg.inbox, VaultPath::new("/capture"));
}

/// The CLI's JSON output needs a note's size and mtime; it asks the vault
/// rather than stat-ing the path, because the vault is what knows where a
/// `VaultPath` really lives.
#[tokio::test]
async fn note_entry_reports_size_and_mtime() {
    use crate::NoteVault;
    let tmp = tempfile::TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(tmp.path())))
        .await
        .unwrap();
    let path = VaultPath::note_path_from("note");
    vault.create_note(&path, "# Note\n").await.unwrap();

    let entry = vault.note_entry(&path).await.unwrap();

    assert_eq!(entry.path, path);
    assert_eq!(entry.size, "# Note\n".len() as u64);
    assert!(entry.modified_secs > 0, "mtime should be populated");

    let missing = vault.note_entry(&VaultPath::note_path_from("absent")).await;
    assert!(missing.is_err(), "a missing note must not report an entry");
    vault.close().await;
}

#[tokio::test]
async fn note_vault_new_opens_the_index_it_is_given() {
    use crate::NoteVault;
    let tmp = tempfile::TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(tmp.path())))
        .await
        .unwrap();
    let expected = tmp.path().join("kimun.sqlite");
    assert!(expected.exists(), "the given index file should be opened");
    drop(vault);
}

#[tokio::test]
async fn note_vault_new_with_an_index_outside_the_workspace() {
    use crate::{IndexFile, NoteVault};
    let workspace = tempfile::TempDir::new().unwrap();
    let cache_dir = tempfile::TempDir::new().unwrap();
    let index = IndexFile::in_dir(&crate::system::sys(cache_dir.path()), "my-vault");
    let vault = NoteVault::new(VaultConfig::new(
        crate::system::sys(workspace.path()),
        index.clone(),
        EditOrigin::Person,
    ))
    .await
    .unwrap();
    assert!(index.exists());
    assert!(!workspace.path().join("kimun.sqlite").exists());
    drop(vault);
}
