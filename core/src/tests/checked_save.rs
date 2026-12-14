//! The checked save: a save that refuses when the note changed on disk.
#![cfg(test)]

use crate::*;
use tempfile::TempDir;

async fn vault_in(dir: &TempDir) -> NoteVault {
    NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_checked_save_with_the_read_version_writes_and_gives_the_new_one() {
    let dir = TempDir::new().unwrap();
    let vault = vault_in(&dir).await;
    let path = VaultPath::note_path_from("a.md");
    vault.save_note(&path, "one").await.unwrap();

    let (text, version) = vault.load_note_versioned(&path).await.unwrap();
    assert_eq!(text, "one");
    let new = vault
        .save_note_checked(&path, "two", version)
        .await
        .unwrap();

    let (text, after) = vault.load_note_versioned(&path).await.unwrap();
    assert_eq!(text, "two");
    assert_eq!(new, after);
}

#[tokio::test]
async fn a_checked_save_after_an_outside_write_refuses_with_note_changed() {
    let dir = TempDir::new().unwrap();
    let vault = vault_in(&dir).await;
    let path = VaultPath::note_path_from("a.md");
    vault.save_note(&path, "one").await.unwrap();
    let (_, version) = vault.load_note_versioned(&path).await.unwrap();

    vault.save_note(&path, "outside").await.unwrap();
    let err = vault
        .save_note_checked(&path, "mine", version)
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::NoteChanged { .. }), "{err:?}");
    assert_eq!(vault.get_note_text(&path).await.unwrap(), "outside");
}

#[tokio::test]
async fn a_checked_save_of_a_deleted_note_refuses_with_note_gone() {
    let dir = TempDir::new().unwrap();
    let vault = vault_in(&dir).await;
    let path = VaultPath::note_path_from("a.md");
    vault.save_note(&path, "one").await.unwrap();
    let (_, version) = vault.load_note_versioned(&path).await.unwrap();

    tokio::fs::remove_file(dir.path().join("a.md"))
        .await
        .unwrap();
    let err = vault
        .save_note_checked(&path, "mine", version)
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::NoteGone { .. }), "{err:?}");
    assert!(!dir.path().join("a.md").exists());
}

#[tokio::test]
async fn a_crlf_note_keeps_one_version_through_a_checked_save() {
    let dir = TempDir::new().unwrap();
    tokio::fs::write(dir.path().join("a.md"), "alpha\r\nbeta\r\n")
        .await
        .unwrap();
    let vault = vault_in(&dir).await;
    let path = VaultPath::note_path_from("a.md");

    let (_, version) = vault.load_note_versioned(&path).await.unwrap();
    let v2 = vault
        .save_note_checked(&path, "alpha\ngamma\n", version)
        .await
        .unwrap();
    let (raw, read) = vault.load_note_versioned(&path).await.unwrap();
    assert!(raw.contains("\r\n"), "the note keeps its endings");
    assert_eq!(v2, read);
    vault
        .save_note_checked(&path, "alpha\ndelta\n", read)
        .await
        .unwrap();
}

#[tokio::test]
async fn the_version_of_a_plain_save_matches_the_next_read() {
    let dir = TempDir::new().unwrap();
    let vault = vault_in(&dir).await;
    let path = VaultPath::note_path_from("a.md");
    let (_, content) = vault.save_note(&path, "text").await.unwrap();
    let (_, version) = vault.load_note_versioned(&path).await.unwrap();
    assert_eq!(content.version(), version);
}

#[tokio::test]
async fn two_checked_saves_from_one_version_write_once() {
    let dir = TempDir::new().unwrap();
    let vault = vault_in(&dir).await;
    let path = VaultPath::note_path_from("a.md");
    vault.save_note(&path, "one").await.unwrap();
    let (_, version) = vault.load_note_versioned(&path).await.unwrap();

    let (a, b) = tokio::join!(
        vault.save_note_checked(&path, "first", version),
        vault.save_note_checked(&path, "second", version),
    );
    let oks = [&a, &b].iter().filter(|r| r.is_ok()).count();
    assert_eq!(oks, 1, "{a:?} {b:?}");
    let err = if a.is_err() { a } else { b }.unwrap_err();
    assert!(matches!(err, VaultError::NoteChanged { .. }), "{err:?}");
}

#[tokio::test]
async fn the_conflict_copy_sits_beside_the_note() {
    let dir = TempDir::new().unwrap();
    let vault = vault_in(&dir).await;
    let path = VaultPath::note_path_from("notes/todo.md");
    let copy = path.conflict_copy();
    assert_eq!(copy, VaultPath::note_path_from("notes/todo-conflict.md"));

    let first = vault
        .create_note_avoiding_conflicts(&copy, "one")
        .await
        .unwrap();
    assert_eq!(first, copy);
    let second = vault
        .create_note_avoiding_conflicts(&copy, "two")
        .await
        .unwrap();
    assert_ne!(second, copy);
    assert_eq!(second.get_parent_path().0, copy.get_parent_path().0);
    assert_eq!(vault.get_note_text(&second).await.unwrap(), "two");
    assert!(second.get_clean_name().starts_with("todo-conflict"));
}
