// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::error::VaultError;
use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::note::{property_link_targets, FrontmatterFormat, PropertyValue};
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
        .apply_action(
            &VaultAction::AppendNote {
                path: p.clone(),
                text: "two".into(),
            },
            "kimun",
        )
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
        .apply_action(
            &VaultAction::RenameNote {
                from: from.clone(),
                to: VaultPath::new("/b.md"),
            },
            "kimun",
        )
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
        .apply_action(
            &VaultAction::CreateNote {
                path: p.clone(),
                text: "x".into(),
                source: None,
            },
            "kimun",
        )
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
        .apply_action(
            &VaultAction::CreateNote {
                path: p,
                text: "y".into(),
                source: None,
            },
            "kimun",
        )
        .await;

    assert!(matches!(res, Err(VaultError::NoteExists { .. })), "{res:?}");
}

#[tokio::test]
async fn set_property_then_remove_property_round_trips() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "body\n").await.unwrap();

    vault
        .apply_action(
            &VaultAction::SetProperty {
                path: p.clone(),
                key: "status".into(),
                value: "draft".into(),
            },
            "kimun",
        )
        .await
        .unwrap();
    assert_eq!(
        vault.get_property(&p, "status").await.unwrap(),
        Some(Some(PropertyValue::Text("draft".into())))
    );

    vault
        .apply_action(
            &VaultAction::RemoveProperty {
                path: p.clone(),
                key: "status".into(),
            },
            "kimun",
        )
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
        .apply_action(
            &VaultAction::RemoveProperty {
                path: p,
                key: "nokey".into(),
            },
            "kimun",
        )
        .await
        .unwrap_err();

    assert!(err.to_string().contains("nokey"), "{err}");
}

#[tokio::test]
async fn append_to_a_missing_note_in_the_sources_folder_is_refused() {
    let (_d, vault) = vault_with(false, true).await;
    let p = VaultPath::new("/sources/new.md");

    let res = vault
        .apply_action(
            &VaultAction::AppendNote {
                path: p.clone(),
                text: "x".into(),
            },
            "kimun",
        )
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
        .apply_action(
            &VaultAction::RenameNote {
                from: from.clone(),
                to: to.clone(),
            },
            "kimun",
        )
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

    let res = vault.apply_action(&action(p.clone()), "kimun").await;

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
        .apply_action(
            &VaultAction::CreateNote {
                path: p.clone(),
                text: "---\nsummary: Mites: how to count them.\n---\nBody\n".into(),
                source: None,
            },
            "kimun",
        )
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
async fn append_to_a_missing_or_empty_note_refuses_frontmatter_that_does_not_parse() {
    // An append that creates the note writes its text as the whole note, so
    // it gets the same check as a create.
    let (dir, vault) = vault_with(false, false).await;
    let bad = "---\nsummary: Mites: how to count them.\n---\nBody\n";
    let missing = VaultPath::new("missing.md");
    let err = vault
        .apply_action(
            &VaultAction::AppendNote {
                path: missing.clone(),
                text: bad.into(),
            },
            "kimun",
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&err, VaultError::InvalidProperty { key, .. } if key == "frontmatter"),
        "{err:?}"
    );
    assert!(!vault.exists(&missing).await, "no file was written");

    std::fs::write(dir.path().join("empty.md"), "").unwrap();
    let err = vault
        .apply_action(
            &VaultAction::AppendNote {
                path: VaultPath::new("empty.md"),
                text: bad.into(),
            },
            "kimun",
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&err, VaultError::InvalidProperty { key, .. } if key == "frontmatter"),
        "{err:?}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("empty.md")).unwrap(),
        ""
    );

    // A note with text keeps its own frontmatter, so the appended text is
    // only body text.
    std::fs::write(dir.path().join("full.md"), "Some text\n").unwrap();
    vault
        .apply_action(
            &VaultAction::AppendNote {
                path: VaultPath::new("full.md"),
                text: bad.into(),
            },
            "kimun",
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn create_accepts_quoted_frontmatter_and_a_note_without_frontmatter() {
    let (_dir, vault) = vault_with(false, false).await;
    vault
        .apply_action(
            &VaultAction::CreateNote {
                path: VaultPath::new("quoted.md"),
                text: "---\nsummary: \"Mites: how to count them.\"\nsources: []\n---\nBody\n"
                    .into(),
                source: None,
            },
            "kimun",
        )
        .await
        .unwrap();
    vault
        .apply_action(
            &VaultAction::CreateNote {
                path: VaultPath::new("plain.md"),
                text: "Just text: with a colon\n".into(),
                source: None,
            },
            "kimun",
        )
        .await
        .unwrap();
    assert!(vault.exists(&VaultPath::new("quoted.md")).await);
    assert!(vault.exists(&VaultPath::new("plain.md")).await);
}

fn revise(path: &VaultPath, old: &str, new: &str) -> VaultAction {
    VaultAction::ReviseNote {
        path: path.clone(),
        old: old.into(),
        new: new.into(),
    }
}

#[tokio::test]
async fn revise_replaces_one_exact_span_and_makes_a_backup_even_when_backups_are_off() {
    let (dir, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    vault.create_note(&p, "one two three\n").await.unwrap();
    assert_eq!(backup_files(&dir), 0);

    vault
        .apply_action(&revise(&p, "two", "2"), "kimun")
        .await
        .unwrap();

    assert_eq!(vault.get_note_text(&p).await.unwrap(), "one 2 three\n");
    assert!(backup_files(&dir) >= 1);
}

#[tokio::test]
async fn revise_with_a_missing_span_fails_and_writes_nothing() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    vault.create_note(&p, "one two\n").await.unwrap();
    let err = vault
        .apply_action(&revise(&p, "zzz", "x"), "kimun")
        .await
        .unwrap_err();
    assert!(
        matches!(err, VaultError::ReplaceTextNotFound { .. }),
        "{err:?}"
    );
    assert_eq!(vault.get_note_text(&p).await.unwrap(), "one two\n");
}

#[tokio::test]
async fn revise_with_a_span_that_appears_twice_fails_and_writes_nothing() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    vault.create_note(&p, "ab ab\n").await.unwrap();
    let err = vault
        .apply_action(&revise(&p, "ab", "x"), "kimun")
        .await
        .unwrap_err();
    assert!(
        matches!(err, VaultError::ReplaceTextNotUnique { .. }),
        "{err:?}"
    );
    assert_eq!(vault.get_note_text(&p).await.unwrap(), "ab ab\n");
}

#[tokio::test]
async fn revise_of_a_page_in_the_sources_folder_is_refused() {
    let (_d, vault) = vault_with(false, true).await;
    let p = VaultPath::new("/sources/a.md");
    vault.create_note(&p, "one two\n").await.unwrap();
    let err = vault
        .apply_action(&revise(&p, "two", "2"), "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::SourceProtected { .. }), "{err:?}");
    assert_eq!(vault.get_note_text(&p).await.unwrap(), "one two\n");
}

#[tokio::test]
async fn revise_that_would_break_the_frontmatter_is_refused() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    let text = "---\nsummary: ok\n---\nBody\n";
    vault.create_note(&p, text).await.unwrap();
    let err = vault
        .apply_action(&revise(&p, "summary: ok", "summary: A: b"), "kimun")
        .await
        .unwrap_err();
    match err {
        VaultError::InvalidProperty { key, message } => {
            assert_eq!(key, "frontmatter");
            assert!(message.contains("of the page"), "{message}");
            assert!(message.contains("quotes"), "{message}");
        }
        other => panic!("expected InvalidProperty, got {other:?}"),
    }
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
}

#[tokio::test]
async fn revise_of_a_note_whose_frontmatter_already_does_not_parse_is_not_blocked_by_the_parse_check(
) {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    vault
        .create_note(&p, "---\nsummary: A: b\n---\nBody\n")
        .await
        .unwrap();
    vault
        .apply_action(&revise(&p, "summary: A: b", "summary: \"A: b\""), "kimun")
        .await
        .unwrap();
    assert!(vault
        .get_note_text(&p)
        .await
        .unwrap()
        .contains("summary: \"A: b\""));
}

#[tokio::test]
async fn a_revise_matches_a_line_whose_link_the_model_saw_without_brackets() {
    let (dir, vault) = vault_with(false, false).await;
    let p = VaultPath::new("wiki/varroa.md");
    let raw = "Placeholder page, created to resolve the link from [[hive-health]]. \
               The content on counting and treating mites still needs to be written.";
    let text = format!("---\ntitle: Varroa\n---\n# Varroa\n\n{raw}\n\nMore text.\n");
    vault.create_note(&p, &text).await.unwrap();
    let seen = raw.replace("[[hive-health]]", "hive-health");
    let new = "Varroa mites are counted with a sugar roll. See [[hive-health]].";

    vault
        .apply_action(&revise(&p, &seen, new), "kimun")
        .await
        .unwrap();

    assert_eq!(
        vault.get_note_text(&p).await.unwrap(),
        text.replace(raw, new)
    );
    assert!(backup_files(&dir) >= 1);
}

#[tokio::test]
async fn a_revise_matches_a_list_item_the_model_saw_with_the_index_bullet() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    let text = "# Page\n\n- first item\n- See [[hive-health]] for details\n- last item\n";
    vault.create_note(&p, text).await.unwrap();

    vault
        .apply_action(
            &revise(
                &p,
                "* See hive-health for details",
                "- See [[hive-health]] for all details",
            ),
            "kimun",
        )
        .await
        .unwrap();

    assert_eq!(
        vault.get_note_text(&p).await.unwrap(),
        "# Page\n\n- first item\n- See [[hive-health]] for all details\n- last item\n"
    );
}

#[tokio::test]
async fn a_rendered_match_whose_raw_text_also_sits_elsewhere_fails_and_writes_nothing() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    // The second match finds one body place, but its raw text is also in
    // the properties block.
    let text = "---\nsummary: \"see [[a]] now\"\n---\nsee [[a]] now\n";
    vault.create_note(&p, text).await.unwrap();
    let err = vault
        .apply_action(&revise(&p, "see a now", "x"), "kimun")
        .await
        .unwrap_err();
    assert!(
        matches!(err, VaultError::ReplaceTextNotUnique { .. }),
        "{err:?}"
    );
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
}

#[tokio::test]
async fn a_rendered_match_in_two_places_fails_and_writes_nothing() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    let text = "See [[a]] now\n\nSee [a](a.md) now\n";
    vault.create_note(&p, text).await.unwrap();
    let err = vault
        .apply_action(&revise(&p, "See a now", "x"), "kimun")
        .await
        .unwrap_err();
    assert!(
        matches!(err, VaultError::ReplaceTextNotUnique { .. }),
        "{err:?}"
    );
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
}

#[tokio::test]
async fn a_rendered_match_only_in_the_properties_block_or_across_lines_fails() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    let text = "---\nsummary: \"see [[a]] now\"\n---\nfirst [[b]]\nsecond\n";
    vault.create_note(&p, text).await.unwrap();
    for old in ["see a now", "b\nsecond", "b second"] {
        let err = vault
            .apply_action(&revise(&p, old, "x"), "kimun")
            .await
            .unwrap_err();
        assert!(
            matches!(err, VaultError::ReplaceTextNotFound { .. }),
            "{old:?}: {err:?}"
        );
    }
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
}

#[tokio::test]
async fn an_exact_match_does_not_use_the_rendered_match() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    // The exact text sits in the second line; the first renders the same.
    vault
        .create_note(&p, "see [[a]] now\n\nsee a now\n")
        .await
        .unwrap();

    vault
        .apply_action(&revise(&p, "see a now", "changed"), "kimun")
        .await
        .unwrap();

    assert_eq!(
        vault.get_note_text(&p).await.unwrap(),
        "see [[a]] now\n\nchanged\n"
    );
}

#[tokio::test]
async fn a_fallback_revise_still_refuses_a_change_that_breaks_the_properties_block() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("page.md");
    // An unclosed fence is no properties block: the lines below it are
    // body, and a revise there that closes the fence would make one that
    // does not parse.
    let text = "---\ntitle: see [[a]]: b\nmore\n";
    vault.create_note(&p, text).await.unwrap();
    let err = vault
        .apply_action(&revise(&p, "see a: b", "see a: b\n---"), "kimun")
        .await
        .unwrap_err();
    assert!(
        matches!(err, VaultError::InvalidProperty { ref key, .. } if key == "frontmatter"),
        "{err:?}"
    );
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
}

#[tokio::test]
async fn stamp_sources_stamps_an_unstamped_source_and_skips_a_stamped_one() {
    let (_d, vault) = vault_with(false, true).await;
    let fresh = VaultPath::new("/sources/fresh.md");
    let done = VaultPath::new("/sources/done.md");
    vault.create_note(&fresh, "fresh body\n").await.unwrap();
    vault
        .create_note(&done, "---\ncontent_hash: abc\n---\nold\n")
        .await
        .unwrap();

    vault
        .apply_action(&VaultAction::StampSources, "kimun")
        .await
        .unwrap();

    let hash = |p: VaultPath| {
        let vault = vault.clone();
        async move { vault.get_property(&p, "content_hash").await.unwrap() }
    };
    assert_eq!(
        hash(fresh).await,
        Some(Some(PropertyValue::Text(crate::wiki::body_hash(
            "fresh body\n"
        ))))
    );
    assert_eq!(
        hash(done).await,
        Some(Some(PropertyValue::Text("abc".to_string())))
    );
}

#[tokio::test]
async fn stamp_sources_without_a_wiki_fails() {
    let (_d, vault) = vault_with(false, false).await;
    let err = vault
        .apply_action(&VaultAction::StampSources, "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::WikiNotDeclared), "{err:?}");
}

// ---- add_to_list ----

fn add(path: &VaultPath, key: &str, item: &str) -> VaultAction {
    VaultAction::AddToList {
        path: path.clone(),
        key: key.into(),
        item: item.into(),
    }
}

fn list(items: &[&str]) -> Option<Option<PropertyValue>> {
    Some(Some(PropertyValue::List(
        items.iter().map(|s| s.to_string()).collect(),
    )))
}

/// A note with the given text in a fresh vault with backups off.
async fn note_with(text: &str) -> (TempDir, NoteVault, VaultPath) {
    let (d, vault) = vault_with(false, true).await;
    let p = VaultPath::new("/wiki/page.md");
    vault.create_note(&p, text).await.unwrap();
    (d, vault, p)
}

#[tokio::test]
async fn add_to_list_creates_a_one_item_list_for_a_missing_key() {
    let (_d, vault, p) = note_with("---\ntitle: T\n---\nbody\n").await;
    vault
        .apply_action(&add(&p, "sources", "a"), "kimun")
        .await
        .unwrap();
    assert_eq!(
        vault.get_property(&p, "sources").await.unwrap(),
        list(&["a"])
    );
}

#[tokio::test]
async fn add_to_list_fills_a_key_with_no_value() {
    let (_d, vault, p) = note_with("---\nsources:\n---\nbody\n").await;
    vault
        .apply_action(&add(&p, "sources", "a"), "kimun")
        .await
        .unwrap();
    assert_eq!(
        vault.get_property(&p, "sources").await.unwrap(),
        list(&["a"])
    );
}

#[tokio::test]
async fn add_to_list_appends_to_a_list() {
    let (_d, vault, p) = note_with("---\nsources:\n  - a\n  - b\n---\nbody\n").await;
    vault
        .apply_action(&add(&p, "Sources", "c"), "kimun")
        .await
        .unwrap();
    assert_eq!(
        vault.get_property(&p, "sources").await.unwrap(),
        list(&["a", "b", "c"])
    );
}

#[tokio::test]
async fn add_to_list_turns_a_text_value_into_a_list() {
    let (_d, vault, p) = note_with("---\nsources: old\n---\nbody\n").await;
    vault
        .apply_action(&add(&p, "sources", "new"), "kimun")
        .await
        .unwrap();
    assert_eq!(
        vault.get_property(&p, "sources").await.unwrap(),
        list(&["old", "new"])
    );
}

#[tokio::test]
async fn add_to_list_refuses_a_number_a_bool_and_a_date() {
    for value in ["3", "true", "2024-01-02"] {
        let text = format!("---\nk: {value}\n---\nbody\n");
        let (_d, vault, p) = note_with(&text).await;
        let res = vault.apply_action(&add(&p, "k", "x"), "kimun").await;
        assert!(
            matches!(res, Err(VaultError::InvalidProperty { .. })),
            "{value}: {res:?}"
        );
        assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
    }
}

#[tokio::test]
async fn add_to_list_skips_an_item_already_there_ignoring_case_and_spaces() {
    let text = "---\nsources:\n  - Alpha\n---\nbody\n";
    let (d, vault, p) = note_with(text).await;
    let before = backup_files(&d);
    let changed = vault
        .automated()
        .add_to_list_property(&p, "sources", "  alpha ", FrontmatterFormat::Toml)
        .await
        .unwrap();
    assert!(!changed);
    vault
        .apply_action(&add(&p, "sources", "ALPHA"), "kimun")
        .await
        .unwrap();
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
    assert_eq!(backup_files(&d), before);
}

#[tokio::test]
async fn add_to_list_writes_a_wikilink_item_in_quotes() {
    let (_d, vault, p) = note_with("---\nsources:\n  - a\n---\nbody\n").await;
    vault
        .apply_action(&add(&p, "sources", "[[name]]"), "kimun")
        .await
        .unwrap();
    let got = vault.get_property(&p, "sources").await.unwrap();
    assert_eq!(got, list(&["a", "[[name]]"]));
    let value = got.unwrap().unwrap();
    assert_eq!(property_link_targets(&value), ["name"]);
    assert!(vault
        .get_note_text(&p)
        .await
        .unwrap()
        .contains("\"[[name]]\""));
}

#[tokio::test]
async fn add_to_list_refuses_an_empty_item_and_a_line_break() {
    let text = "---\nsources: []\n---\nbody\n";
    let (_d, vault, p) = note_with(text).await;
    for item in ["", "   ", "a\nb"] {
        let res = vault.apply_action(&add(&p, "sources", item), "kimun").await;
        assert!(
            matches!(res, Err(VaultError::InvalidProperty { .. })),
            "{item:?}: {res:?}"
        );
    }
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
}

#[tokio::test]
async fn add_to_list_refuses_a_page_in_the_sources_folder() {
    assert_source_note_unchanged_after(|path| add(&path, "sources", "a")).await;
}

#[tokio::test]
async fn add_to_list_refuses_a_block_that_does_not_parse() {
    let text = "---\nsources: [unclosed\n  bad: : :\n---\nbody\n";
    let (_d, vault, p) = note_with(text).await;
    let res = vault.apply_action(&add(&p, "sources", "a"), "kimun").await;
    assert!(
        matches!(
            res,
            Err(VaultError::FSError(
                crate::error::FSError::InvalidFrontmatter { .. }
            ))
        ),
        "{res:?}"
    );
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
}

#[tokio::test]
async fn add_to_list_gives_a_note_without_a_block_a_new_one() {
    let (_d, vault, p) = note_with("just body\n").await;
    vault
        .apply_action(&add(&p, "sources", "a"), "kimun")
        .await
        .unwrap();
    assert_eq!(
        vault.get_property(&p, "sources").await.unwrap(),
        list(&["a"])
    );
    // A wiki page gets YAML, the only format `wiki check` reads.
    let text = vault.get_note_text(&p).await.unwrap();
    assert!(text.starts_with("---\n"), "{text}");
    assert!(text.ends_with("just body\n"), "{text}");

    // A note outside the wiki keeps the TOML default.
    let plain = VaultPath::new("/notes/plain.md");
    vault.create_note(&plain, "just body\n").await.unwrap();
    vault
        .apply_action(&add(&plain, "sources", "a"), "kimun")
        .await
        .unwrap();
    let text = vault.get_note_text(&plain).await.unwrap();
    assert!(text.starts_with("+++\n"), "{text}");
    assert!(text.ends_with("just body\n"), "{text}");
}

#[tokio::test]
async fn add_to_list_refuses_a_list_with_an_unquoted_link_item_and_keeps_the_file() {
    let text = "---\nsources:\n  - [[a]]\n---\nbody\n";
    let (_d, vault, p) = note_with(text).await;
    let res = vault
        .apply_action(&add(&p, "sources", "[[b]]"), "kimun")
        .await;
    match res {
        Err(VaultError::InvalidProperty { message, .. }) => {
            assert!(message.contains("\"[[name]]\""), "{message}")
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
}

#[tokio::test]
async fn add_to_list_appends_inside_a_toml_block_and_keeps_it_toml() {
    let (_d, vault, p) = note_with("+++\nsources = [\"a\"]\n+++\nbody\n").await;
    vault
        .apply_action(&add(&p, "sources", "b"), "kimun")
        .await
        .unwrap();
    assert_eq!(
        vault.get_property(&p, "sources").await.unwrap(),
        list(&["a", "b"])
    );
    let text = vault.get_note_text(&p).await.unwrap();
    assert!(text.starts_with("+++\n"), "{text}");
    assert!(!text.contains("---"), "{text}");
}

#[tokio::test]
async fn add_to_list_skips_a_text_value_equal_to_the_item() {
    let text = "---\nsources: Alpha\n---\nbody\n";
    let (d, vault, p) = note_with(text).await;
    let before = backup_files(&d);
    vault
        .apply_action(&add(&p, "sources", "  aLPHA "), "kimun")
        .await
        .unwrap();
    assert_eq!(vault.get_note_text(&p).await.unwrap(), text);
    assert_eq!(backup_files(&d), before);
}

// ── overwrite, delete, journal append ──

fn hash_of(text: &str) -> String {
    crate::note_text_hash(text)
}

fn overwrite(path: &VaultPath, text: &str, expected_hash: &str) -> VaultAction {
    VaultAction::OverwriteNote {
        path: path.clone(),
        text: text.into(),
        expected_hash: Some(expected_hash.into()),
    }
}

fn delete(path: &VaultPath, expected_hash: &str) -> VaultAction {
    VaultAction::DeleteNote {
        path: path.clone(),
        expected_hash: Some(expected_hash.into()),
    }
}

/// An overwrite with no hash, as the MCP server sends it.
fn overwrite_hashless(path: &VaultPath, text: &str) -> VaultAction {
    VaultAction::OverwriteNote {
        path: path.clone(),
        text: text.into(),
        expected_hash: None,
    }
}

/// A delete with no hash, as the MCP server sends it.
fn delete_hashless(path: &VaultPath) -> VaultAction {
    VaultAction::DeleteNote {
        path: path.clone(),
        expected_hash: None,
    }
}

#[tokio::test]
async fn overwrite_without_a_hash_skips_only_the_stale_check() {
    let (dir, vault) = vault_with(false, true).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "as read\n").await.unwrap();
    vault.save_note(&p, "edited since\n").await.unwrap();

    // A wrong hash still refuses.
    let err = vault
        .apply_action(&overwrite(&p, "new\n", &hash_of("as read\n")), "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::NoteChanged { .. }), "{err:?}");

    // No hash: the stale check is skipped, the backup is not.
    vault
        .apply_action(&overwrite_hashless(&p, "new\n"), "mcp")
        .await
        .unwrap();
    assert_eq!(vault.get_note_text(&p).await.unwrap(), "new\n");
    assert_eq!(backup_files(&dir), 1);

    // Every other guard still runs.
    let with_block = VaultPath::new("b.md");
    let old = "---\nstatus: draft\n---\nBody\n";
    vault.create_note(&with_block, old).await.unwrap();
    for (path, text) in [
        (&p, "  \n"),
        (&p, "---\nsummary: a: b\n---\nBody\n"),
        (&with_block, "No block\n"),
    ] {
        let err = vault
            .apply_action(&overwrite_hashless(path, text), "mcp")
            .await
            .unwrap_err();
        assert!(
            matches!(
                err,
                VaultError::InvalidInput(_) | VaultError::InvalidProperty { .. }
            ),
            "{text:?}: {err:?}"
        );
    }
    assert_eq!(vault.get_note_text(&with_block).await.unwrap(), old);
    let source = VaultPath::new("/sources/s.md");
    vault.create_note(&source, "raw\n").await.unwrap();
    let err = vault
        .apply_action(&overwrite_hashless(&source, "new\n"), "mcp")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::SourceProtected { .. }), "{err:?}");
}

#[tokio::test]
async fn delete_without_a_hash_skips_only_the_stale_check() {
    let (dir, vault) = vault_with(false, true).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "as read\n").await.unwrap();
    vault.save_note(&p, "edited since\n").await.unwrap();

    let err = vault
        .apply_action(&delete(&p, &hash_of("as read\n")), "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::NoteChanged { .. }), "{err:?}");

    vault
        .apply_action(&delete_hashless(&p), "mcp")
        .await
        .unwrap();
    assert!(!vault.exists(&p).await);
    assert_eq!(backup_files(&dir), 1);

    let source = VaultPath::new("/sources/s.md");
    vault.create_note(&source, "raw\n").await.unwrap();
    let err = vault
        .apply_action(&delete_hashless(&source), "mcp")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::SourceProtected { .. }), "{err:?}");
    assert!(vault.exists(&source).await);
}

#[tokio::test]
async fn overwrite_replaces_the_whole_note_and_makes_a_backup() {
    let (dir, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "old text\n").await.unwrap();
    vault
        .apply_action(
            &overwrite(&p, "new text\n", &hash_of("old text\n")),
            "kimun",
        )
        .await
        .unwrap();
    assert_eq!(vault.get_note_text(&p).await.unwrap(), "new text\n");
    assert_eq!(backup_files(&dir), 1);
}

#[tokio::test]
async fn overwrite_refuses_when_the_note_changed() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "as read\n").await.unwrap();
    let read = hash_of("as read\n");
    vault.save_note(&p, "edited since\n").await.unwrap();

    let err = vault
        .apply_action(&overwrite(&p, "new\n", &read), "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::NoteChanged { .. }), "{err:?}");
    assert!(err.user_message().is_some());
    assert_eq!(vault.get_note_text(&p).await.unwrap(), "edited since\n");
}

#[tokio::test]
async fn overwrite_refuses_empty_text() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "keep\n").await.unwrap();
    for empty in ["", "  \n\n"] {
        let err = vault
            .apply_action(&overwrite(&p, empty, &hash_of("keep\n")), "kimun")
            .await
            .unwrap_err();
        assert!(matches!(err, VaultError::InvalidInput(_)), "{err:?}");
    }
    assert_eq!(vault.get_note_text(&p).await.unwrap(), "keep\n");
}

#[tokio::test]
async fn overwrite_refuses_frontmatter_that_does_not_parse() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "keep\n").await.unwrap();
    let err = vault
        .apply_action(
            &overwrite(&p, "---\nsummary: a: b\n---\nBody\n", &hash_of("keep\n")),
            "kimun",
        )
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::InvalidProperty { .. }), "{err:?}");
    assert_eq!(vault.get_note_text(&p).await.unwrap(), "keep\n");
}

#[tokio::test]
async fn overwrite_in_the_sources_folder_is_refused() {
    let (_d, vault) = vault_with(false, true).await;
    let p = VaultPath::new("/sources/s.md");
    vault.create_note(&p, "raw\n").await.unwrap();
    let err = vault
        .apply_action(&overwrite(&p, "new\n", &hash_of("raw\n")), "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::SourceProtected { .. }), "{err:?}");
    assert_eq!(vault.get_note_text(&p).await.unwrap(), "raw\n");
}

#[tokio::test]
async fn overwrite_of_a_hand_edited_page_is_refused() {
    let (_d, vault) = vault_with(false, true).await;
    let p = VaultPath::new("/wiki/a.md");
    vault
        .create_note(&p, "---\ntype: Topic\n---\n# A\n")
        .await
        .unwrap();
    // An Ask action stamps the page with the hash of its body.
    vault
        .apply_action(
            &VaultAction::SetProperty {
                path: p.clone(),
                key: "status".into(),
                value: "draft".into(),
            },
            "kimun",
        )
        .await
        .unwrap();
    let stamped = vault.get_note_text(&p).await.unwrap();
    let edited = format!("{stamped}Added by hand.\n");
    vault.save_note(&p, &edited).await.unwrap();

    let err = vault
        .apply_action(&overwrite(&p, "# A\nNew\n", &hash_of(&edited)), "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::HandEditedPage { .. }), "{err:?}");
    assert_eq!(vault.get_note_text(&p).await.unwrap(), edited);
}

#[tokio::test]
async fn delete_refuses_when_the_note_changed() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "as read\n").await.unwrap();
    let read = hash_of("as read\n");
    vault.save_note(&p, "edited since\n").await.unwrap();

    let err = vault
        .apply_action(&delete(&p, &read), "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::NoteChanged { .. }), "{err:?}");
    assert!(vault.exists(&p).await);
}

#[tokio::test]
async fn delete_makes_a_backup() {
    let (dir, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "bye\n").await.unwrap();
    vault
        .apply_action(&delete(&p, &hash_of("bye\n")), "kimun")
        .await
        .unwrap();
    assert!(!vault.exists(&p).await);
    assert_eq!(backup_files(&dir), 1);
}

#[tokio::test]
async fn delete_in_the_sources_folder_is_refused() {
    let (_d, vault) = vault_with(false, true).await;
    let p = VaultPath::new("/sources/s.md");
    vault.create_note(&p, "raw\n").await.unwrap();
    let err = vault
        .apply_action(&delete(&p, &hash_of("raw\n")), "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::SourceProtected { .. }), "{err:?}");
    assert!(vault.exists(&p).await);
}

#[tokio::test]
async fn deleting_a_wiki_page_refreshes_the_wiki_index() {
    let (_d, vault) = vault_with(false, true).await;
    let page = VaultPath::new("/wiki/gone.md");
    vault
        .apply_action(
            &VaultAction::CreateNote {
                path: page.clone(),
                text: "# Gone\n".into(),
                source: None,
            },
            "kimun",
        )
        .await
        .unwrap();
    let index = VaultPath::new("/wiki/index.md");
    assert!(vault.get_note_text(&index).await.unwrap().contains("gone"));

    let text = vault.get_note_text(&page).await.unwrap();
    vault
        .apply_action(&delete(&page, &hash_of(&text)), "kimun")
        .await
        .unwrap();
    assert!(!vault.get_note_text(&index).await.unwrap().contains("gone"));
}

fn today() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

#[tokio::test]
async fn journal_append_creates_todays_entry_with_heading() {
    let (_d, vault) = vault_with(false, false).await;
    vault
        .apply_action(
            &VaultAction::JournalAppend {
                date: None,
                text: "Met Ana.".into(),
            },
            "kimun",
        )
        .await
        .unwrap();
    let entry = vault
        .journal_path()
        .append(&VaultPath::note_path_from(today()));
    assert_eq!(
        vault.get_note_text(&entry).await.unwrap(),
        format!("# {}\n\n\nMet Ana.", today())
    );
}

#[tokio::test]
async fn journal_append_adds_to_an_existing_entry() {
    let (_d, vault) = vault_with(false, false).await;
    let entry = vault
        .journal_path()
        .append(&VaultPath::note_path_from("2026-11-30"));
    vault
        .create_note(&entry, "# 2026-11-30\n\nFirst.")
        .await
        .unwrap();
    vault
        .apply_action(
            &VaultAction::JournalAppend {
                date: Some("2026-11-30".into()),
                text: "Second.".into(),
            },
            "kimun",
        )
        .await
        .unwrap();
    assert_eq!(
        vault.get_note_text(&entry).await.unwrap(),
        "# 2026-11-30\n\nFirst.\nSecond."
    );
}

#[tokio::test]
async fn journal_append_with_a_bad_date_writes_nothing() {
    let (_d, vault) = vault_with(false, false).await;
    for bad in ["yesterday", "2026-13-01", "30-11-2026"] {
        let err = vault
            .apply_action(
                &VaultAction::JournalAppend {
                    date: Some(bad.into()),
                    text: "x".into(),
                },
                "kimun",
            )
            .await
            .unwrap_err();
        assert!(matches!(err, VaultError::InvalidInput(_)), "{bad}: {err:?}");
        assert!(err.to_string().contains("YYYY-MM-DD"), "{err}");
    }
    assert!(vault.get_all_notes().await.unwrap().is_empty());
}

#[tokio::test]
async fn overwrite_that_would_drop_the_properties_is_refused() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    let old = "---\nstatus: draft\n---\nBody\n";
    vault.create_note(&p, old).await.unwrap();
    let err = vault
        .apply_action(&overwrite(&p, "New body\n", &hash_of(old)), "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::InvalidInput(_)), "{err:?}");
    assert!(err.to_string().contains("remove its properties"), "{err}");
    assert_eq!(vault.get_note_text(&p).await.unwrap(), old);

    // New text that keeps a block goes through.
    vault
        .apply_action(
            &overwrite(&p, "---\nstatus: done\n---\nNew body\n", &hash_of(old)),
            "kimun",
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_note_without_properties_can_be_overwritten_with_or_without_them() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("n.md");
    vault.create_note(&p, "plain\n").await.unwrap();
    vault
        .apply_action(
            &overwrite(&p, "still plain\n", &hash_of("plain\n")),
            "kimun",
        )
        .await
        .unwrap();
    let with = "---\nstatus: new\n---\nBody\n";
    vault
        .apply_action(&overwrite(&p, with, &hash_of("still plain\n")), "kimun")
        .await
        .unwrap();
    assert_eq!(vault.get_note_text(&p).await.unwrap(), with);
}

#[tokio::test]
async fn delete_of_a_hand_edited_page_is_refused() {
    let (_d, vault) = vault_with(false, true).await;
    let p = VaultPath::new("/wiki/a.md");
    vault
        .create_note(&p, "---\ntype: Topic\n---\n# A\n")
        .await
        .unwrap();
    vault
        .apply_action(
            &VaultAction::SetProperty {
                path: p.clone(),
                key: "status".into(),
                value: "draft".into(),
            },
            "kimun",
        )
        .await
        .unwrap();
    let stamped = vault.get_note_text(&p).await.unwrap();
    let edited = format!("{stamped}Added by hand.\n");
    vault.save_note(&p, &edited).await.unwrap();

    let err = vault
        .apply_action(&delete(&p, &hash_of(&edited)), "kimun")
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::HandEditedPage { .. }), "{err:?}");
    assert!(vault.exists(&p).await);
    // The user can still delete it by hand.
    vault.delete_note(&p).await.unwrap();
}

// ── Where a note came from (spec Q7) ───────────────────────────────────────

/// A create that names its source.
fn create_from(path: &VaultPath, text: &str, source: &str) -> VaultAction {
    VaultAction::CreateNote {
        path: path.clone(),
        text: text.into(),
        source: Some(source.into()),
    }
}

/// The local date of `now`, as the note records it.
fn local_day(now: chrono::DateTime<chrono::Utc>) -> chrono::NaiveDate {
    now.with_timezone(&chrono::Local).date_naive()
}

fn fixed_now() -> chrono::DateTime<chrono::Utc> {
    "2026-03-04T12:00:00Z".parse().unwrap()
}

async fn property(vault: &NoteVault, path: &VaultPath, key: &str) -> Option<PropertyValue> {
    vault.get_property(path, key).await.unwrap().flatten()
}

#[tokio::test]
async fn created_from_a_source_records_source_and_date() {
    let (_d, vault) = vault_with(false, false).await;
    let now = fixed_now();
    // No frontmatter: the note gets a new block, as any Ask property edit.
    let plain = VaultPath::new("/inbox/bees.md");
    vault
        .apply_action_at(
            &create_from(&plain, "# Bees\n\nThey dance.\n", "https://a.example/bees"),
            "kimun",
            now,
        )
        .await
        .unwrap();
    assert_eq!(
        property(&vault, &plain, crate::SOURCE_PROPERTY).await,
        Some(PropertyValue::Text("https://a.example/bees".into()))
    );
    assert_eq!(
        property(&vault, &plain, crate::SOURCE_DATE_PROPERTY).await,
        Some(PropertyValue::Date(local_day(now)))
    );
    let text = vault.get_note_text(&plain).await.unwrap();
    assert!(text.ends_with("# Bees\n\nThey dance.\n"), "{text}");

    // A YAML block the model wrote is merged into, not doubled.
    let yaml = VaultPath::new("/notes/wasps.md");
    vault
        .apply_action_at(
            &create_from(&yaml, "---\ntags: [insects]\n---\n# Wasps\n", "pasted"),
            "kimun",
            now,
        )
        .await
        .unwrap();
    let text = vault.get_note_text(&yaml).await.unwrap();
    assert_eq!(text.matches("---\n").count(), 2, "one block: {text}");
    assert!(text.contains("tags: [insects]"), "{text}");
    assert_eq!(
        property(&vault, &yaml, crate::SOURCE_PROPERTY).await,
        Some(PropertyValue::Text("pasted".into()))
    );
    assert_eq!(
        property(&vault, &yaml, crate::SOURCE_DATE_PROPERTY).await,
        Some(PropertyValue::Date(local_day(now)))
    );

    // A create without a source gets neither property.
    let bare = VaultPath::new("/notes/bare.md");
    vault
        .apply_action_at(
            &VaultAction::CreateNote {
                path: bare.clone(),
                text: "# Bare\n".into(),
                source: None,
            },
            "kimun",
            now,
        )
        .await
        .unwrap();
    assert_eq!(vault.get_note_text(&bare).await.unwrap(), "# Bare\n");
}

#[tokio::test]
async fn a_source_the_model_wrote_is_not_overwritten() {
    let (_d, vault) = vault_with(false, false).await;
    let p = VaultPath::new("/notes/idea.md");
    vault
        .apply_action_at(
            &create_from(
                &p,
                "---\nSource: \"https://own.example\"\n---\n# Idea\n",
                "https://app.example",
            ),
            "kimun",
            fixed_now(),
        )
        .await
        .unwrap();
    let text = vault.get_note_text(&p).await.unwrap();
    assert!(!text.contains("app.example"), "{text}");
    assert_eq!(
        property(&vault, &p, crate::SOURCE_PROPERTY).await,
        Some(PropertyValue::Text("https://own.example".into()))
    );
    // The date is still added: the model wrote none.
    assert_eq!(
        property(&vault, &p, crate::SOURCE_DATE_PROPERTY).await,
        Some(PropertyValue::Date(local_day(fixed_now())))
    );
}

#[tokio::test]
async fn wiki_creates_do_not_get_source_properties() {
    let (_d, vault) = vault_with(false, true).await;
    let page = VaultPath::new("/wiki/bees.md");
    vault
        .apply_action_at(
            &create_from(
                &page,
                "---\ntype: Topic\n---\n# Bees\n",
                "https://a.example",
            ),
            "kimun",
            fixed_now(),
        )
        .await
        .unwrap();
    assert_eq!(property(&vault, &page, crate::SOURCE_PROPERTY).await, None);
    assert_eq!(
        property(&vault, &page, crate::SOURCE_DATE_PROPERTY).await,
        None
    );
    // A note outside the wiki folder of the same vault gets them.
    let note = VaultPath::new("/notes/bees.md");
    vault
        .apply_action_at(
            &create_from(&note, "# Bees\n", "https://a.example"),
            "kimun",
            fixed_now(),
        )
        .await
        .unwrap();
    assert!(property(&vault, &note, crate::SOURCE_PROPERTY)
        .await
        .is_some());
}

#[test]
fn with_source_properties_adds_only_the_missing_keys() {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
    let both = "---\nsource: a\nsource_date: 2020-01-01\n---\nbody\n";
    assert_eq!(crate::with_source_properties(both, "b", day).unwrap(), both);
    let toml = "+++\ntitle = \"x\"\n+++\nbody\n";
    let merged = crate::with_source_properties(toml, "b", day).unwrap();
    assert!(merged.starts_with("+++\n"), "{merged}");
    assert!(merged.contains("source = \"b\""), "{merged}");
    assert!(merged.contains("source_date = 2026-12-05"), "{merged}");
}

#[tokio::test]
async fn replace_in_note_stamped_stamps_only_a_wiki_page_not_edited_by_hand() {
    let (_d, vault) = vault_with(false, true).await;
    let page = VaultPath::new("/wiki/a.md");
    let note = VaultPath::new("/notes/n.md");
    vault
        .create_note(&page, "---\ntype: Topic\n---\n# A\nold\n")
        .await
        .unwrap();
    vault.create_note(&note, "# N\nold\n").await.unwrap();
    let replace = |path: VaultPath, new: &'static str| {
        let vault = vault.clone();
        async move {
            vault
                .replace_in_note_stamped(&path, "old", new, false, false, "mcp")
                .await
                .unwrap()
        }
    };
    replace(page.clone(), "new").await;
    replace(note.clone(), "new").await;
    let text = vault.get_note_text(&page).await.unwrap();
    assert!(text.contains(r#"by: "mcp""#), "{text}");
    assert!(!vault.is_hand_edited(&page).await.unwrap());
    assert_eq!(vault.get_note_text(&note).await.unwrap(), "# N\nnew\n");

    // A hand edit before the replace stays flagged.
    let edited = format!("{text}by hand old\n");
    vault.save_note(&page, &edited).await.unwrap();
    replace(page.clone(), "x").await;
    assert_eq!(
        vault.get_note_text(&page).await.unwrap(),
        edited.replace("old", "x")
    );
    assert!(vault.is_hand_edited(&page).await.unwrap());
}

/// The action of kind `kind`, one example each, or `None` past the last
/// kind. The match below has no wildcard: a new kind does not compile until
/// it gets an index and a case.
fn action_of_kind(kind: usize) -> Option<VaultAction> {
    let p = |s: &str| VaultPath::note_path_from(s);
    let action = match kind {
        0 => VaultAction::CreateNote {
            path: p("/notes/c"),
            text: "t".into(),
            source: None,
        },
        1 => VaultAction::AppendNote {
            path: p("/notes/a"),
            text: "t".into(),
        },
        2 => VaultAction::RenameNote {
            from: p("/notes/old"),
            to: p("/notes/new"),
        },
        3 => VaultAction::SetProperty {
            path: p("/notes/s"),
            key: "k".into(),
            value: "v".into(),
        },
        4 => VaultAction::RemoveProperty {
            path: p("/notes/s"),
            key: "k".into(),
        },
        5 => VaultAction::ReviseNote {
            path: p("/notes/r"),
            old: "a".into(),
            new: "b".into(),
        },
        6 => VaultAction::AddToList {
            path: p("/notes/l"),
            key: "k".into(),
            item: "i".into(),
        },
        7 => VaultAction::StampSources,
        8 => VaultAction::Regroup(crate::RegroupPlan {
            folders: Vec::new(),
            parent: None,
        }),
        9 => VaultAction::CiteSource {
            page: p("/wiki/page"),
            source: p("/sources/src"),
        },
        10 => VaultAction::AddLogEntry { text: "t".into() },
        11 => VaultAction::OverwriteNote {
            path: p("/notes/o"),
            text: "t".into(),
            expected_hash: None,
        },
        12 => VaultAction::DeleteNote {
            path: p("/notes/gone"),
            expected_hash: None,
        },
        13 => VaultAction::JournalAppend {
            date: Some("2026-01-02".into()),
            text: "t".into(),
        },
        _ => return None,
    };
    let index = match &action {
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
    };
    assert_eq!(index, kind);
    Some(action)
}

#[test]
fn every_action_kind_names_its_target_and_the_touched_notes_agree() {
    use crate::ActionTarget;
    let p = |s: &str| VaultPath::note_path_from(s);
    let mut kinds = 0;
    while let Some(mut action) = action_of_kind(kinds) {
        kinds += 1;
        let (touched, stamp) = action.touched();
        match action.target() {
            ActionTarget::Note(note) => {
                assert_eq!(touched, vec![note.clone()], "{action:?}");
                assert!(stamp, "{action:?}");
            }
            ActionTarget::Move { from, to } => {
                assert_eq!(touched, vec![from.clone(), to.clone()], "{action:?}");
                assert!(!stamp, "{action:?}");
            }
            ActionTarget::Delete(note) => {
                assert_eq!(touched, vec![note.clone()], "{action:?}");
                assert!(!stamp, "{action:?}");
            }
            ActionTarget::Journal(_) | ActionTarget::WikiLog | ActionTarget::FoundAtRun => {
                assert!(touched.is_empty(), "{action:?}");
            }
        }
        // The mutable access changes the note the action names.
        let named = action.target().note().cloned();
        assert_eq!(action.target_note_mut().map(|n| n.clone()), named);
        if let Some(note) = action.target_note_mut() {
            *note = p("/moved/here");
            assert_eq!(
                action.target().note(),
                Some(&p("/moved/here")),
                "{action:?}"
            );
        }
    }
    assert_eq!(kinds, 14, "a case for every kind");

    let at = |kind| action_of_kind(kind).unwrap();
    assert_eq!(at(13).target(), ActionTarget::Journal(Some("2026-01-02")));
    assert_eq!(
        at(2).target().note(),
        Some(&p("/notes/new")),
        "where it goes"
    );
    assert_eq!(at(10).target(), ActionTarget::WikiLog);
    assert_eq!(at(7).target(), ActionTarget::FoundAtRun);
    assert_eq!(at(8).target(), ActionTarget::FoundAtRun);
    assert_eq!(
        at(9).target(),
        ActionTarget::Note(&p("/wiki/page")),
        "a cite writes its page, not the source"
    );
    assert_eq!(at(12).target().note(), Some(&p("/notes/gone")));
}
