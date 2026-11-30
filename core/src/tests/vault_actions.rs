// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::error::VaultError;
use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::note::PropertyValue;
use crate::{NoteVault, VaultAction, VaultConfig, WikiDeclaration};
use tempfile::TempDir;

/// A vault with the given flags and, when `declared`, `/sources` + `/wiki`.
async fn vault_with(backup: bool, declared: bool) -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    if declared {
        let d =
            WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
        write_wiki_declaration(&ws, &d).await.unwrap();
    }
    let vault = NoteVault::new(
        VaultConfig::new(ws)
            .with_backup(backup)
            .with_protected_sources(false),
    )
    .await
    .unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

fn backup_files(dir: &TempDir) -> usize {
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
async fn append_makes_a_backup_even_when_the_vault_has_backups_off() {
    let (dir, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "one\n").await.unwrap();
    assert_eq!(backup_files(&dir), 0);

    vault
        .apply_action(&VaultAction::AppendNote {
            path: p.clone(),
            text: "two".into(),
        })
        .await
        .unwrap();

    assert!(backup_files(&dir) >= 1);
    assert!(vault.get_note_text(&p).await.unwrap().contains("two"));
}

#[tokio::test]
async fn rename_of_a_source_is_refused() {
    let (_d, vault) = vault_with(false, true).await;
    let from = VaultPath::new("/sources/a.md");
    vault.create_note(&from, "x").await.unwrap();

    let res = vault
        .apply_action(&VaultAction::RenameNote {
            from: from.clone(),
            to: VaultPath::new("/b.md"),
        })
        .await;

    assert!(
        matches!(res, Err(VaultError::SourceProtected { .. })),
        "{res:?}"
    );
    assert!(vault.exists(&from).await);
}

#[tokio::test]
async fn create_in_the_sources_folder_is_refused() {
    let (_d, vault) = vault_with(false, true).await;
    let p = VaultPath::new("/sources/new.md");

    let res = vault
        .apply_action(&VaultAction::CreateNote {
            path: p.clone(),
            text: "x".into(),
        })
        .await;

    assert!(
        matches!(res, Err(VaultError::SourceProtected { .. })),
        "{res:?}"
    );
    assert!(!vault.exists(&p).await);
}

#[tokio::test]
async fn create_on_an_existing_note_fails_with_note_exists() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "x").await.unwrap();

    let res = vault
        .apply_action(&VaultAction::CreateNote {
            path: p,
            text: "y".into(),
        })
        .await;

    assert!(matches!(res, Err(VaultError::NoteExists { .. })), "{res:?}");
}

#[tokio::test]
async fn set_property_then_remove_property_round_trips() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "body\n").await.unwrap();

    vault
        .apply_action(&VaultAction::SetProperty {
            path: p.clone(),
            key: "status".into(),
            value: "draft".into(),
        })
        .await
        .unwrap();
    assert_eq!(
        vault.get_property(&p, "status").await.unwrap(),
        Some(Some(PropertyValue::Text("draft".into())))
    );

    vault
        .apply_action(&VaultAction::RemoveProperty {
            path: p.clone(),
            key: "status".into(),
        })
        .await
        .unwrap();
    assert_eq!(vault.get_property(&p, "status").await.unwrap(), None);
}

#[tokio::test]
async fn remove_of_a_missing_property_is_an_error() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "body\n").await.unwrap();

    let err = vault
        .apply_action(&VaultAction::RemoveProperty {
            path: p,
            key: "nokey".into(),
        })
        .await
        .unwrap_err();

    assert!(err.to_string().contains("nokey"), "{err}");
}

#[tokio::test]
async fn append_to_a_missing_note_in_the_sources_folder_is_refused() {
    let (_d, vault) = vault_with(false, true).await;
    let p = VaultPath::new("/sources/new.md");

    let res = vault
        .apply_action(&VaultAction::AppendNote {
            path: p.clone(),
            text: "x".into(),
        })
        .await;

    assert!(
        matches!(res, Err(VaultError::SourceProtected { .. })),
        "{res:?}"
    );
    assert!(!vault.exists(&p).await);
}

#[tokio::test]
async fn rename_into_the_sources_folder_is_refused() {
    let (_d, vault) = vault_with(false, true).await;
    let from = VaultPath::new("/n.md");
    let to = VaultPath::new("/sources/n.md");
    vault.create_note(&from, "keep").await.unwrap();

    let res = vault
        .apply_action(&VaultAction::RenameNote {
            from: from.clone(),
            to: to.clone(),
        })
        .await;

    assert!(
        matches!(res, Err(VaultError::SourceProtected { .. })),
        "{res:?}"
    );
    assert!(vault.exists(&from).await);
    assert!(!vault.exists(&to).await);
    assert_eq!(vault.get_note_text(&from).await.unwrap(), "keep");
}

/// Runs `action` on the note `/sources/s.md`, which exists before the action,
/// and checks that core refuses it and leaves the note as it was.
async fn assert_source_note_unchanged_after(action: impl Fn(VaultPath) -> VaultAction) {
    let (_d, vault) = vault_with(false, true).await;
    let p = VaultPath::new("/sources/s.md");
    let text = "+++\nstatus = \"raw\"\n+++\nbody\n";
    // Written before the guard applies: the fixture vault does not protect
    // sources, only `apply_action` forces it.
    vault.create_note(&p, text).await.unwrap();

    let res = vault.apply_action(&action(p.clone())).await;

    assert!(
        matches!(res, Err(VaultError::SourceProtected { .. })),
        "{res:?}"
    );
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
}

#[tokio::test]
async fn set_property_on_a_source_is_refused() {
    assert_source_note_unchanged_after(|path| VaultAction::SetProperty {
        path,
        key: "status".into(),
        value: "done".into(),
    })
    .await;
}

#[tokio::test]
async fn remove_property_on_a_source_is_refused() {
    assert_source_note_unchanged_after(|path| VaultAction::RemoveProperty {
        path,
        key: "status".into(),
    })
    .await;
}

#[tokio::test]
async fn create_refuses_frontmatter_that_does_not_parse_and_writes_nothing() {
    let (dir, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    let err = vault
        .apply_action(&VaultAction::CreateNote {
            path: p.clone(),
            text: "---\nsummary: Mites: how to count them.\n---\nBody\n".into(),
        })
        .await
        .unwrap_err();
    match err {
        VaultError::InvalidProperty { key, message } => {
            assert_eq!(key, "frontmatter");
            assert!(message.contains("does not parse"), "{message}");
            assert!(message.contains("quotes"), "{message}");
        }
        other => panic!("expected InvalidProperty, got {other:?}"),
    }
    assert!(!vault.exists(&p).await, "no file was written");
    assert!(!dir.path().join("page.md").exists());
}

#[tokio::test]
async fn create_accepts_quoted_frontmatter_and_a_note_without_frontmatter() {
    let (_dir, vault) = vault_with(false, false).await;
    vault
        .apply_action(&VaultAction::CreateNote {
            path: VaultPath::new("quoted.md"),
            text: "---\nsummary: \"Mites: how to count them.\"\nsources: []\n---\nBody\n".into(),
        })
        .await
        .unwrap();
    vault
        .apply_action(&VaultAction::CreateNote {
            path: VaultPath::new("plain.md"),
            text: "Just text: with a colon\n".into(),
        })
        .await
        .unwrap();
    assert!(vault.exists(&VaultPath::new("quoted.md")).await);
    assert!(vault.exists(&VaultPath::new("plain.md")).await);
}
