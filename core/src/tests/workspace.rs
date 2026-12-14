//! The Workspace entry as `config.toml` stores it, and opening a Workspace
//! from it.

// Gated with the inner attribute: the tests make folders with `std::fs`.
#![cfg(test)]

use chrono::Utc;
use tempfile::TempDir;

use crate::error::VaultError;
use crate::nfs::VaultPath;
use crate::system::{sys, SystemPath};
use crate::workspace::WorkspaceEntry;
use crate::{EditOrigin, DEFAULT_INBOX_PATH};

fn entry_at(path: &str) -> WorkspaceEntry {
    WorkspaceEntry {
        path: path.into(),
        created: Utc::now(),
        quick_note_path: None,
        inbox_path: None,
        file_key: None,
        resolved_path: None,
    }
}

fn abs(dir: &TempDir, name: &str) -> SystemPath {
    sys(dir.path()).join(name)
}

#[test]
fn entry_from_026_config_keeps_its_index_file() {
    let dir = TempDir::new().unwrap();
    let cache = abs(&dir, "cache");
    let root = abs(&dir, "notes");
    let toml_text = format!(
        "path = {:?}\ncreated = \"2024-01-01T00:00:00Z\"\nlast_paths = []\n",
        root.to_string()
    );
    let entry: WorkspaceEntry = toml::from_str(&toml_text).unwrap();
    let ws = entry.workspace("work").unwrap();
    assert_eq!(ws.index_file(&cache).path(), &cache.join("work.kimuncache"));
}

#[test]
fn file_key_names_the_index_file() {
    let dir = TempDir::new().unwrap();
    let cache = abs(&dir, "cache");
    let mut entry = entry_at(&abs(&dir, "notes").to_string());
    entry.file_key = Some("a1b2c3d4e5f6".to_string());
    let ws = entry.workspace("work").unwrap();
    assert_eq!(
        ws.index_file(&cache).path(),
        &cache.join("a1b2c3d4e5f6.kimuncache")
    );
}

#[test]
fn serializing_an_entry_writes_no_last_paths() {
    let entry = entry_at("/abs/notes");
    assert!(!toml::to_string(&entry).unwrap().contains("last_paths"));
}

#[test]
fn relative_entry_is_not_a_workspace() {
    let entry = entry_at("notes");
    assert!(entry.workspace("w").is_err());
}

#[test]
fn resolve_against_makes_a_relative_entry_usable() {
    let dir = TempDir::new().unwrap();
    let base = sys(dir.path());
    let mut entry = entry_at("notes");
    entry.resolve_against(&base);
    assert_eq!(entry.workspace("w").unwrap().root(), &base.join("notes"));
}

#[test]
fn resolve_against_leaves_an_absolute_entry_alone() {
    let dir = TempDir::new().unwrap();
    let mut entry = entry_at(&abs(&dir, "notes").to_string());
    entry.resolve_against(&sys(dir.path()));
    assert_eq!(entry.resolved_path, None);
}

#[test]
fn entry_defaults_inbox_and_quick_note() {
    let dir = TempDir::new().unwrap();
    let ws = entry_at(&abs(&dir, "notes").to_string())
        .workspace("w")
        .unwrap();
    assert_eq!(ws.inbox(), &VaultPath::new(DEFAULT_INBOX_PATH));
    assert_eq!(ws.quick_note(), &VaultPath::root());
}

#[tokio::test]
async fn open_puts_the_index_in_the_cache_dir_and_uses_the_inbox() {
    let dir = TempDir::new().unwrap();
    let cache = abs(&dir, "cache");
    let root = abs(&dir, "notes");
    std::fs::create_dir_all(cache.as_path()).unwrap();
    std::fs::create_dir_all(root.as_path()).unwrap();
    let mut entry = entry_at(&root.to_string());
    entry.inbox_path = Some("/capture".to_string());
    let ws = entry.workspace("work").unwrap();
    let vault = ws.open(&cache, EditOrigin::Person).await.unwrap();
    vault.validate_and_init().await.unwrap();
    assert!(cache.join("work.kimuncache").as_path().exists());
    assert!(!root.join("kimun.sqlite").as_path().exists());
    assert_eq!(vault.inbox_path(), &VaultPath::new("/capture"));
    vault.close().await;
}

#[tokio::test]
async fn open_of_a_missing_folder_names_the_path() {
    let dir = TempDir::new().unwrap();
    let cache = abs(&dir, "cache");
    let root = abs(&dir, "missing");
    let ws = entry_at(&root.to_string()).workspace("w").unwrap();
    let err = ws.open(&cache, EditOrigin::Person).await.unwrap_err();
    match err {
        VaultError::VaultPathNotFound { path } => assert_eq!(path, root.to_string()),
        other => panic!("expected VaultPathNotFound, got {other:?}"),
    }
}
