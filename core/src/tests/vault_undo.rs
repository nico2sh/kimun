// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::{NoteVault, UndoRecord, VaultAction, VaultConfig, WikiDeclaration};
use tempfile::TempDir;

/// A vault with backups off (Ask forces them on) and, when `declared`,
/// `/sources` + `/wiki`.
async fn vault(declared: bool) -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    if declared {
        let d =
            WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
        write_wiki_declaration(&ws, &d).await.unwrap();
    }
    let vault = NoteVault::new(VaultConfig::new(ws).with_backup(false))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

fn p(s: &str) -> VaultPath {
    VaultPath::note_path_from(s)
}

fn append(path: &VaultPath, text: &str) -> VaultAction {
    VaultAction::AppendNote {
        path: path.clone(),
        text: text.into(),
    }
}

fn create(path: &VaultPath, text: &str) -> VaultAction {
    VaultAction::CreateNote {
        path: path.clone(),
        text: text.into(),
        source: None,
    }
}

/// Runs `actions` in order as one group, stopping at the first failure, and
/// gives the record.
async fn run(vault: &NoteVault, actions: &[VaultAction]) -> UndoRecord {
    let mut rec = UndoRecord::default();
    for action in actions {
        if vault
            .apply_action_recorded(action, "test", &mut rec)
            .await
            .is_err()
        {
            break;
        }
    }
    rec
}

async fn text(vault: &NoteVault, path: &VaultPath) -> String {
    vault.get_note_text(path).await.unwrap()
}

/// The text the index holds for `path`, all chunks joined.
async fn indexed(vault: &NoteVault, path: &VaultPath) -> String {
    vault
        .get_note_chunks(path)
        .await
        .unwrap()
        .into_values()
        .flatten()
        .map(|c| c.text)
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn undo_restores_changed_notes_and_removes_created_ones() {
    let (_d, vault) = vault(false).await;
    let a = p("a");
    let b = p("b");
    vault.create_note(&a, "one\n").await.unwrap();

    let rec = run(&vault, &[append(&a, "two"), create(&b, "new page")]).await;
    assert_eq!(rec.created, vec![b.clone()]);
    assert_eq!(rec.changed.len(), 1);
    assert!(indexed(&vault, &a).await.contains("two"));

    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(report.restored, vec![a.clone()]);
    assert_eq!(report.removed, vec![b.clone()]);
    assert!(report.skipped.is_empty());
    assert!(!report.partial);
    assert_eq!(text(&vault, &a).await, "one\n");
    assert!(!vault.exists(&b).await);
    // The index follows the files.
    assert!(!indexed(&vault, &a).await.contains("two"));
    assert!(indexed(&vault, &b).await.is_empty());
}

#[tokio::test]
async fn undo_of_an_append_that_created_its_note_removes_it() {
    let (_d, vault) = vault(false).await;
    let a = p("a");
    let rec = run(&vault, &[append(&a, "first"), append(&a, "second")]).await;
    assert_eq!(rec.created, vec![a.clone()]);
    assert!(rec.changed.is_empty(), "a created note keeps no backup");
    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(report.removed, vec![a.clone()]);
    assert!(!vault.exists(&a).await);
}

#[tokio::test]
async fn undo_skips_a_note_edited_after_the_group() {
    let (_d, vault) = vault(false).await;
    let a = p("a");
    let b = p("b");
    vault.create_note(&a, "a1\n").await.unwrap();
    vault.create_note(&b, "b1\n").await.unwrap();
    let rec = run(&vault, &[append(&a, "a2"), append(&b, "b2")]).await;

    vault.save_note(&a, "mine\n").await.unwrap();

    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(text(&vault, &a).await, "mine\n", "the user's edit stays");
    assert_eq!(text(&vault, &b).await, "b1\n", "the rest is restored");
    assert_eq!(report.restored, vec![b.clone()]);
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].0, a);
}

#[tokio::test]
async fn undo_after_a_failed_item_restores_only_what_ran() {
    let (_d, vault) = vault(false).await;
    let a = p("a");
    let c = p("c");
    let d = p("d");
    vault.create_note(&a, "a1\n").await.unwrap();
    vault.create_note(&c, "c1\n").await.unwrap();
    // The create of `c` fails: it exists. `d` never runs.
    let rec = run(
        &vault,
        &[append(&a, "a2"), create(&c, "clash"), create(&d, "never")],
    )
    .await;
    assert!(!vault.exists(&d).await);

    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(report.restored, vec![a.clone()]);
    assert!(report.removed.is_empty());
    assert!(report.skipped.is_empty());
    assert_eq!(text(&vault, &a).await, "a1\n");
    assert_eq!(text(&vault, &c).await, "c1\n");
}

#[tokio::test]
async fn undo_report_lists_skipped_notes() {
    let (_d, vault) = vault(false).await;
    let a = p("a");
    let b = p("b");
    let n = p("n");
    vault.create_note(&a, "a1\n").await.unwrap();
    vault.create_note(&b, "b1\n").await.unwrap();
    let rec = run(
        &vault,
        &[append(&a, "a2"), append(&b, "b2"), create(&n, "new")],
    )
    .await;

    vault.save_note(&a, "mine a\n").await.unwrap();
    vault
        .save_note(&n, "my words in the new note\n")
        .await
        .unwrap();
    vault.delete_note(&b).await.unwrap();

    let report = vault.undo(&rec).await.unwrap();
    let skipped: Vec<&VaultPath> = report.skipped.iter().map(|(p, _)| p).collect();
    assert_eq!(skipped, vec![&a, &b, &n]);
    for (path, reason) in &report.skipped {
        assert!(!reason.is_empty(), "{path} has a reason");
    }
    assert!(
        report.skipped[1].1.contains("deleted"),
        "{:?}",
        report.skipped
    );
    assert!(report.restored.is_empty());
    assert!(report.removed.is_empty(), "an edited new note is kept");
    assert!(vault.exists(&n).await);
    assert!(!vault.exists(&b).await, "a deleted note stays deleted");
}

#[tokio::test]
async fn undo_of_a_rename_puts_the_note_and_its_links_back() {
    let (_d, vault) = vault(false).await;
    let from = p("f/a");
    let to = p("g/b");
    let linker = p("linker");
    vault.create_note(&from, "body\n").await.unwrap();
    vault.create_note(&linker, "see [[a]]\n").await.unwrap();

    let rec = run(
        &vault,
        &[VaultAction::RenameNote {
            from: from.clone(),
            to: to.clone(),
        }],
    )
    .await;
    assert_ne!(text(&vault, &linker).await, "see [[a]]\n", "the link moved");
    assert_eq!(rec.created, vec![to.clone()]);

    let report = vault.undo(&rec).await.unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert_eq!(text(&vault, &from).await, "body\n");
    assert_eq!(text(&vault, &linker).await, "see [[a]]\n");
    assert!(!vault.exists(&to).await);
    assert_eq!(report.removed, vec![to]);
    assert!(report.restored.iter().any(|r| r.is_like(&from)));
    // A rewritten note is named as the index names it.
    assert!(report.restored.iter().any(|r| r.is_like(&linker)));
    assert!(indexed(&vault, &from).await.contains("body"));
}

#[tokio::test]
async fn undo_of_a_rename_reports_the_pair() {
    let (_d, vault) = vault(false).await;
    let from = p("a");
    let to = p("b");
    vault.create_note(&from, "body\n").await.unwrap();
    let rec = run(
        &vault,
        &[VaultAction::RenameNote {
            from: from.clone(),
            to: to.clone(),
        }],
    )
    .await;
    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(report.renamed.len(), 1, "{report:?}");
    assert!(report.renamed[0].0.is_like(&to));
    assert!(report.renamed[0].1.is_like(&from));
}

#[tokio::test]
async fn undo_of_a_rename_whose_new_note_was_edited_leaves_the_rename_in_place() {
    let (_d, vault) = vault(false).await;
    let from = p("a");
    let to = p("b");
    let linker = p("linker");
    vault.create_note(&from, "body\n").await.unwrap();
    vault.create_note(&linker, "see [[a]]\n").await.unwrap();
    let rec = run(
        &vault,
        &[VaultAction::RenameNote {
            from: from.clone(),
            to: to.clone(),
        }],
    )
    .await;
    let linked = text(&vault, &linker).await;
    vault.save_note(&to, "body\nedited\n").await.unwrap();

    let report = vault.undo(&rec).await.unwrap();
    assert!(!vault.exists(&from).await, "the old note is not put back");
    assert_eq!(text(&vault, &to).await, "body\nedited\n");
    assert_eq!(text(&vault, &linker).await, linked, "links still reach b");
    assert!(report.restored.is_empty(), "{report:?}");
    assert!(report.removed.is_empty(), "{report:?}");
    assert!(report.renamed.is_empty(), "{report:?}");
    let reason_of = |path: &VaultPath| {
        report
            .skipped
            .iter()
            .find(|(p, _)| p.is_like(path))
            .map(|(_, r)| r.clone())
            .unwrap_or_else(|| panic!("{path} not skipped: {report:?}"))
    };
    assert!(reason_of(&to).contains("edited"), "{}", reason_of(&to));
    assert!(reason_of(&from).contains("b"), "{}", reason_of(&from));
    reason_of(&linker);
}

#[tokio::test]
async fn undo_of_a_rename_whose_new_note_was_deleted_does_not_bring_the_old_one_back() {
    let (_d, vault) = vault(false).await;
    let from = p("a");
    let to = p("b");
    vault.create_note(&from, "body\n").await.unwrap();
    let rec = run(
        &vault,
        &[VaultAction::RenameNote {
            from: from.clone(),
            to: to.clone(),
        }],
    )
    .await;
    vault.delete_note(&to).await.unwrap();
    let report = vault.undo(&rec).await.unwrap();
    assert!(!vault.exists(&from).await);
    assert!(
        report.skipped.iter().any(|(p, _)| p.is_like(&from)),
        "{report:?}"
    );
    assert!(
        report.skipped.iter().any(|(p, _)| p.is_like(&to)),
        "{report:?}"
    );
}

#[tokio::test]
async fn undo_of_a_rename_whose_old_path_is_taken_leaves_the_rename_in_place() {
    let (_d, vault) = vault(false).await;
    let from = p("a");
    let to = p("b");
    vault.create_note(&from, "body\n").await.unwrap();
    let rec = run(
        &vault,
        &[VaultAction::RenameNote {
            from: from.clone(),
            to: to.clone(),
        }],
    )
    .await;
    vault.create_note(&from, "a new note\n").await.unwrap();

    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(text(&vault, &to).await, "body\n", "the moved note stays");
    assert_eq!(text(&vault, &from).await, "a new note\n");
    assert!(report.removed.is_empty(), "{report:?}");
    assert!(report.renamed.is_empty(), "{report:?}");
    let reason = report
        .skipped
        .iter()
        .find(|(p, _)| p.is_like(&to))
        .map(|(_, r)| r.clone())
        .unwrap_or_else(|| panic!("b not skipped: {report:?}"));
    assert!(reason.contains("made at"), "{reason}");
    assert!(
        report.skipped.iter().any(|(p, _)| p.is_like(&from)),
        "{report:?}"
    );
}

#[tokio::test]
async fn undo_restores_a_renamed_note_whose_folder_was_removed() {
    let (dir, vault) = vault(false).await;
    let from = p("f/a");
    let to = p("b");
    vault.create_note(&from, "body\n").await.unwrap();
    let rec = run(
        &vault,
        &[VaultAction::RenameNote {
            from: from.clone(),
            to: to.clone(),
        }],
    )
    .await;
    let folder = dir.path().join("f");
    if folder.exists() {
        std::fs::remove_dir_all(&folder).unwrap();
    }

    let report = vault.undo(&rec).await.unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert_eq!(text(&vault, &from).await, "body\n");
    assert!(!vault.exists(&to).await);
}

#[tokio::test]
async fn undo_skips_a_note_whose_backup_was_purged_and_says_why() {
    let (_d, vault) = vault(false).await;
    let a = p("a");
    let b = p("b");
    vault.create_note(&a, "a1\n").await.unwrap();
    vault.create_note(&b, "b1\n").await.unwrap();
    let rec = run(&vault, &[append(&a, "a2"), append(&b, "b2")]).await;
    let gone = rec.changed.iter().find(|r| r.note == a).unwrap();
    std::fs::remove_file(gone.file.as_path()).unwrap();

    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(report.restored, vec![b.clone()]);
    assert_eq!(report.skipped.len(), 1);
    let (path, reason) = &report.skipped[0];
    assert_eq!(path, &a);
    assert!(reason.contains("backup"), "{reason}");
    assert!(
        reason.contains(&crate::system::path_to_string(gone.file.as_path())),
        "{reason}"
    );
}

#[tokio::test]
async fn an_action_that_cannot_be_recorded_marks_the_record_partial() {
    let (dir, vault) = vault(true).await;
    std::fs::create_dir_all(dir.path().join("sources")).unwrap();
    std::fs::write(dir.path().join("sources").join("s.md"), "# S\n").unwrap();
    vault.recreate_index().await.unwrap();
    let rec = run(&vault, &[VaultAction::StampSources]).await;
    assert!(rec.partial);
    assert!(rec.changed.is_empty());
    let report = vault.undo(&rec).await.unwrap();
    assert!(report.partial);
}

#[tokio::test]
async fn the_last_record_survives_a_new_handle() {
    let (dir, vault) = vault(false).await;
    let a = p("a");
    vault.create_note(&a, "a1\n").await.unwrap();
    let rec = run(&vault, &[append(&a, "a2"), create(&p("n"), "new")]).await;
    vault.save_undo_record(&rec).await.unwrap();

    let again = NoteVault::new(VaultConfig::new(crate::system::sys(dir.path())))
        .await
        .unwrap();
    assert_eq!(again.load_undo_record().await.unwrap(), Some(rec));
    again.clear_undo_record().await.unwrap();
    assert_eq!(again.load_undo_record().await.unwrap(), None);
}

#[tokio::test]
async fn a_record_older_than_the_backups_is_dropped() {
    let (_d, vault) = vault(false).await;
    let a = p("a");
    vault.create_note(&a, "a1\n").await.unwrap();
    let rec = run(&vault, &[append(&a, "a2")]).await;
    let old = chrono::Utc::now().date_naive() - chrono::Duration::days(31);
    vault.save_undo_record_on(&rec, old).await.unwrap();
    assert_eq!(vault.load_undo_record().await.unwrap(), None);
}

// ── overwrite, delete, journal append ──

#[tokio::test]
async fn undo_of_an_overwrite_puts_the_old_text_back() {
    let (_d, vault) = vault(false).await;
    let a = p("a");
    vault.create_note(&a, "old text\n").await.unwrap();

    let rec = run(
        &vault,
        &[VaultAction::OverwriteNote {
            path: a.clone(),
            text: "new text\n".into(),
            expected_hash: Some(crate::note_text_hash("old text\n")),
        }],
    )
    .await;
    assert_eq!(rec.changed.len(), 1);
    assert!(rec.created.is_empty());
    assert_eq!(text(&vault, &a).await, "new text\n");

    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(report.restored, vec![a.clone()]);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert_eq!(text(&vault, &a).await, "old text\n");
    assert!(indexed(&vault, &a).await.contains("old text"));
}

#[tokio::test]
async fn undo_of_a_delete_brings_the_note_back_from_its_backup() {
    let (_d, vault) = vault(false).await;
    let a = p("a");
    vault.create_note(&a, "keep me\n").await.unwrap();

    let rec = run(
        &vault,
        &[VaultAction::DeleteNote {
            path: a.clone(),
            expected_hash: Some(crate::note_text_hash("keep me\n")),
        }],
    )
    .await;
    assert!(!vault.exists(&a).await);
    assert_eq!(rec.changed.len(), 1);
    assert!(rec.created.is_empty());

    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(report.restored, vec![a.clone()]);
    assert!(report.removed.is_empty(), "a deleted note is restored");
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert_eq!(text(&vault, &a).await, "keep me\n");
    assert!(indexed(&vault, &a).await.contains("keep me"));
}

#[tokio::test]
async fn undo_of_a_journal_append_that_made_the_entry_removes_it() {
    let (_d, vault) = vault(false).await;
    let entry = vault
        .journal_path()
        .append(&VaultPath::note_path_from("2026-11-30"));

    let rec = run(
        &vault,
        &[VaultAction::JournalAppend {
            date: Some("2026-11-30".into()),
            text: "Met Ana.".into(),
        }],
    )
    .await;
    assert!(vault.exists(&entry).await);
    assert_eq!(rec.created.len(), 1);
    assert!(rec.created[0].is_like(&entry));
    assert!(
        rec.changed.is_empty(),
        "the created entry wins over its backup"
    );

    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(report.removed.len(), 1);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert!(!vault.exists(&entry).await);
}

#[tokio::test]
async fn undo_of_a_journal_append_to_an_existing_entry_restores_it() {
    let (_d, vault) = vault(false).await;
    let entry = vault
        .journal_path()
        .append(&VaultPath::note_path_from("2026-11-30"));
    vault
        .create_note(&entry, "# 2026-11-30\n\nFirst.")
        .await
        .unwrap();

    let rec = run(
        &vault,
        &[VaultAction::JournalAppend {
            date: Some("2026-11-30".into()),
            text: "Second.".into(),
        }],
    )
    .await;
    assert_eq!(rec.changed.len(), 1);

    let report = vault.undo(&rec).await.unwrap();
    assert_eq!(report.restored.len(), 1);
    assert_eq!(text(&vault, &entry).await, "# 2026-11-30\n\nFirst.");
}
