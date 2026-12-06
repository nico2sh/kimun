// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

//! The effect a vault action reports: what it created, changed, moved and
//! deleted, as core saw it happen.

use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::{
    ActionEffect, NoteChange, NoteVault, RegroupFolder, RegroupPlan, UndoRecord, VaultAction,
    VaultConfig, WikiDeclaration,
};
use tempfile::TempDir;

/// A vault that declares `/sources` and `/wiki`.
async fn vault() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let d = WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
    write_wiki_declaration(&ws, &d).await.unwrap();
    let vault = NoteVault::new(VaultConfig::new(ws).with_protected_sources(false))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

fn p(s: &str) -> VaultPath {
    VaultPath::note_path_from(s)
}

async fn add(vault: &NoteVault, path: &str, text: &str) {
    vault.create_note(&p(path), text).await.unwrap();
}

async fn effect_of(vault: &NoteVault, action: &VaultAction) -> ActionEffect {
    let mut rec = UndoRecord::default();
    vault
        .apply_action_recorded(action, "kimun", &mut rec)
        .await
        .unwrap()
        .effect
}

/// The effect in words, paths compared without case.
fn words(effect: &ActionEffect) -> Vec<String> {
    effect
        .changes
        .iter()
        .map(|c| match c {
            NoteChange::Created(p) => format!("created {}", p.canonical()),
            NoteChange::Changed(p) => format!("changed {}", p.canonical()),
            NoteChange::Written(p) => format!("written {}", p.canonical()),
            NoteChange::Renamed { from, to } => {
                format!("renamed {} {}", from.canonical(), to.canonical())
            }
            NoteChange::Deleted(p) => format!("deleted {}", p.canonical()),
        })
        .collect()
}

fn w(kind: &str, path: &str) -> String {
    format!("{kind} {}", p(path).canonical())
}

fn rn(from: &str, to: &str) -> String {
    format!("renamed {} {}", p(from).canonical(), p(to).canonical())
}

/// The index of each action kind. The match has no wildcard: a new kind
/// does not compile until it is listed here and given a case below.
fn kind(action: &VaultAction) -> usize {
    match action {
        VaultAction::CreateNote { .. } => 0,
        VaultAction::AppendNote { .. } => 1,
        VaultAction::RenameNote { .. } => 2,
        VaultAction::SetProperty { .. } => 3,
        VaultAction::RemoveProperty { .. } => 4,
        VaultAction::ReviseNote { .. } => 5,
        VaultAction::AddToList { .. } => 6,
        VaultAction::StampSources => 7,
        VaultAction::Regroup(_) => 8,
        VaultAction::CiteSource { .. } => 9,
        VaultAction::AddLogEntry { .. } => 10,
        VaultAction::OverwriteNote { .. } => 11,
        VaultAction::DeleteNote { .. } => 12,
        VaultAction::JournalAppend { .. } => 13,
    }
}
const KINDS: usize = 14;

#[tokio::test]
async fn every_action_kind_reports_what_it_did() {
    let (_d, vault) = vault().await;
    add(&vault, "/notes/a", "one\n").await;
    add(&vault, "/notes/old", "old\n").await;
    add(&vault, "/notes/s", "+++\nk = \"v\"\n+++\nbody\n").await;
    add(&vault, "/notes/r", "two\n").await;
    add(&vault, "/notes/o", "over\n").await;
    add(&vault, "/notes/gone", "bye\n").await;
    add(&vault, "/sources/src", "# Source\n\nText.\n").await;
    add(
        &vault,
        "/wiki/memory",
        "---\ndescription: Memory\n---\n# Memory\n",
    )
    .await;
    add(
        &vault,
        "/wiki/hive",
        "---\ndescription: Hives\n---\n# Hive\n",
    )
    .await;
    let hash = |text: &str| crate::note_text_hash(text);
    let (_, journal) = vault.journal_entry_path(Some("2026-01-02")).unwrap();
    let journal = journal.to_string();

    let cases: Vec<(VaultAction, Vec<String>)> = vec![
        (
            VaultAction::CreateNote {
                path: p("/notes/c"),
                text: "new\n".into(),
                source: None,
            },
            vec![w("created", "/notes/c")],
        ),
        (
            VaultAction::AppendNote {
                path: p("/notes/a"),
                text: "more\n".into(),
            },
            vec![w("written", "/notes/a")],
        ),
        (
            VaultAction::RenameNote {
                from: p("/notes/old"),
                to: p("/notes/new"),
            },
            vec![rn("/notes/old", "/notes/new")],
        ),
        (
            VaultAction::SetProperty {
                path: p("/notes/s"),
                key: "k".into(),
                value: "w".into(),
            },
            vec![w("changed", "/notes/s")],
        ),
        (
            VaultAction::RemoveProperty {
                path: p("/notes/s"),
                key: "k".into(),
            },
            vec![w("changed", "/notes/s")],
        ),
        (
            VaultAction::ReviseNote {
                path: p("/notes/r"),
                old: "two".into(),
                new: "2".into(),
            },
            vec![w("changed", "/notes/r")],
        ),
        (
            VaultAction::AddToList {
                path: p("/notes/r"),
                key: "tags".into(),
                item: "x".into(),
            },
            vec![w("changed", "/notes/r")],
        ),
        (
            VaultAction::StampSources,
            vec![w("changed", "/sources/src")],
        ),
        (
            VaultAction::Regroup(RegroupPlan {
                folders: vec![RegroupFolder {
                    folder: VaultPath::new("/wiki/bees"),
                    description: "Bees".into(),
                    pages: vec![p("/wiki/hive")],
                }],
                parent: None,
            }),
            vec![
                rn("/wiki/hive", "/wiki/bees/hive"),
                w("written", "/wiki/bees/bees"),
            ],
        ),
        (
            VaultAction::CiteSource {
                page: p("/wiki/memory"),
                source: p("/sources/src"),
            },
            vec![w("changed", "/wiki/memory")],
        ),
        (
            VaultAction::AddLogEntry {
                text: "Did a thing.".into(),
            },
            vec![w("written", "/wiki/log")],
        ),
        (
            VaultAction::OverwriteNote {
                path: p("/notes/o"),
                text: "new text\n".into(),
                expected_hash: Some(hash("over\n")),
            },
            vec![w("changed", "/notes/o")],
        ),
        (
            VaultAction::DeleteNote {
                path: p("/notes/gone"),
                expected_hash: Some(hash("bye\n")),
            },
            vec![w("deleted", "/notes/gone")],
        ),
        (
            VaultAction::JournalAppend {
                date: Some("2026-01-02".into()),
                text: "Today.".into(),
            },
            vec![format!("written {}", VaultPath::new(&journal).canonical())],
        ),
    ];
    let mut seen = vec![false; KINDS];
    for (action, expected) in cases {
        seen[kind(&action)] = true;
        assert_eq!(
            words(&effect_of(&vault, &action).await),
            expected,
            "{action:?}"
        );
    }
    assert!(seen.iter().all(|s| *s), "every kind has a case: {seen:?}");
}

#[tokio::test]
async fn a_rename_lists_the_notes_whose_links_it_rewrote_as_changed() {
    let (_d, vault) = vault().await;
    add(&vault, "/notes/old", "old\n").await;
    add(&vault, "/notes/linker", "See [[old]].\n").await;
    add(&vault, "/notes/bystander", "Nothing here.\n").await;
    let effect = effect_of(
        &vault,
        &VaultAction::RenameNote {
            from: p("/notes/old"),
            to: p("/notes/new"),
        },
    )
    .await;
    assert_eq!(
        words(&effect),
        vec![
            rn("/notes/old", "/notes/new"),
            w("changed", "/notes/linker"),
        ]
    );
}

#[tokio::test]
async fn a_regroup_lists_rewritten_links_as_changed_and_a_removed_hand_edited_index_as_deleted() {
    let (_d, vault) = vault().await;
    add(
        &vault,
        "/wiki/old/hive",
        "---\ndescription: Hives\n---\n# Hive\n",
    )
    .await;
    // Not the shape Kimün writes: the regroup backs it up, then the index
    // rewrite removes it with the emptied folder.
    add(&vault, "/wiki/old/index", "# Old\n\nMy own notes.\n").await;
    add(&vault, "/notes/linker", "See [[wiki/old/hive]].\n").await;
    let effect = effect_of(
        &vault,
        &VaultAction::Regroup(RegroupPlan {
            folders: vec![RegroupFolder {
                folder: VaultPath::new("/wiki/bees"),
                description: "Bees".into(),
                pages: vec![p("/wiki/old/hive")],
            }],
            parent: None,
        }),
    )
    .await;
    let words = words(&effect);
    assert_eq!(
        words[..2],
        [
            rn("/wiki/old/hive", "/wiki/bees/hive"),
            w("written", "/wiki/bees/bees"),
        ],
        "{words:?}"
    );
    assert!(words.contains(&w("changed", "/notes/linker")), "{words:?}");
    assert!(
        words.contains(&w("deleted", "/wiki/old/index")),
        "{words:?}"
    );
    assert!(!vault.exists(&p("/wiki/old/index")).await);
}

#[tokio::test]
async fn an_action_that_changed_nothing_reports_nothing() {
    let (_d, vault) = vault().await;
    add(&vault, "/notes/r", "+++\ntags = [\"x\"]\n+++\nbody\n").await;
    let effect = effect_of(
        &vault,
        &VaultAction::AddToList {
            path: p("/notes/r"),
            key: "tags".into(),
            item: "x".into(),
        },
    )
    .await;
    assert!(effect.changes.is_empty(), "{effect:?}");
}

#[tokio::test]
async fn the_deferring_path_still_gives_the_touched_paths() {
    let (_d, vault) = vault().await;
    add(&vault, "/notes/old", "old\n").await;
    let touched = vault
        .apply_action_deferring_index(
            &VaultAction::RenameNote {
                from: p("/notes/old"),
                to: p("/notes/new"),
            },
            "kimun",
        )
        .await
        .unwrap();
    assert_eq!(touched, vec![p("/notes/old"), p("/notes/new")]);
}
