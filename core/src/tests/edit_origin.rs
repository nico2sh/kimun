// Gated with the inner attribute: the backup count walks the directory with
// `std::fs`.
#![cfg(test)]

use tempfile::TempDir;

use crate::error::VaultError;
use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::{EditOrigin, NoteVault, VaultConfig, WikiDeclaration};

async fn open(origin: EditOrigin) -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    write_wiki_declaration(&ws, &WikiDeclaration::defaults())
        .await
        .unwrap();
    let config = VaultConfig {
        origin,
        ..VaultConfig::for_test(ws)
    };
    let vault = NoteVault::new(config).await.unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

/// How many backup files the vault wrote.
fn backup_count(dir: &TempDir) -> usize {
    let mut count = 0;
    let mut stack = vec![dir.path().join(".kimun").join("backups")];
    while let Some(d) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in read.flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                count += 1;
            }
        }
    }
    count
}

#[tokio::test]
async fn person_origin_takes_no_backup() {
    let (dir, vault) = open(EditOrigin::Person).await;
    let path = VaultPath::new("/n.md");
    vault.create_note(&path, "one").await.unwrap();
    vault.save_note(&path, "two").await.unwrap();
    assert_eq!(backup_count(&dir), 0);
}

#[tokio::test]
async fn automated_origin_backs_up_before_overwrite() {
    let (dir, vault) = open(EditOrigin::Automated).await;
    let path = VaultPath::new("/n.md");
    vault.create_note(&path, "one").await.unwrap();
    vault.save_note(&path, "two").await.unwrap();
    assert_eq!(backup_count(&dir), 1);
}

#[tokio::test]
async fn automated_origin_refuses_a_protected_source() {
    let (_dir, vault) = open(EditOrigin::Automated).await;
    let source = VaultPath::new("/wiki/sources/a.md");
    vault.create_note(&source, "source text").await.unwrap();
    let err = vault.save_note(&source, "changed").await.unwrap_err();
    assert!(matches!(err, VaultError::SourceProtected { .. }), "{err:?}");
    assert_eq!(vault.get_note_text(&source).await.unwrap(), "source text");
}

#[tokio::test]
async fn person_origin_can_change_a_protected_source() {
    let (_dir, vault) = open(EditOrigin::Person).await;
    let source = VaultPath::new("/wiki/sources/a.md");
    vault.create_note(&source, "source text").await.unwrap();
    vault.save_note(&source, "changed").await.unwrap();
    assert_eq!(vault.get_note_text(&source).await.unwrap(), "changed");
}

#[tokio::test]
async fn with_inbox_sets_the_quick_note_folder() {
    let dir = TempDir::new().unwrap();
    let root = crate::system::sys(dir.path());
    let config = VaultConfig::for_test(root).with_inbox(VaultPath::new("/capture"));
    let vault = NoteVault::new(config).await.unwrap();
    assert_eq!(vault.inbox_path(), &VaultPath::new("/capture"));
    let note = vault.quick_note("x").await.unwrap();
    assert!(note.path.to_string().starts_with("/capture/"));
}
