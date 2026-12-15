// Gated with the inner attribute, not only by `#[cfg(test)] mod tests;` in
// lib.rs: `.github/scripts/check-host-fs.py` exempts a file that carries
// `#![cfg(test)]`, and these TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::nfs::pinned_notes;
use crate::*;
use chrono::{NaiveDate, Utc};
use std::time::Duration;
use tempfile::TempDir;

// Helper: build a NoteVault pointing at a temp directory (no DB needed for pure-text tests).
async fn make_vault(dir: &std::path::Path) -> NoteVault {
    NoteVault::new(VaultConfig::for_test(crate::system::sys(dir)))
        .await
        .unwrap()
}

#[tokio::test]
async fn create_then_sync_keeps_one_row_in_canonical_form() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(&VaultPath::new("sub/note.md"), "hi")
        .await
        .unwrap();

    // A full sync (as on vault open) must recognise the just-created note as
    // the same note — not delete the cached row and re-add it under a
    // different path form.
    vault.index_notes(NotesValidation::Full).await.unwrap();

    let all = vault.get_all_notes().await.unwrap();
    assert_eq!(all.len(), 1, "create + sync must leave exactly one row");
    assert_eq!(
        all[0].0.path,
        VaultPath::new("/sub/note.md"),
        "stored path must be the single canonical (vault-absolute) form"
    );
}

#[tokio::test]
async fn lookup_finds_note_regardless_of_path_form() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(&VaultPath::new("sub/note.md"), "# Title\n\nbody")
        .await
        .unwrap();

    // The note is stored under its canonical key; a lookup by any form of
    // the same path must resolve to it.
    for form in ["sub/note.md", "/sub/note.md"] {
        let chunks = vault.get_note_chunks(&VaultPath::new(form)).await.unwrap();
        assert!(
            !chunks.is_empty(),
            "get_note_chunks({form}) should find the note"
        );
    }
}

#[tokio::test]
async fn vault_id_is_stable_across_reopen_and_persisted() {
    let dir = TempDir::new().unwrap();
    let id1 = make_vault(dir.path()).await.vault_id().await.unwrap();
    let id2 = make_vault(dir.path()).await.vault_id().await.unwrap();
    assert_eq!(id1, id2, "reopening the vault must keep the same id");
    assert!(
        dir.path().join(".kimun").join("vault-id").exists(),
        "vault id must be persisted under .kimun/"
    );
}

#[tokio::test]
async fn opening_a_vault_indexes_a_note_edited_while_it_was_closed() {
    let dir = TempDir::new().unwrap();
    {
        let vault = make_vault(dir.path()).await;
        vault
            .create_note(&VaultPath::new("note.md"), "old words")
            .await
            .unwrap();
        vault.close().await;
    }

    // Another app edits the note while no vault has it open. The new text has
    // a different size, so the check does not depend on the modified time.
    std::fs::write(dir.path().join("note.md"), "brand new marmalade words").unwrap();

    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    let hits = vault.search_notes("marmalade").await.unwrap();
    assert_eq!(
        hits.len(),
        1,
        "the outside edit must be searchable after open"
    );
    let stale = vault.search_notes("old").await.unwrap();
    assert!(stale.is_empty(), "the old text must leave the index");
}

// ---- attachments ----

#[tokio::test]
async fn entry_kind_classifies_note_directory_and_attachment() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;

    vault
        .create_note(&VaultPath::new("note.md"), "hi")
        .await
        .unwrap();
    vault
        .create_directory(&VaultPath::new("sub"))
        .await
        .unwrap();
    vault
        .save_attachment(&VaultPath::new("assets/diagram.png"), &[1, 2, 3])
        .await
        .unwrap();

    assert_eq!(
        vault.entry_kind(&VaultPath::new("note.md")).await.unwrap(),
        EntryKind::Note
    );
    assert_eq!(
        vault.entry_kind(&VaultPath::new("sub")).await.unwrap(),
        EntryKind::Directory
    );
    assert_eq!(
        vault
            .entry_kind(&VaultPath::new("assets/diagram.png"))
            .await
            .unwrap(),
        EntryKind::Attachment
    );
}

#[tokio::test]
async fn list_attachments_returns_attachments_and_no_notes() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(&VaultPath::new("sub/note.md"), "hi")
        .await
        .unwrap();
    vault
        .save_attachment(&VaultPath::new("assets/Diagram.png"), &[1])
        .await
        .unwrap();
    vault
        .save_attachment(&VaultPath::new("sub/doc.pdf"), &[2])
        .await
        .unwrap();

    // A vault without a configured index keeps it inside the vault
    // (`IndexFile::legacy_in_workspace`), and a browse reports it as an
    // attachment too, so it is not asserted away here.
    let found = vault.list_attachments();
    assert!(found.contains(&VaultPath::new("/assets/diagram.png")));
    assert!(found.contains(&VaultPath::new("/sub/doc.pdf")));
    assert!(!found.contains(&VaultPath::new("/sub/note.md")));
    assert!(found.iter().all(|path| !path.is_note()));
}

#[tokio::test]
async fn entry_kind_errors_on_missing_path() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    assert!(vault.entry_kind(&VaultPath::new("nope.png")).await.is_err());
}

#[tokio::test]
async fn attachment_details_reads_text_with_metadata() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    let body = "first line\nsecond line\n";
    vault
        .save_attachment(&VaultPath::new("notes.txt"), body.as_bytes())
        .await
        .unwrap();

    let d = vault
        .get_attachment_details(&VaultPath::new("notes.txt"))
        .await
        .unwrap();
    assert_eq!(d.size, body.len() as u64);
    assert_eq!(d.extension.as_deref(), Some("txt"));
    assert_eq!(
        d.content,
        AttachmentContent::Text {
            text: body.to_string(),
            truncated: false,
        }
    );
}

#[tokio::test]
async fn attachment_details_reads_text_larger_than_sniff_window() {
    // Exercises the two-phase read: a text file bigger than the 64 KiB
    // sniff window must be read in full (phase 1 sniff + phase 2 remainder),
    // not truncated at the sniff boundary.
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    let body = "abcd\n".repeat(40_000); // ~200 KB, 40k lines
    vault
        .save_attachment(&VaultPath::new("big.txt"), body.as_bytes())
        .await
        .unwrap();

    let d = vault
        .get_attachment_details(&VaultPath::new("big.txt"))
        .await
        .unwrap();
    assert_eq!(
        d.content,
        AttachmentContent::Text {
            text: body.clone(),
            truncated: false,
        }
    );
}

#[tokio::test]
async fn attachment_details_detects_nul_past_sniff_window() {
    // A file that is text through the 64 KiB sniff window but holds a NUL
    // later must still classify as binary (full-buffer decode).
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    let mut bytes = vec![b'a'; 100_000];
    bytes.push(0); // NUL well past the 64 KiB sniff window
    vault
        .save_attachment(&VaultPath::new("late.bin"), &bytes)
        .await
        .unwrap();

    let d = vault
        .get_attachment_details(&VaultPath::new("late.bin"))
        .await
        .unwrap();
    assert_eq!(d.content, AttachmentContent::Binary);
}

#[tokio::test]
async fn attachment_details_flags_binary_content() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    // A NUL byte makes it binary regardless of surrounding ASCII.
    vault
        .save_attachment(&VaultPath::new("blob.bin"), &[0x50, 0x00, 0x4b])
        .await
        .unwrap();

    let d = vault
        .get_attachment_details(&VaultPath::new("blob.bin"))
        .await
        .unwrap();
    assert_eq!(d.content, AttachmentContent::Binary);
}

#[tokio::test]
async fn attachment_details_extension_none_for_extensionless_file() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .save_attachment(&VaultPath::new("LICENSE"), b"MIT")
        .await
        .unwrap();
    let d = vault
        .get_attachment_details(&VaultPath::new("LICENSE"))
        .await
        .unwrap();
    assert_eq!(d.extension, None);
}

#[tokio::test]
async fn rename_attachment_moves_file_preserving_content() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .save_attachment(&VaultPath::new("assets/old.png"), &[9, 8, 7])
        .await
        .unwrap();

    vault
        .rename_attachment(
            &VaultPath::new("assets/old.png"),
            &VaultPath::new("pics/new.png"),
        )
        .await
        .unwrap();

    assert!(vault
        .entry_kind(&VaultPath::new("assets/old.png"))
        .await
        .is_err());
    let d = vault
        .get_attachment_details(&VaultPath::new("pics/new.png"))
        .await
        .unwrap();
    assert_eq!(d.size, 3);
}

#[tokio::test]
async fn rename_attachment_fails_when_destination_exists() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .save_attachment(&VaultPath::new("a.png"), &[1])
        .await
        .unwrap();
    vault
        .save_attachment(&VaultPath::new("b.png"), &[2])
        .await
        .unwrap();

    assert!(vault
        .rename_attachment(&VaultPath::new("a.png"), &VaultPath::new("b.png"))
        .await
        .is_err());
}

#[tokio::test]
async fn delete_attachment_removes_file() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .save_attachment(&VaultPath::new("gone.png"), &[1, 2])
        .await
        .unwrap();

    vault
        .delete_attachment(&VaultPath::new("gone.png"))
        .await
        .unwrap();
    assert!(vault.entry_kind(&VaultPath::new("gone.png")).await.is_err());
}

#[tokio::test]
async fn delete_entry_dispatches_by_kind() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(&VaultPath::new("note.md"), "hi")
        .await
        .unwrap();
    vault
        .create_directory(&VaultPath::new("sub"))
        .await
        .unwrap();
    vault
        .save_attachment(&VaultPath::new("pic.png"), &[1])
        .await
        .unwrap();

    for p in ["note.md", "sub", "pic.png"] {
        vault.delete_entry(&VaultPath::new(p)).await.unwrap();
        assert!(
            vault.entry_kind(&VaultPath::new(p)).await.is_err(),
            "{p} should be gone"
        );
    }
    // Missing entry surfaces an error rather than silently succeeding.
    assert!(vault.delete_entry(&VaultPath::new("nope")).await.is_err());
}

#[tokio::test]
async fn rename_entry_dispatches_by_kind() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(&VaultPath::new("note.md"), "hi")
        .await
        .unwrap();
    vault
        .save_attachment(&VaultPath::new("pic.png"), &[1, 2])
        .await
        .unwrap();

    vault
        .rename_entry(&VaultPath::new("note.md"), &VaultPath::new("renamed.md"))
        .await
        .unwrap();
    vault
        .rename_entry(&VaultPath::new("pic.png"), &VaultPath::new("img/photo.png"))
        .await
        .unwrap();

    assert_eq!(
        vault
            .entry_kind(&VaultPath::new("renamed.md"))
            .await
            .unwrap(),
        EntryKind::Note
    );
    assert_eq!(
        vault
            .entry_kind(&VaultPath::new("img/photo.png"))
            .await
            .unwrap(),
        EntryKind::Attachment
    );
    assert!(vault.entry_kind(&VaultPath::new("pic.png")).await.is_err());
}

#[tokio::test]
async fn get_markdown_and_links_resolves_relative_image() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;

    std::fs::create_dir_all(dir.path().join("directory")).unwrap();
    std::fs::write(dir.path().join("directory/note.md"), "![alt](../photo.png)").unwrap();

    let md_note = vault
        .get_markdown_and_links(&VaultPath::new("/directory/note.md"))
        .await
        .unwrap();

    let expected_os_path = dir.path().join("photo.png").display().to_string();
    assert_eq!(md_note.text, format!("![alt]({})", expected_os_path));
    assert_eq!(1, md_note.links.len());
    let link = &md_note.links[0];
    assert_eq!(link.ltype, note::LinkType::Image(expected_os_path));
    assert_eq!(link.text, "alt");
    assert_eq!(link.raw_link, "../photo.png");
}

#[tokio::test]
async fn get_markdown_and_links_resolves_absolute_vault_image() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;

    std::fs::create_dir_all(dir.path().join("notes")).unwrap();
    std::fs::write(
        dir.path().join("notes/note.md"),
        "![banner](/assets/banner.png)",
    )
    .unwrap();

    let md_note = vault
        .get_markdown_and_links(&VaultPath::new("/notes/note.md"))
        .await
        .unwrap();

    let expected_os_path = dir
        .path()
        .join("assets")
        .join("banner.png")
        .display()
        .to_string();
    assert_eq!(md_note.text, format!("![banner]({})", expected_os_path));
    assert!(matches!(
        &md_note.links[0].ltype,
        note::LinkType::Image(p) if *p == expected_os_path
    ));
}

#[tokio::test]
async fn get_markdown_and_links_keeps_external_image_url() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;

    let url = "https://example.com/img.png";
    std::fs::write(dir.path().join("note.md"), format!("![remote]({})", url)).unwrap();

    let md_note = vault
        .get_markdown_and_links(&VaultPath::new("/note.md"))
        .await
        .unwrap();

    assert_eq!(md_note.text, format!("![remote]({})", url));
    assert!(matches!(
        &md_note.links[0].ltype,
        note::LinkType::Image(p) if p == url
    ));
    assert_eq!(md_note.links[0].raw_link, url);
}

#[tokio::test]
async fn get_markdown_and_links_mixed_content() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;

    std::fs::write(
        dir.path().join("note.md"),
        "[[Other Note]] [link](other.md) ![img](photo.png) #tag",
    )
    .unwrap();

    let md_note = vault
        .get_markdown_and_links(&VaultPath::new("/note.md"))
        .await
        .unwrap();

    assert_eq!(
        1,
        md_note
            .links
            .iter()
            .filter(|l| matches!(l.ltype, note::LinkType::Image(_)))
            .count()
    );
    assert_eq!(
        2,
        md_note
            .links
            .iter()
            .filter(|l| matches!(l.ltype, note::LinkType::Note(_)))
            .count()
    );
    assert_eq!(
        1,
        md_note
            .links
            .iter()
            .filter(|l| matches!(l.ltype, note::LinkType::Hashtag))
            .count()
    );
}

// ---- rename_note: backlink rewriting integration tests ----

/// Create a small vault with a DB, write two notes, index them, then rename one
/// and assert that the other note's content and DB links are updated.
async fn setup_vault_with_notes(dir: &std::path::Path) -> NoteVault {
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir)))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    vault
}

#[tokio::test]
async fn rename_note_updates_wikilink_in_backlink() {
    let dir = TempDir::new().unwrap();
    let vault = setup_vault_with_notes(dir.path()).await;

    // Create the note that will be renamed
    vault
        .save_note(&VaultPath::new("/target.md"), "# Target note")
        .await
        .unwrap();
    // Create a note that links to it via wikilink
    vault
        .save_note(
            &VaultPath::new("/referrer.md"),
            "# Referrer\nSee [[target]].",
        )
        .await
        .unwrap();

    vault
        .rename_note(
            &VaultPath::new("/target.md"),
            &VaultPath::new("/renamed.md"),
        )
        .await
        .unwrap();

    // The referrer file on disk must now use [[renamed]]
    let updated = nfs::load_note(
        &crate::system::sys(dir.path()),
        &VaultPath::new("/referrer.md"),
    )
    .await
    .unwrap();
    assert!(
        updated.contains("[[renamed]]"),
        "expected [[renamed]] in: {updated}"
    );
    assert!(
        !updated.contains("[[target]]"),
        "old wikilink still present in: {updated}"
    );
}

#[tokio::test]
async fn rename_note_updates_markdown_link_in_backlink() {
    let dir = TempDir::new().unwrap();
    let vault = setup_vault_with_notes(dir.path()).await;

    vault
        .save_note(&VaultPath::new("/target.md"), "# Target note")
        .await
        .unwrap();
    vault
        .save_note(
            &VaultPath::new("/referrer.md"),
            "# Referrer\n[link](/target.md) end.",
        )
        .await
        .unwrap();

    vault
        .rename_note(
            &VaultPath::new("/target.md"),
            &VaultPath::new("/renamed.md"),
        )
        .await
        .unwrap();

    let updated = nfs::load_note(
        &crate::system::sys(dir.path()),
        &VaultPath::new("/referrer.md"),
    )
    .await
    .unwrap();
    assert!(
        updated.contains("[link](/renamed.md)"),
        "expected updated link in: {updated}"
    );
    assert!(
        !updated.contains("/target.md"),
        "old path still present in: {updated}"
    );
}

#[tokio::test]
async fn encoded_link_is_a_backlink() {
    let dir = TempDir::new().unwrap();
    let vault = setup_vault_with_notes(dir.path()).await;
    vault
        .save_note(&VaultPath::new("/wiki/my page.md"), "# My page")
        .await
        .unwrap();
    vault
        .save_note(
            &VaultPath::new("/wiki/index.md"),
            "# Index\n[p](my%20page.md)",
        )
        .await
        .unwrap();
    let backlinks: Vec<VaultPath> = vault
        .get_backlinks(&VaultPath::new("/wiki/my page.md"))
        .await
        .unwrap()
        .into_iter()
        .map(|(entry, _)| entry.path)
        .collect();
    assert_eq!(backlinks, vec![VaultPath::new("/wiki/index.md")]);
}

/// Moves `/wiki/my page.md` to `to`; the text of `/wiki/index.md`, which
/// held `link` to it, after the move.
async fn index_after_move(link: &str, to: &str) -> String {
    let dir = TempDir::new().unwrap();
    let vault = setup_vault_with_notes(dir.path()).await;
    vault
        .save_note(&VaultPath::new("/wiki/my page.md"), "# My page")
        .await
        .unwrap();
    vault
        .save_note(
            &VaultPath::new("/wiki/index.md"),
            &format!("# Index\n{link}\n"),
        )
        .await
        .unwrap();
    vault
        .rename_note(&VaultPath::new("/wiki/my page.md"), &VaultPath::new(to))
        .await
        .unwrap();
    nfs::load_note(
        &crate::system::sys(dir.path()),
        &VaultPath::new("/wiki/index.md"),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn rename_keeps_the_encoded_form() {
    assert_eq!(
        index_after_move("[p](my%20page.md)", "/wiki/bees/my page.md").await,
        "# Index\n[p](bees/my%20page.md)\n"
    );
    // A rename in the same folder encodes the new name.
    assert_eq!(
        index_after_move("[p](my%20page.md#Part%201)", "/wiki/your (new) page.md").await,
        "# Index\n[p](your%20%28new%29%20page.md#Part%201)\n"
    );
}

// Pin: a destination written without encoding stays without encoding.
#[tokio::test]
async fn rename_keeps_an_unencoded_form() {
    assert_eq!(
        index_after_move("[p](<my page.md>)", "/wiki/bees/my page.md").await,
        "# Index\n[p](<bees/my page.md>)\n"
    );
}

#[tokio::test]
async fn rename_note_does_not_touch_unrelated_notes() {
    let dir = TempDir::new().unwrap();
    let vault = setup_vault_with_notes(dir.path()).await;

    vault
        .save_note(&VaultPath::new("/target.md"), "# Target")
        .await
        .unwrap();
    vault
        .save_note(
            &VaultPath::new("/unrelated.md"),
            "# Unrelated\nNo links here.",
        )
        .await
        .unwrap();

    vault
        .rename_note(
            &VaultPath::new("/target.md"),
            &VaultPath::new("/renamed.md"),
        )
        .await
        .unwrap();

    let unrelated = nfs::load_note(
        &crate::system::sys(dir.path()),
        &VaultPath::new("/unrelated.md"),
    )
    .await
    .unwrap();
    assert_eq!(unrelated, "# Unrelated\nNo links here.");
}

#[tokio::test]
async fn rename_note_handles_self_link() {
    let dir = TempDir::new().unwrap();
    let vault = setup_vault_with_notes(dir.path()).await;

    vault
        .save_note(
            &VaultPath::new("/target.md"),
            "# Target\nSee [[target]] here.",
        )
        .await
        .unwrap();

    vault
        .rename_note(
            &VaultPath::new("/target.md"),
            &VaultPath::new("/renamed.md"),
        )
        .await
        .unwrap();

    // Source no longer exists at the old path.
    assert!(
        !dir.path().join("target.md").exists(),
        "old file should be gone"
    );
    // New file exists with the self-link rewritten.
    let body = nfs::load_note(
        &crate::system::sys(dir.path()),
        &VaultPath::new("/renamed.md"),
    )
    .await
    .unwrap();
    assert!(
        body.contains("[[renamed]]"),
        "expected self-link rewritten in: {body}"
    );
    assert!(
        !body.contains("[[target]]"),
        "old self-link still present in: {body}"
    );

    // DB should have exactly one row for the renamed note.
    let all = vault.get_all_notes().await.unwrap();
    assert_eq!(all.len(), 1, "expected single DB row, got: {:?}", all);
}

#[test]
fn test_index_report_finish() {
    let mut report = IndexReport::new();

    // Sleep for a small amount to ensure duration is non-zero
    std::thread::sleep(Duration::from_millis(10));

    report.finish();

    // Check that duration is now set and non-zero
    assert!(report.duration > Duration::default());
    assert!(report.duration.as_millis() >= 10);
}

#[tokio::test]
async fn test_note_vault_new_with_nonexistent_path() {
    // Host-absolute: `/this/…` carries no drive prefix, so on Windows it is
    // not absolute, `sys` panics on it, and the test dies before it can
    // assert anything about the vault.
    let nonexistent_path = if cfg!(windows) {
        r"C:\this\path\does\not\exist"
    } else {
        "/this/path/does/not/exist"
    };
    let result = NoteVault::new(VaultConfig::for_test(crate::system::sys(nonexistent_path))).await;

    assert!(result.is_err());
    match result.unwrap_err() {
        VaultError::VaultPathNotFound { path } => {
            assert_eq!(path, nonexistent_path);
        }
        _ => panic!("Expected VaultPathNotFound error"),
    }
}

#[tokio::test]
async fn test_note_vault_new_with_file_instead_of_directory() {
    // Create a temporary file
    let temp_file = tempfile::NamedTempFile::new().unwrap();
    let file_path = temp_file.path();

    let result = NoteVault::new(VaultConfig::for_test(crate::system::sys(file_path))).await;

    assert!(result.is_err());
    match result.unwrap_err() {
        VaultError::FSError(FSError::InvalidPath { message, .. }) => {
            assert_eq!(message, "Path provided is not a directory");
        }
        _ => panic!("Expected FSError::InvalidPath"),
    }
}

#[tokio::test]
async fn test_note_vault_new_with_valid_directory() {
    let temp_dir = TempDir::new().unwrap();
    let dir_path = temp_dir.path();

    let result = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir_path))).await;

    assert!(result.is_ok());
    let vault = result.unwrap();
    assert_eq!(vault.workspace_path().as_path(), dir_path);
    assert_eq!(vault.journal_path, VaultPath::new(DEFAULT_JOURNAL_PATH));
}

#[tokio::test]
async fn test_get_todays_journal() {
    let temp_dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(temp_dir.path())))
        .await
        .unwrap();

    let (title, note_path) = vault.get_todays_journal();

    // Check that title matches today's date format
    let today = Utc::now();
    let expected_title = today.format("%Y-%m-%d").to_string();
    assert_eq!(title, expected_title);

    // Check that the path is correct
    let expected_path = vault
        .journal_path
        .append(&VaultPath::note_path_from(&expected_title))
        .absolute();
    assert_eq!(note_path, expected_path);
}

#[tokio::test]
async fn journal_entry_reports_creation_then_reuse() {
    let temp_dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(temp_dir.path())))
        .await
        .unwrap();

    let (_, _, created_first) = vault.journal_entry().await.unwrap();
    assert!(created_first, "first call must create today's entry");

    let (_, _, created_second) = vault.journal_entry().await.unwrap();
    assert!(!created_second, "second call must reuse the existing entry");
}

#[tokio::test]
async fn load_or_create_note_reports_creation_then_reuse() {
    let temp_dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(temp_dir.path())))
        .await
        .unwrap();
    let path = VaultPath::note_path_from("notes/fresh.md");

    let (_, created_first) = vault.load_or_create_note(&path, None).await.unwrap();
    assert!(created_first, "missing note must be created");

    let (_, created_second) = vault.load_or_create_note(&path, None).await.unwrap();
    assert!(
        !created_second,
        "existing note must be loaded, not recreated"
    );
}

#[tokio::test]
async fn test_journal_date_with_valid_journal_note() {
    let temp_dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(temp_dir.path())))
        .await
        .unwrap();

    // Create a journal note path
    let journal_note_path = vault
        .journal_path
        .append(&VaultPath::note_path_from("2023-12-25"))
        .absolute();

    let result = vault.journal_date(&journal_note_path);

    assert!(result.is_some());
    let date = result.unwrap();
    assert_eq!(date, NaiveDate::from_ymd_opt(2023, 12, 25).unwrap());
}

#[tokio::test]
async fn test_journal_date_with_invalid_date_format() {
    let temp_dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(temp_dir.path())))
        .await
        .unwrap();

    // Create a note path with invalid date format
    let invalid_journal_path = vault
        .journal_path
        .append(&VaultPath::note_path_from("invalid-date"))
        .absolute();

    let result = vault.journal_date(&invalid_journal_path);
    assert!(result.is_none());
}

#[tokio::test]
async fn test_journal_date_with_non_journal_path() {
    let temp_dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(temp_dir.path())))
        .await
        .unwrap();

    // Create a note path outside of journal directory
    let non_journal_path = VaultPath::new("/other/2023-12-25.md");

    let result = vault.journal_date(&non_journal_path);
    assert!(result.is_none());
}

#[tokio::test]
async fn test_journal_date_with_non_note_path() {
    let temp_dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(temp_dir.path())))
        .await
        .unwrap();

    // Create a directory path (not a note)
    let directory_path = vault.journal_path.append(&VaultPath::new("2023-12-25"));

    let result = vault.journal_date(&directory_path);
    assert!(result.is_none());
}

#[tokio::test]
async fn test_path_to_pathbuf() {
    let temp_dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(temp_dir.path())))
        .await
        .unwrap();

    let vault_path = VaultPath::new("/test/note.md");
    let result = vault.path_to_pathbuf(&vault_path);

    let expected = vault_path.to_pathbuf(vault.workspace_path());
    assert_eq!(result, expected);
}

#[test]
fn test_directory_details() {
    let path = VaultPath::new("/test/directory");
    let details = DirectoryDetails { path: path.clone() };

    assert_eq!(details.path, path);
}

#[test]
fn test_search_result_note() {
    let path = VaultPath::new("/test/note.md");
    let content_data = NoteContentData::new("Test Note".to_string(), 12345);
    let result = SearchResult::note(&path, &content_data);

    assert_eq!(result.path, path);
    match result.rtype {
        ResultType::Note(data) => assert_eq!(data, content_data),
        _ => panic!("Expected Note result type"),
    }
}

#[test]
fn test_search_result_directory() {
    let path = VaultPath::new("/test/directory");
    let result = SearchResult::directory(&path);

    assert_eq!(result.path, path);
    match result.rtype {
        ResultType::Directory => (),
        _ => panic!("Expected Directory result type"),
    }
}

#[test]
fn test_search_result_attachment() {
    let path = VaultPath::new("/test/image.png");
    let result = SearchResult::attachment(&path);

    assert_eq!(result.path, path);
    match result.rtype {
        ResultType::Attachment => (),
        _ => panic!("Expected Attachment result type"),
    }
}

#[test]
fn test_result_type_equality() {
    let content_data = NoteContentData::new("Test Note".to_string(), 12345);
    let note_type1 = ResultType::Note(content_data.clone());
    let note_type2 = ResultType::Note(content_data);
    let directory_type = ResultType::Directory;
    let attachment_type = ResultType::Attachment;

    assert_eq!(note_type1, note_type2);
    assert_eq!(directory_type, ResultType::Directory);
    assert_eq!(attachment_type, ResultType::Attachment);
    assert_ne!(directory_type, attachment_type);
}

#[test]
fn test_vault_browse_options_builder_default() {
    let builder = VaultBrowseOptionsBuilder::default();

    let options = builder.build();

    assert_eq!(options.path, VaultPath::root());
    assert_eq!(options.validation, NotesValidation::None);
    assert!(!options.recursive);
}

#[test]
fn test_vault_browse_options_builder_new() {
    let test_path = VaultPath::new("/test/path");
    let builder = VaultBrowseOptionsBuilder::new(&test_path);

    let options = builder.build();

    assert_eq!(options.path, test_path);
    assert_eq!(options.validation, NotesValidation::None);
    assert!(!options.recursive);
}

#[test]
fn test_vault_browse_options_builder_path() {
    let initial_path = VaultPath::new("/initial");
    let new_path = VaultPath::new("/new/path");

    let builder = VaultBrowseOptionsBuilder::new(&initial_path).path(new_path.clone());

    let options = builder.build();

    assert_eq!(options.path, new_path);
}

#[test]
fn test_vault_browse_options_builder_recursive() {
    let path = VaultPath::new("/test");

    let builder = VaultBrowseOptionsBuilder::new(&path).recursive(true);
    let options = builder.build();
    assert!(options.recursive);

    let builder = VaultBrowseOptionsBuilder::new(&path).recursive(false);
    let options = builder.build();
    assert!(!options.recursive);
}

#[test]
fn test_vault_browse_options_builder_validation_modes() {
    let path = VaultPath::new("/test");

    for v in [
        NotesValidation::Full,
        NotesValidation::Fast,
        NotesValidation::None,
    ] {
        let builder = VaultBrowseOptionsBuilder::new(&path).validation(v);
        let options = builder.build();
        assert_eq!(options.validation, v);
    }
}

#[test]
fn test_vault_browse_options_builder_chaining() {
    let path = VaultPath::new("/test");
    let new_path = VaultPath::new("/new");

    let builder = VaultBrowseOptionsBuilder::new(&path)
        .path(new_path.clone())
        .recursive(true)
        .validation(NotesValidation::Full);

    let options = builder.build();

    assert_eq!(options.path, new_path);
    assert!(options.recursive);
    assert_eq!(options.validation, NotesValidation::Full);
}

#[test]
fn test_notes_validation_display() {
    assert_eq!(format!("{}", NotesValidation::Full), "Full");
    assert_eq!(format!("{}", NotesValidation::Fast), "Fast");
    assert_eq!(format!("{}", NotesValidation::None), "None");
}

#[test]
fn test_vault_browse_options_display() {
    let path = VaultPath::new("/test/path");
    let builder = VaultBrowseOptionsBuilder::new(&path)
        .recursive(true)
        .validation(NotesValidation::Full);

    let options = builder.build();
    let display_string = format!("{}", options);

    assert!(display_string.contains("Path: `/test/path`"));
    assert!(display_string.contains("Validation Type: `Full`"));
    assert!(display_string.contains("Recursive: `true`"));
}

#[test]
fn test_default_journal_path_constant() {
    assert_eq!(DEFAULT_JOURNAL_PATH, "/journal");
}

// Verifies that validate_and_init rejects a vault containing case-insensitive
// path conflicts (e.g. note.md vs Note.md, projects/ vs Projects/).
// Linux only: macOS and Windows filesystems are case-insensitive by default,
// so creating note.md + Note.md would silently overwrite rather than produce two files.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn rejects_vault_with_case_conflicts() {
    let tmp = TempDir::new().unwrap();
    // file conflict at root
    std::fs::write(tmp.path().join("note.md"), "lowercase").unwrap();
    std::fs::write(tmp.path().join("Note.md"), "uppercase").unwrap();
    // directory conflict at root
    std::fs::create_dir(tmp.path().join("projects")).unwrap();
    std::fs::create_dir(tmp.path().join("Projects")).unwrap();

    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(tmp.path())))
        .await
        .unwrap();
    let result = vault.validate_and_init().await;

    match result {
        Err(VaultError::CaseConflict { conflicts }) => {
            assert_eq!(
                conflicts.len(),
                2,
                "expected 2 conflicts, got: {:?}",
                conflicts
            );
            let joined = conflicts.join("\n");
            assert!(
                joined.contains("note.md") && joined.contains("Note.md"),
                "expected note.md conflict in list, got: {}",
                joined
            );
            assert!(
                joined.contains("projects") && joined.contains("Projects"),
                "expected projects conflict in list, got: {}",
                joined
            );
        }
        other => panic!(
            "expected CaseConflict, got: {}",
            match other {
                Ok(_) => "Ok(_)".to_string(),
                Err(e) => format!("Err({})", e),
            }
        ),
    }
}

#[tokio::test]
async fn quick_note_creates_timestamped_note_in_inbox() {
    let dir = tempfile::TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let details = vault.quick_note("my quick thought").await.unwrap();
    let (parent, _) = details.path.get_parent_path();
    assert!(parent.to_string().contains("inbox"));

    let text = vault.get_note_text(&details.path).await.unwrap();
    assert_eq!(text, "my quick thought");
}

#[tokio::test]
async fn quick_note_resolves_conflicts() {
    let dir = tempfile::TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let d1 = vault.quick_note("first").await.unwrap();
    let d2 = vault.quick_note("second").await.unwrap();

    assert_ne!(d1.path, d2.path);
    assert_eq!(vault.get_note_text(&d1.path).await.unwrap(), "first");
    assert_eq!(vault.get_note_text(&d2.path).await.unwrap(), "second");
}

#[tokio::test]
async fn quick_note_uses_custom_inbox_path() {
    let dir = tempfile::TempDir::new().unwrap();
    let root = crate::system::sys(dir.path());
    let vault = NoteVault::new(VaultConfig::for_test(root).with_inbox(VaultPath::new("/capture")))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let details = vault.quick_note("test").await.unwrap();
    let (parent, _) = details.path.get_parent_path();
    assert!(parent.to_string().contains("capture"));
}

#[tokio::test]
async fn create_note_avoiding_conflicts_uses_requested_path_when_free() {
    let dir = tempfile::TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let path = VaultPath::note_path_from("ask/my-question");
    let used = vault
        .create_note_avoiding_conflicts(&path, "the answer")
        .await
        .unwrap();

    assert_eq!(used, path);
    assert_eq!(vault.get_note_text(&used).await.unwrap(), "the answer");
}

#[tokio::test]
async fn free_note_path_returns_the_requested_path_when_free() {
    let dir = tempfile::TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let path = VaultPath::note_path_from("ask/my-question");
    assert_eq!(vault.free_note_path(&path).await, path);
}

/// The path a caller shows ("create this note?") and the path the
/// conflict-avoiding create actually writes must be the same one —
/// otherwise the user confirms one note and gets another.
#[tokio::test]
async fn free_note_path_agrees_with_the_name_the_create_picks() {
    let dir = tempfile::TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let path = VaultPath::note_path_from("ask/my-question");
    vault.create_note(&path, "taken").await.unwrap();

    let free = vault.free_note_path(&path).await;
    assert_ne!(free, path);

    let used = vault
        .create_note_avoiding_conflicts(&path, "second answer")
        .await
        .unwrap();
    assert_eq!(used, free);
}

#[tokio::test]
async fn create_note_avoiding_conflicts_retries_on_collision() {
    let dir = tempfile::TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let path = VaultPath::note_path_from("ask/my-question");
    let first = vault
        .create_note_avoiding_conflicts(&path, "first answer")
        .await
        .unwrap();
    let second = vault
        .create_note_avoiding_conflicts(&path, "second answer")
        .await
        .unwrap();

    assert_ne!(first, second);
    assert_eq!(first, path);
    assert_eq!(vault.get_note_text(&first).await.unwrap(), "first answer");
    assert_eq!(vault.get_note_text(&second).await.unwrap(), "second answer");
}

#[tokio::test]
async fn create_note_errors_when_file_exists() {
    let dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let path = VaultPath::new("/already.md");
    vault.create_note(&path, "first").await.unwrap();

    match vault.create_note(&path, "second").await {
        Err(VaultError::NoteExists { path: p }) => assert_eq!(p, path.flatten()),
        other => panic!("expected NoteExists, got {:?}", other.err()),
    }

    // The original content must be intact (no overwrite).
    let text = vault.get_note_text(&path).await.unwrap();
    assert_eq!(text, "first");
}

#[tokio::test]
async fn create_directory_errors_when_dir_exists() {
    let dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let path = VaultPath::new("/projects");
    vault.create_directory(&path).await.unwrap();

    match vault.create_directory(&path).await {
        Err(VaultError::DirectoryExists { path: p }) => assert_eq!(p, path),
        other => panic!("expected DirectoryExists, got {:?}", other.err()),
    }
}

#[tokio::test]
async fn rename_note_errors_when_dest_exists() {
    let dir = TempDir::new().unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let from = VaultPath::new("/source.md");
    let to = VaultPath::new("/dest.md");
    vault.create_note(&from, "src").await.unwrap();
    vault.create_note(&to, "dst").await.unwrap();

    match vault.rename_note(&from, &to).await {
        Err(VaultError::FSError(FSError::InvalidPath { message, .. })) => {
            assert_eq!(message, "Destination path already exists");
        }
        other => panic!("expected destination-exists error, got {:?}", other.err()),
    }

    // Both files unchanged.
    assert_eq!(vault.get_note_text(&from).await.unwrap(), "src");
    assert_eq!(vault.get_note_text(&to).await.unwrap(), "dst");
}

/// Indexing a multi-level directory tree should pick up notes at every depth
/// in a single pass (recursive walk + single transaction).
#[tokio::test(flavor = "multi_thread")]
async fn validate_and_init_indexes_nested_tree() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    std::fs::create_dir_all(root.join("dir1/sub")).unwrap();
    std::fs::write(root.join("a.md"), "# A").unwrap();
    std::fs::write(root.join("dir1/b.md"), "# B").unwrap();
    std::fs::write(root.join("dir1/sub/c.md"), "# C").unwrap();

    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(root)))
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();

    let all = vault.get_all_notes().await.unwrap();
    let names: Vec<String> = all.iter().map(|(e, _)| e.path.to_string()).collect();

    assert_eq!(all.len(), 3, "expected 3 notes, got: {:?}", names);
    assert!(names.iter().any(|p| p.ends_with("/a.md")), "{:?}", names);
    assert!(
        names.iter().any(|p| p.ends_with("/dir1/b.md")),
        "{:?}",
        names
    );
    assert!(
        names.iter().any(|p| p.ends_with("/dir1/sub/c.md")),
        "{:?}",
        names
    );
}

#[tokio::test]
async fn pin_toggle_pins_then_unpins_through_the_vault() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    let a = VaultPath::new("a.md");
    vault.create_note(&a, "hi").await.unwrap();
    assert_eq!(
        vault.toggle_pinned_note(&a).await.unwrap(),
        PinToggle::Pinned { position: 0 }
    );
    assert_eq!(
        vault.list_pinned_notes().await.unwrap(),
        vec![VaultPath::new("/a.md")]
    );
    assert_eq!(
        vault.toggle_pinned_note(&a).await.unwrap(),
        PinToggle::Unpinned
    );
    assert!(vault.list_pinned_notes().await.unwrap().is_empty());
}

#[tokio::test]
async fn pin_note_pins_once_and_never_unpins() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    let a = VaultPath::new("a.md");
    vault.create_note(&a, "hi").await.unwrap();
    assert_eq!(
        vault.pin_note(&a).await.unwrap(),
        PinOutcome::Pinned { position: 0 }
    );
    assert_eq!(vault.pin_note(&a).await.unwrap(), PinOutcome::AlreadyPinned);
    assert_eq!(
        vault.list_pinned_notes().await.unwrap(),
        vec![VaultPath::new("/a.md")]
    );
}

#[tokio::test]
async fn pin_note_refuses_a_directory_a_missing_note_and_a_full_list() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    assert!(vault.pin_note(&VaultPath::new("dir")).await.is_err());
    match vault.pin_note(&VaultPath::new("gone.md")).await {
        Err(VaultError::FSError(FSError::VaultPathNotFound { .. })) => {}
        other => panic!("expected VaultPathNotFound, got {:?}", other),
    }
    for i in 0..PINNED_NOTES_CAP {
        let n = VaultPath::new(format!("n{i}.md"));
        vault.create_note(&n, "hi").await.unwrap();
        vault.pin_note(&n).await.unwrap();
    }
    let extra = VaultPath::new("extra.md");
    vault.create_note(&extra, "hi").await.unwrap();
    assert_eq!(vault.pin_note(&extra).await.unwrap(), PinOutcome::Full);
    assert_eq!(
        vault.list_pinned_notes().await.unwrap().len(),
        PINNED_NOTES_CAP
    );
}

#[tokio::test]
async fn pin_note_keeps_a_pin_past_the_cap_that_a_hand_edit_left() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    let mut all = Vec::new();
    for i in 0..=PINNED_NOTES_CAP {
        let n = VaultPath::new(format!("n{i}.md"));
        vault.create_note(&n, "hi").await.unwrap();
        all.push(n);
    }
    pinned_notes::write_pinned_notes(vault.workspace_path(), &all)
        .await
        .unwrap();
    let tenth = all.last().unwrap();
    assert_eq!(
        vault.pin_note(tenth).await.unwrap(),
        PinOutcome::AlreadyPinned
    );
    // The display list stops at the cap; the full list does not.
    assert_eq!(
        vault.list_pinned_notes().await.unwrap().len(),
        PINNED_NOTES_CAP
    );
    let all = vault.list_all_pinned_notes().await.unwrap();
    assert_eq!(all.len(), PINNED_NOTES_CAP + 1);
    assert!(pinned_notes::position_of(&all, tenth).is_some());
    let on_disk = pinned_notes::read_pinned_notes(vault.workspace_path())
        .await
        .unwrap();
    assert_eq!(on_disk.len(), PINNED_NOTES_CAP + 1);
}

/// The doc promises "already pinned" wins over "not on disk": a pin
/// whose note is gone stays, and is not an error.
#[tokio::test]
async fn pin_note_on_a_pinned_note_that_is_gone_is_already_pinned() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    let gone = VaultPath::new("gone.md");
    pinned_notes::write_pinned_notes(vault.workspace_path(), std::slice::from_ref(&gone))
        .await
        .unwrap();
    assert_eq!(
        vault.pin_note(&gone).await.unwrap(),
        PinOutcome::AlreadyPinned
    );
    assert_eq!(vault.list_pinned_notes().await.unwrap().len(), 1);
}

/// Many `pin_note` calls on one note at once: one pins, the rest find
/// it pinned, and the list holds it once. The lock around the check and
/// the append is what makes that so.
#[tokio::test]
async fn concurrent_pin_note_calls_pin_a_note_exactly_once() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    let a = VaultPath::new("a.md");
    vault.create_note(&a, "hi").await.unwrap();
    let calls: Vec<_> = (0..12)
        .map(|_| {
            let (vault, a) = (vault.clone(), a.clone());
            tokio::spawn(async move { vault.pin_note(&a).await.unwrap() })
        })
        .collect();
    let mut outcomes = Vec::new();
    for call in calls {
        outcomes.push(call.await.unwrap());
    }
    let pinned = outcomes
        .iter()
        .filter(|o| matches!(o, PinOutcome::Pinned { .. }))
        .count();
    assert_eq!(pinned, 1, "{outcomes:?}");
    assert_eq!(
        outcomes
            .iter()
            .filter(|o| **o == PinOutcome::AlreadyPinned)
            .count(),
        11,
        "{outcomes:?}"
    );
    assert_eq!(vault.list_pinned_notes().await.unwrap().len(), 1);
}

#[tokio::test]
async fn pin_toggle_rejects_a_directory_path() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    match vault.toggle_pinned_note(&VaultPath::new("dir")).await {
        Err(VaultError::FSError(FSError::InvalidPath { message, .. })) => {
            assert_eq!(message, "The path is not a note");
        }
        other => panic!("expected InvalidPath, got {:?}", other),
    }
    assert!(vault.list_pinned_notes().await.unwrap().is_empty());
}

#[tokio::test]
async fn pin_toggle_refuses_past_the_cap() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    for i in 0..PINNED_NOTES_CAP {
        let n = VaultPath::new(format!("n{i}.md"));
        vault.create_note(&n, "hi").await.unwrap();
        vault.toggle_pinned_note(&n).await.unwrap();
    }
    let extra = VaultPath::new("extra.md");
    vault.create_note(&extra, "hi").await.unwrap();
    assert_eq!(
        vault.toggle_pinned_note(&extra).await.unwrap(),
        PinToggle::Full
    );
}

/// A pin is an explicit act on a real note: pinning a path with no note
/// behind it (the open buffer's file removed outside kimün, or a create
/// dialog dismissed with the path left set) is refused rather than
/// stored as a pin born "missing".
#[tokio::test]
async fn pin_toggle_refuses_a_note_missing_on_disk() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    match vault.toggle_pinned_note(&VaultPath::new("gone.md")).await {
        Err(VaultError::FSError(FSError::VaultPathNotFound { path })) => {
            assert_eq!(path, VaultPath::new("gone.md"));
        }
        other => panic!("expected VaultPathNotFound, got {:?}", other),
    }
    assert!(vault.list_pinned_notes().await.unwrap().is_empty());
    assert!(
        !dir.path().join(".kimun").join("pinned-notes.toml").exists(),
        "a refused pin must not create the pin file"
    );
}

/// The missing-note rule only guards *pinning*: a pin whose note vanished
/// afterwards is kept by design and must still be removable by toggle.
#[tokio::test]
async fn pin_toggle_unpins_a_note_that_vanished_after_pinning() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    let a = VaultPath::new("a.md");
    vault.create_note(&a, "hi").await.unwrap();
    vault.toggle_pinned_note(&a).await.unwrap();
    std::fs::remove_file(dir.path().join("a.md")).unwrap();

    assert_eq!(
        vault.toggle_pinned_note(&a).await.unwrap(),
        PinToggle::Unpinned
    );
    assert!(vault.list_pinned_notes().await.unwrap().is_empty());
}

/// `list_pinned_notes` shows at most the cap, but an over-cap file (a
/// hand-edit or a sync merge) keeps its extra entries through every
/// edit — the cap is enforced on pinning, never by silently deleting.
#[tokio::test]
async fn pin_edits_keep_entries_past_the_cap_that_list_hides() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    let extra = PINNED_NOTES_CAP + 2;
    let entries: Vec<String> = (0..extra).map(|i| format!("\"/n{i}.md\"")).collect();
    let kimun_dir = dir.path().join(".kimun");
    std::fs::create_dir_all(&kimun_dir).unwrap();
    std::fs::write(
        kimun_dir.join("pinned-notes.toml"),
        format!("notes = [{}]\n", entries.join(", ")),
    )
    .unwrap();

    assert_eq!(
        vault.list_pinned_notes().await.unwrap().len(),
        PINNED_NOTES_CAP
    );
    assert!(vault.unpin_note(&VaultPath::new("n0.md")).await.unwrap());
    let on_disk = crate::nfs::pinned_notes::read_pinned_notes(vault.workspace_path())
        .await
        .unwrap();
    assert_eq!(on_disk.len(), extra - 1, "the extras survived the write");
    assert_eq!(
        on_disk.last(),
        Some(&VaultPath::new(format!("/n{}.md", extra - 1)))
    );
}

#[tokio::test]
async fn pin_unpin_and_move_persist() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    for n in ["a.md", "b.md", "c.md"] {
        let n = VaultPath::new(n);
        vault.create_note(&n, "hi").await.unwrap();
        vault.toggle_pinned_note(&n).await.unwrap();
    }
    assert!(vault
        .move_pinned_note(&VaultPath::new("c.md"), -2)
        .await
        .unwrap());
    assert_eq!(
        vault.list_pinned_notes().await.unwrap(),
        vec![
            VaultPath::new("/c.md"),
            VaultPath::new("/a.md"),
            VaultPath::new("/b.md"),
        ]
    );
    // No-op, out-of-range and not-pinned moves report `false` and leave
    // the order untouched.
    assert!(!vault
        .move_pinned_note(&VaultPath::new("c.md"), 0)
        .await
        .unwrap());
    assert!(!vault
        .move_pinned_note(&VaultPath::new("c.md"), -1)
        .await
        .unwrap());
    assert!(!vault
        .move_pinned_note(&VaultPath::new("never.md"), 1)
        .await
        .unwrap());
    assert_eq!(
        vault.list_pinned_notes().await.unwrap(),
        vec![
            VaultPath::new("/c.md"),
            VaultPath::new("/a.md"),
            VaultPath::new("/b.md"),
        ]
    );
    assert!(vault.unpin_note(&VaultPath::new("a.md")).await.unwrap());
    assert!(!vault.unpin_note(&VaultPath::new("a.md")).await.unwrap());
    assert_eq!(
        vault.list_pinned_notes().await.unwrap(),
        vec![VaultPath::new("/c.md"), VaultPath::new("/b.md")]
    );
}

/// A no-op write must not just report `false`: it must not touch the
/// filesystem at all. Proved by absence rather than an mtime comparison
/// (which filesystem timestamp granularity can make flaky) — on a vault
/// with no pin file yet, a no-op unpin must leave it absent.
#[tokio::test]
async fn pin_noop_unpin_does_not_create_the_pin_file() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();

    assert!(!vault.unpin_note(&VaultPath::new("never.md")).await.unwrap());
    assert!(
        !dir.path().join(".kimun").join("pinned-notes.toml").exists(),
        "a no-op unpin must not create the pin file"
    );
}

#[tokio::test]
async fn deleting_a_note_unpins_it() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    let a = VaultPath::new("a.md");
    vault.create_note(&a, "hi").await.unwrap();
    vault.toggle_pinned_note(&a).await.unwrap();
    let keep = VaultPath::new("keep.md");
    vault.create_note(&keep, "hi").await.unwrap();
    vault.toggle_pinned_note(&keep).await.unwrap();

    vault.delete_note(&a).await.unwrap();

    assert_eq!(
        vault.list_pinned_notes().await.unwrap(),
        vec![VaultPath::new("/keep.md")]
    );
}

#[tokio::test]
async fn renaming_a_directory_rewrites_pins_beneath_it() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    let inside = VaultPath::new("proj/a.md");
    vault.create_note(&inside, "hi").await.unwrap();
    vault.toggle_pinned_note(&inside).await.unwrap();

    vault
        .rename_directory(&VaultPath::new("proj"), &VaultPath::new("work"))
        .await
        .unwrap();

    assert_eq!(
        vault.list_pinned_notes().await.unwrap(),
        vec![VaultPath::new("/work/a.md")]
    );
}

#[tokio::test]
async fn deleting_a_directory_unpins_everything_beneath_it() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    let inside = VaultPath::new("proj/a.md");
    vault.create_note(&inside, "hi").await.unwrap();
    vault.toggle_pinned_note(&inside).await.unwrap();
    let keep = VaultPath::new("keep.md");
    vault.create_note(&keep, "hi").await.unwrap();
    vault.toggle_pinned_note(&keep).await.unwrap();

    vault
        .delete_directory(&VaultPath::new("proj"))
        .await
        .unwrap();

    assert_eq!(
        vault.list_pinned_notes().await.unwrap(),
        vec![VaultPath::new("/keep.md")]
    );
}

// ---- child_note_counts ----

async fn note(vault: &NoteVault, path: &str) {
    vault
        .create_note(&VaultPath::new(path), "# t")
        .await
        .unwrap();
}

#[tokio::test]
async fn child_note_counts_sums_nested_notes() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    for p in ["a/x.md", "a/b/y.md", "a/b/c/z.md", "d/w.md", "r.md"] {
        note(&vault, p).await;
    }

    let counts = vault.child_note_counts(&VaultPath::root()).await.unwrap();
    assert_eq!(counts.get(&VaultPath::new("/a")), Some(&3));
    assert_eq!(counts.get(&VaultPath::new("/d")), Some(&1));
    assert_eq!(counts.len(), 2);

    let counts = vault
        .child_note_counts(&VaultPath::new("/a"))
        .await
        .unwrap();
    assert_eq!(counts.get(&VaultPath::new("/a/b")), Some(&2));
    assert_eq!(counts.len(), 1);
}

#[tokio::test]
async fn child_note_counts_ignores_attachments_and_empty_dirs() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .save_attachment(&VaultPath::new("pics/a.png"), &[1, 2, 3])
        .await
        .unwrap();
    vault
        .create_directory(&VaultPath::new("empty"))
        .await
        .unwrap();
    note(&vault, "full/n.md").await;

    let counts = vault.child_note_counts(&VaultPath::root()).await.unwrap();
    assert_eq!(counts.len(), 1);
    assert_eq!(counts.get(&VaultPath::new("/full")), Some(&1));
}

#[tokio::test]
async fn child_note_counts_does_not_mix_like_wildcards() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    note(&vault, "100%_done/sub/a.md").await;
    // Match only if `%` / `_` in the parent act as LIKE wildcards.
    note(&vault, "100xydone/sub/n.md").await;
    note(&vault, "1000_done/sub/n.md").await;

    let counts = vault
        .child_note_counts(&VaultPath::new("/100%_done"))
        .await
        .unwrap();
    assert_eq!(counts.len(), 1);
    assert_eq!(counts.get(&VaultPath::new("/100%_done/sub")), Some(&1));
}

#[tokio::test]
async fn child_note_counts_is_case_insensitive() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    note(&vault, "Work/n.md").await;
    note(&vault, "Work/Sub/n.md").await;

    let counts = vault.child_note_counts(&VaultPath::root()).await.unwrap();
    assert_eq!(counts.get(&VaultPath::new("/work")), Some(&2));
    let counts = vault
        .child_note_counts(&VaultPath::new("/Work"))
        .await
        .unwrap();
    assert_eq!(counts.len(), 1);
    assert_eq!(counts.get(&VaultPath::new("/work/sub")), Some(&1));
}

// ---- dated search ----

async fn dated_vault() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    for day in ["2026-11-18", "2026-11-19", "2026-11-20", "2026-11-21"] {
        vault
            .create_note(
                &VaultPath::new(format!("/journal/{day}.md")),
                &format!("# day\nmeeting on {day}\n"),
            )
            .await
            .unwrap();
    }
    vault
        .create_note(
            &VaultPath::new("a.md"),
            "---\ndue: 2026-11-10\n---\nreport alpha\n",
        )
        .await
        .unwrap();
    vault
        .create_note(
            &VaultPath::new("b.md"),
            "---\ndue: 2026-11-12\n---\nreport report report\n",
        )
        .await
        .unwrap();
    vault
        .create_note(
            &VaultPath::new("c.md"),
            "---\ndue: 2026-12-01\n---\nreport gamma\n",
        )
        .await
        .unwrap();
    vault
        .create_note(&VaultPath::new("none.md"), "report with no date\n")
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

fn nd(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn names(r: &[(NoteEntryData, NoteContentData)]) -> Vec<String> {
    r.iter().map(|(e, _)| e.path.to_string()).collect()
}

#[tokio::test]
async fn dated_search_journal_range_is_inclusive() {
    let (_d, vault) = dated_vault().await;
    let f = DateFilter {
        source: DateSource::Journal,
        from: nd(2026, 11, 19),
        to: nd(2026, 11, 20),
    };
    let mut got = names(&vault.search_notes_dated("", &f).await.unwrap());
    got.sort();
    assert_eq!(
        got,
        vec!["/journal/2026-11-19.md", "/journal/2026-11-20.md"]
    );
}

#[tokio::test]
async fn dated_search_property_range_excludes_notes_without_it() {
    let (_d, vault) = dated_vault().await;
    let f = DateFilter {
        source: DateSource::Property("due".into()),
        from: nd(2026, 11, 10),
        to: nd(2026, 11, 30),
    };
    let mut got = names(&vault.search_notes_dated("", &f).await.unwrap());
    got.sort();
    assert_eq!(got, vec!["/a.md", "/b.md"]);
}

#[tokio::test]
async fn dated_search_empty_query_orders_newest_first() {
    let (_d, vault) = dated_vault().await;
    let f = DateFilter {
        source: DateSource::Journal,
        from: nd(2026, 11, 1),
        to: nd(2026, 11, 30),
    };
    let got = names(&vault.search_notes_dated("", &f).await.unwrap());
    assert_eq!(
        got,
        vec![
            "/journal/2026-11-21.md",
            "/journal/2026-11-20.md",
            "/journal/2026-11-19.md",
            "/journal/2026-11-18.md"
        ]
    );
    let p = DateFilter {
        source: DateSource::Property("due".into()),
        from: nd(2026, 11, 1),
        to: nd(2026, 12, 31),
    };
    assert_eq!(
        names(&vault.search_notes_dated("", &p).await.unwrap()),
        vec!["/c.md", "/b.md", "/a.md"]
    );
}

#[tokio::test]
async fn dated_search_with_query_keeps_relevance_order() {
    let (_d, vault) = dated_vault().await;
    let f = DateFilter {
        source: DateSource::Property("due".into()),
        from: nd(2026, 11, 1),
        to: nd(2026, 12, 31),
    };
    let expected: Vec<String> = names(&vault.search_notes("report").await.unwrap())
        .into_iter()
        .filter(|p| p != "/none.md")
        .collect();
    let got = names(&vault.search_notes_dated("report", &f).await.unwrap());
    assert_eq!(got.len(), 3);
    assert_eq!(got, expected);
    let j = DateFilter {
        source: DateSource::Journal,
        from: nd(2026, 11, 19),
        to: nd(2026, 11, 20),
    };
    let mut got = names(&vault.search_notes_dated("meeting", &j).await.unwrap());
    got.sort();
    assert_eq!(
        got,
        vec!["/journal/2026-11-19.md", "/journal/2026-11-20.md"]
    );
}

#[tokio::test]
async fn dated_search_rejects_from_after_to() {
    let (_d, vault) = dated_vault().await;
    let f = DateFilter {
        source: DateSource::Journal,
        from: nd(2026, 11, 20),
        to: nd(2026, 11, 19),
    };
    let err = vault.search_notes_dated("", &f).await.unwrap_err();
    let msg = err.user_message().expect("user error");
    assert!(
        msg.contains("2026-11-20") && msg.contains("2026-11-19"),
        "{msg}"
    );
}

#[tokio::test]
async fn dated_search_unknown_property_key_errors_with_keys() {
    let (_d, vault) = dated_vault().await;
    let f = DateFilter {
        source: DateSource::Property("nope".into()),
        from: nd(2026, 11, 1),
        to: nd(2026, 11, 30),
    };
    let err = vault.search_notes_dated("", &f).await.unwrap_err();
    let msg = err.user_message().expect("user error");
    assert!(
        msg.contains("nope") && msg.contains("due") && msg.contains("journal"),
        "{msg}"
    );
}

#[tokio::test]
async fn dated_search_journal_errors_when_no_journal_notes_with_keys_listed() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(&VaultPath::new("a.md"), "---\ndue: 2026-11-10\n---\nx\n")
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    let f = DateFilter {
        source: DateSource::Journal,
        from: nd(2026, 11, 1),
        to: nd(2026, 11, 30),
    };
    let err = vault.search_notes_dated("", &f).await.unwrap_err();
    let msg = err.user_message().expect("user error");
    assert!(msg.contains("journal") && msg.contains("due"), "{msg}");
}

#[tokio::test]
async fn dated_search_property_from_alone_matches_through_the_max_date() {
    let (_d, vault) = dated_vault().await;
    let f = DateFilter {
        source: DateSource::Property("due".into()),
        from: nd(2026, 11, 11),
        to: nd(9999, 12, 31),
    };
    let mut got = names(&vault.search_notes_dated("", &f).await.unwrap());
    got.sort();
    assert_eq!(got, vec!["/b.md", "/c.md"]);
    let mut got = names(&vault.search_notes_dated("report", &f).await.unwrap());
    got.sort();
    assert_eq!(got, vec!["/b.md", "/c.md"]);
}

#[tokio::test]
async fn dated_search_property_to_alone_matches_from_the_min_date() {
    let (_d, vault) = dated_vault().await;
    let f = DateFilter {
        source: DateSource::Property("due".into()),
        from: nd(1, 1, 1),
        to: nd(2026, 11, 11),
    };
    assert_eq!(
        names(&vault.search_notes_dated("", &f).await.unwrap()),
        vec!["/a.md"]
    );
}

#[tokio::test]
async fn dated_search_skips_a_note_deleted_outside_kimun() {
    let (dir, vault) = dated_vault().await;
    std::fs::remove_file(dir.path().join("b.md")).unwrap();
    std::fs::remove_file(dir.path().join("journal").join("2026-11-19.md")).unwrap();
    let p = DateFilter {
        source: DateSource::Property("due".into()),
        from: nd(2026, 11, 1),
        to: nd(2026, 12, 31),
    };
    for query in ["", "report"] {
        let mut got = names(&vault.search_notes_dated(query, &p).await.unwrap());
        got.sort();
        assert_eq!(got, vec!["/a.md", "/c.md"], "query {query:?}");
    }
    let j = DateFilter {
        source: DateSource::Journal,
        from: nd(2026, 11, 1),
        to: nd(2026, 11, 30),
    };
    for query in ["", "meeting"] {
        let got = names(&vault.search_notes_dated(query, &j).await.unwrap());
        assert_eq!(got.len(), 4, "index still lists the journal note: {got:?}");
    }
}

async fn vault_with_journal_property() -> (TempDir, NoteVault) {
    let (dir, vault) = dated_vault().await;
    vault
        .create_note(
            &VaultPath::new("odd.md"),
            "---\njournal: 2026-11-19\n---\nmeeting notes\n",
        )
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

#[tokio::test]
async fn dated_search_journal_ignores_a_property_named_journal() {
    let (_d, vault) = vault_with_journal_property().await;
    let j = DateFilter {
        source: DateSource::Journal,
        from: nd(2026, 11, 19),
        to: nd(2026, 11, 20),
    };
    for query in ["", "meeting"] {
        let mut got = names(&vault.search_notes_dated(query, &j).await.unwrap());
        got.sort();
        assert_eq!(
            got,
            vec!["/journal/2026-11-19.md", "/journal/2026-11-20.md"],
            "query {query:?}"
        );
    }
}

#[tokio::test]
async fn dated_search_property_journal_matches_only_the_property() {
    let (_d, vault) = vault_with_journal_property().await;
    let p = DateFilter {
        source: DateSource::Property("journal".into()),
        from: nd(2026, 11, 1),
        to: nd(2026, 11, 30),
    };
    for query in ["", "meeting"] {
        let got = names(&vault.search_notes_dated(query, &p).await.unwrap());
        assert_eq!(got, vec!["/odd.md"], "query {query:?}");
    }
}

#[tokio::test]
async fn dated_search_property_journal_without_such_property_errors_with_keys() {
    let (_d, vault) = dated_vault().await;
    let p = DateFilter {
        source: DateSource::Property("journal".into()),
        from: nd(2026, 11, 1),
        to: nd(2026, 11, 30),
    };
    let err = vault.search_notes_dated("", &p).await.unwrap_err();
    let msg = err.user_message().expect("user error");
    assert!(
        msg.contains("Unknown date property 'journal'") && msg.contains("due"),
        "{msg}"
    );
}

async fn vault_with_accented_date_key() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(
            &VaultPath::new("task.md"),
            "---\néchéance: 2026-11-25\n---\npay the rent\n",
        )
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

#[tokio::test]
async fn dated_search_finds_an_accented_key_in_every_spelling() {
    let (_d, vault) = vault_with_accented_date_key().await;
    assert_eq!(vault.date_keys().await.unwrap(), vec!["echeance"]);
    for key in ["echeance", "échéance", "ÉCHÉANCE"] {
        let p = DateFilter {
            source: DateSource::Property(key.into()),
            from: nd(2026, 11, 1),
            to: nd(2026, 11, 30),
        };
        for query in ["", "rent"] {
            let got = names(&vault.search_notes_dated(query, &p).await.unwrap());
            assert_eq!(got, vec!["/task.md"], "key {key:?}, query {query:?}");
        }
    }
}

#[tokio::test]
async fn dated_search_accented_vault_unknown_key_lists_the_search_form() {
    let (_d, vault) = vault_with_accented_date_key().await;
    let p = DateFilter {
        source: DateSource::Property("nope".into()),
        from: nd(2026, 11, 1),
        to: nd(2026, 11, 30),
    };
    let err = vault.search_notes_dated("", &p).await.unwrap_err();
    let msg = err.user_message().expect("user error");
    assert!(
        msg.contains("Unknown date property 'nope'") && msg.contains("echeance"),
        "{msg}"
    );
}

// ---- implicit `date` and `kind` properties ----

async fn found(vault: &NoteVault, query: &str) -> Vec<String> {
    let mut got = names(&vault.search_notes(query).await.unwrap());
    got.sort();
    got
}

#[tokio::test]
async fn journal_note_gets_implicit_date_and_kind() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    for path in [
        "/journal/2026-03-14.md",
        "/journal/2026-02-01.md",
        "/other.md",
    ] {
        vault
            .create_note(&VaultPath::new(path), "# t\nbody\n")
            .await
            .unwrap();
    }
    vault.validate_and_init().await.unwrap();
    assert_eq!(
        found(&vault, "%date>=2026-03-01 %kind=journal").await,
        vec!["/journal/2026-03-14.md"]
    );
    assert_eq!(found(&vault, "%kind=free").await, vec!["/other.md"]);
}

#[tokio::test]
async fn frontmatter_date_wins_over_implicit_date() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(
            &VaultPath::new("/journal/2026-03-14.md"),
            "---\ndate: 2025-01-01\n---\nbody\n",
        )
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    assert!(found(&vault, "%date>=2026-03-01").await.is_empty());
    assert_eq!(
        found(&vault, "%date=2025-01-01").await,
        vec!["/journal/2026-03-14.md"]
    );
}

#[tokio::test]
async fn wiki_page_gets_kind_wiki() {
    let dir = TempDir::new().unwrap();
    let wiki_page;
    {
        let vault = make_vault(dir.path()).await;
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        wiki_page = vault.wiki_declaration().await.unwrap().unwrap().wiki_path();
        vault
            .create_note(
                &wiki_page.append(&VaultPath::note_path_from("page")),
                "# p\nbody\n",
            )
            .await
            .unwrap();
        vault
            .create_note(&VaultPath::new("/plain.md"), "# p\nbody\n")
            .await
            .unwrap();
    }
    // Reopening sees the declaration, so the index is rebuilt with it.
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let got = found(&vault, "%kind=wiki body").await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].ends_with("/page.md"), "{got:?}");
    assert_eq!(found(&vault, "%kind=free body").await, vec!["/plain.md"]);
}

#[tokio::test]
async fn renaming_into_journal_sets_implicit_date_and_kind() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(&VaultPath::new("/draft.md"), "# t\nbody\n")
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    assert_eq!(found(&vault, "%kind=free").await, vec!["/draft.md"]);
    vault
        .rename_note(
            &VaultPath::new("/draft.md"),
            &VaultPath::new("/journal/2026-03-14.md"),
        )
        .await
        .unwrap();
    assert_eq!(
        found(&vault, "%date>=2026-03-01 %kind=journal").await,
        vec!["/journal/2026-03-14.md"]
    );
    assert!(found(&vault, "%kind=free").await.is_empty());
    // And back out: the implicit rows go away.
    vault
        .rename_note(
            &VaultPath::new("/journal/2026-03-14.md"),
            &VaultPath::new("/draft.md"),
        )
        .await
        .unwrap();
    assert!(found(&vault, "%date>=2026-03-01").await.is_empty());
    assert_eq!(found(&vault, "%kind=free").await, vec!["/draft.md"]);
}

#[tokio::test]
async fn renaming_journal_note_updates_implicit_date() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(&VaultPath::new("/journal/2026-03-14.md"), "# t\nbody\n")
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    vault
        .rename_note(
            &VaultPath::new("/journal/2026-03-14.md"),
            &VaultPath::new("/journal/2026-03-15.md"),
        )
        .await
        .unwrap();
    assert!(found(&vault, "%date=2026-03-14").await.is_empty());
    assert_eq!(
        found(&vault, "%date=2026-03-15").await,
        vec!["/journal/2026-03-15.md"]
    );
}

#[tokio::test]
async fn moving_directory_into_wiki_sets_kind_wiki() {
    let dir = TempDir::new().unwrap();
    let wiki;
    {
        let vault = make_vault(dir.path()).await;
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        wiki = vault.wiki_declaration().await.unwrap().unwrap().wiki_path();
    }
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(&VaultPath::new("/stuff/page.md"), "# p\nbody\n")
        .await
        .unwrap();
    vault
        .create_note(
            &VaultPath::new("/stuff/mine.md"),
            "---\nkind: project\n---\nbody\n",
        )
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    // The generated log note is not a wiki page, so it is free too.
    let free = |all: Vec<String>| all.into_iter().filter(|p| p.contains("/stuff/")).count();
    assert_eq!(free(found(&vault, "%kind=free").await), 1);
    vault
        .rename_directory(
            &VaultPath::new("/stuff"),
            &wiki.append(&VaultPath::new("stuff")),
        )
        .await
        .unwrap();
    let got = found(&vault, "%kind=wiki body").await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].ends_with("/stuff/page.md"), "{got:?}");
    // The note's own frontmatter `kind` survives the move.
    let mine = found(&vault, "%kind=project").await;
    assert_eq!(mine.len(), 1, "{mine:?}");
    assert!(mine[0].ends_with("/stuff/mine.md"), "{mine:?}");
    assert_eq!(free(found(&vault, "%kind=free").await), 0);
}

#[tokio::test]
async fn frontmatter_kind_survives_a_note_move() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault
        .create_note(
            &VaultPath::new("/a.md"),
            "---\nkind: project\ndate: 2025-01-01\n---\nbody\n",
        )
        .await
        .unwrap();
    vault.validate_and_init().await.unwrap();
    vault
        .rename_note(
            &VaultPath::new("/a.md"),
            &VaultPath::new("/journal/2026-03-14.md"),
        )
        .await
        .unwrap();
    assert_eq!(
        found(&vault, "%kind=project").await,
        vec!["/journal/2026-03-14.md"]
    );
    assert_eq!(
        found(&vault, "%date=2025-01-01").await,
        vec!["/journal/2026-03-14.md"]
    );
    assert!(found(&vault, "%kind=journal").await.is_empty());
}

// ---- synonyms file ----

async fn synonym_vault(synonyms: Option<&str>) -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    if let Some(body) = synonyms {
        std::fs::create_dir_all(dir.path().join(".kimun")).unwrap();
        std::fs::write(dir.path().join(".kimun").join("synonyms.toml"), body).unwrap();
    }
    let vault = make_vault(dir.path()).await;
    for (path, body) in [
        ("a.md", "# A\nflow control in kafka\n"),
        ("b.md", "# B\nflow control in rabbit\n"),
        ("c.md", "# C\nthrottling in kafka\n"),
        ("d.md", "# D\nbackpressure in rabbit\n"),
    ] {
        vault
            .create_note(&VaultPath::new(path), body)
            .await
            .unwrap();
    }
    (dir, vault)
}

async fn sorted_names(vault: &NoteVault, query: &str) -> Vec<String> {
    let mut got = names(&vault.search_notes(query).await.unwrap());
    got.sort();
    got
}

const BACKPRESSURE: &str = r#"backpressure = ["throttling", "flow control"]"#;

#[tokio::test]
async fn a_quoted_trailing_star_gets_the_synonyms_of_its_word() {
    // `"backpressure*"` searches the word `backpressure` (ADR 0084), so it
    // also gets that word's synonyms.
    let (_d, vault) = synonym_vault(Some(BACKPRESSURE)).await;
    assert_eq!(
        sorted_names(&vault, "\"backpressure*\"").await,
        sorted_names(&vault, "backpressure").await
    );
    assert_eq!(
        sorted_names(&vault, "\"throttling*\" rabbit").await,
        vec!["/b.md", "/d.md"]
    );
}

#[tokio::test]
async fn synonym_keeps_and_semantics() {
    let (_d, vault) = synonym_vault(Some(BACKPRESSURE)).await;
    assert_eq!(
        sorted_names(&vault, "backpressure kafka").await,
        vec!["/a.md", "/c.md"]
    );
    assert_eq!(
        sorted_names(&vault, "backpressure").await,
        vec!["/a.md", "/b.md", "/c.md", "/d.md"]
    );
    // both directions
    assert_eq!(
        sorted_names(&vault, "throttling rabbit").await,
        vec!["/b.md", "/d.md"]
    );
}

#[tokio::test]
async fn synonyms_do_not_touch_exclusions() {
    let (_d, vault) = synonym_vault(Some(BACKPRESSURE)).await;
    assert_eq!(
        sorted_names(&vault, "kafka -backpressure").await,
        vec!["/a.md", "/c.md"]
    );
}

#[tokio::test]
async fn no_synonyms_file_changes_nothing() {
    let (_d, vault) = synonym_vault(None).await;
    assert_eq!(sorted_names(&vault, "backpressure").await, vec!["/d.md"]);
}

#[tokio::test]
async fn broken_synonyms_file_reports_an_error() {
    let (_d, vault) = synonym_vault(Some("backpressure = [")).await;
    let err = vault.search_notes("backpressure").await.unwrap_err();
    assert!(err.to_string().contains(".kimun/synonyms.toml"), "{err}");
    vault
        .create_note(&VaultPath::new("/journal/2026-03-14.md"), "# day\nhello\n")
        .await
        .unwrap();
    let filter = DateFilter {
        source: DateSource::Journal,
        from: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
        to: NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(),
    };
    let err = vault
        .search_notes_dated("backpressure", &filter)
        .await
        .unwrap_err();
    assert!(err.to_string().contains(".kimun/synonyms.toml"), "{err}");
}

// ---- fused search ----

#[tokio::test]
async fn fused_search_rejects_eleven_queries() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    let queries: Vec<String> = (0..11).map(|i| format!("q{i}")).collect();
    let err = vault.search_fused(&queries, 10).await.unwrap_err();
    assert!(err.user_message().is_some());
    assert!(vault.search_fused(&[], 10).await.is_err());
}

#[tokio::test]
async fn fused_search_ranks_note_found_by_both_variants_first() {
    let (_d, vault) = synonym_vault(None).await;
    let queries = vec!["kafka".to_string(), "flow".to_string()];
    let r = vault.search_fused(&queries, 100).await.unwrap();
    assert_eq!(r.total_hits, 3);
    assert_eq!(r.hits[0].entry.path.to_string(), "/a.md");
    assert_eq!(
        r.hits[0].matched_by,
        vec![MatchedBy::Query(0), MatchedBy::Query(1)]
    );
    assert!(r.hits[0].fused_score > r.hits[1].fused_score);
    let one = vault.search_fused(&queries, 1).await.unwrap();
    assert_eq!(one.hits.len(), 1);
    assert_eq!(one.total_hits, 3);
}

// ---- cards ----

async fn search_paths(vault: &NoteVault, query: &str) -> Vec<String> {
    vault
        .search_notes(query)
        .await
        .unwrap()
        .into_iter()
        .map(|(e, _)| e.path.to_string())
        .collect()
}

fn sample_card() -> Card {
    Card {
        summary: "How the service lost messages under load.".to_string(),
        keywords: [
            "backpressure",
            "queue",
            "overflow",
            "messages",
            "load",
            "throttling",
            "buffer",
            "drops",
        ]
        .map(String::from)
        .to_vec(),
        questions: [
            "Why were messages lost?",
            "What happens when the queue is full?",
            "How do we slow producers down?",
        ]
        .map(String::from)
        .to_vec(),
        entities: vec![Entity {
            name: "Kafka".to_string(),
            kind: EntityKind::Technology,
        }],
        note_type: NoteType::Decision,
        dates: vec![],
        language: "en".to_string(),
    }
}

fn stamp() -> CardStamp {
    CardStamp {
        model: "test-model".to_string(),
        generated_by: "test".to_string(),
    }
}

fn card_file_on_disk(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    dir.join(".kimun").join("cards").join(name)
}

/// A card file as a sync tool would deliver it.
fn card_json(note: &str, source_hash: &str, keyword: &str, generated_at: &str) -> String {
    let mut card = sample_card();
    card.keywords[0] = keyword.to_string();
    let file = CardFile {
        source_path: VaultPath::new(note),
        source_hash: source_hash.to_string(),
        prompt_version: CARD_PROMPT_VERSION,
        model: "m".to_string(),
        generated_at: generated_at.parse().unwrap(),
        generated_by: "other machine".to_string(),
        card,
    };
    serde_json::to_string_pretty(&file).unwrap()
}

async fn vault_with_note(text: &str) -> (TempDir, NoteVault, VaultPath) {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let path = VaultPath::new("/a.md");
    vault.create_note(&path, text).await.unwrap();
    vault
        .create_note(&VaultPath::new("/b.md"), "something unrelated")
        .await
        .unwrap();
    (dir, vault, path)
}

#[tokio::test]
async fn card_keywords_make_a_note_findable() {
    let (dir, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    assert!(search_paths(&vault, "backpressure").await.is_empty());
    let hash = vault.note_source_hash(&path).await.unwrap();
    vault
        .write_card(&path, &hash, sample_card(), stamp())
        .await
        .unwrap();
    assert_eq!(search_paths(&vault, "backpressure").await, vec!["/a.md"]);
    // A word from a question finds it too.
    assert_eq!(search_paths(&vault, "producers").await, vec!["/a.md"]);

    let written = std::fs::read_to_string(card_file_on_disk(dir.path(), "a.md.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(json["source_hash"], hash.as_str());
    assert_eq!(json["prompt_version"], CARD_PROMPT_VERSION);
    assert_eq!(json["model"], "test-model");
    assert_eq!(json["card"]["note_type"], "decision");
    assert_eq!(json["card"]["entities"][0]["type"], "technology");

    let read = vault.read_card(&path).await.unwrap().unwrap();
    assert_eq!(read.card, sample_card());
    assert_eq!(read.generated_by, "test");
}

#[tokio::test]
async fn card_survives_a_save_and_is_not_a_section() {
    let (_d, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    let hash = vault.note_source_hash(&path).await.unwrap();
    vault
        .write_card(&path, &hash, sample_card(), stamp())
        .await
        .unwrap();
    vault
        .save_note(&path, "we dropped messages when the queue filled up")
        .await
        .unwrap();
    assert_eq!(search_paths(&vault, "backpressure").await, vec!["/a.md"]);
    vault.index_notes(NotesValidation::Full).await.unwrap();
    assert_eq!(search_paths(&vault, "backpressure").await, vec!["/a.md"]);
    let chunks = vault.get_note_chunks(&path).await.unwrap();
    let sections = chunks.values().flatten().collect::<Vec<_>>();
    assert!(!sections.is_empty());
    assert!(sections.iter().all(|c| !c.text.contains("lost messages")));
}

#[tokio::test]
async fn stale_card_is_refused() {
    let (dir, vault, path) = vault_with_note("first text").await;
    let hash = vault.note_source_hash(&path).await.unwrap();
    vault.save_note(&path, "second text").await.unwrap();
    let err = vault
        .write_card(&path, &hash, sample_card(), stamp())
        .await
        .unwrap_err();
    assert!(matches!(err, CardError::Stale), "{err:?}");
    assert!(!card_file_on_disk(dir.path(), "a.md.json").exists());
}

#[tokio::test]
async fn card_status_turns_stale_when_the_note_changes() {
    let (_d, vault, path) = vault_with_note("first text").await;
    assert_eq!(vault.card_status(&path).await.unwrap(), CardStatus::None);
    let hash = vault.note_source_hash(&path).await.unwrap();
    vault
        .write_card(&path, &hash, sample_card(), stamp())
        .await
        .unwrap();
    assert!(matches!(
        vault.card_status(&path).await.unwrap(),
        CardStatus::Current(_)
    ));

    vault.save_note(&path, "second text").await.unwrap();
    assert!(matches!(
        vault.card_status(&path).await.unwrap(),
        CardStatus::Stale(_)
    ));
    // Decision 3: the stale card's words still find the note.
    assert_eq!(search_paths(&vault, "backpressure").await, vec!["/a.md"]);

    let hash = vault.note_source_hash(&path).await.unwrap();
    vault
        .write_card(&path, &hash, sample_card(), stamp())
        .await
        .unwrap();
    assert!(matches!(
        vault.card_status(&path).await.unwrap(),
        CardStatus::Current(_)
    ));
}

#[tokio::test]
async fn card_status_of_an_orphan_card_is_none() {
    let (dir, vault, _path) = vault_with_note("text").await;
    let file = card_file_on_disk(dir.path(), "gone.md.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        card_json(
            "/gone.md",
            "0000000000000000",
            "word",
            "2026-12-01T10:00:00Z",
        ),
    )
    .unwrap();
    assert_eq!(
        vault
            .card_status(&VaultPath::new("/gone.md"))
            .await
            .unwrap(),
        CardStatus::None
    );
}

#[tokio::test]
async fn invalid_card_is_refused() {
    let long_note = vec!["word"; 80].join(" ");
    let (dir, vault, path) = vault_with_note(&long_note).await;
    let hash = vault.note_source_hash(&path).await.unwrap();
    let mut card = sample_card();
    card.summary = vec!["word"; 61].join(" ");
    let err = vault
        .write_card(&path, &hash, card, stamp())
        .await
        .unwrap_err();
    assert!(matches!(err, CardError::Invalid(_)), "{err:?}");
    let mut card = sample_card();
    card.keywords.truncate(7);
    let err = vault
        .write_card(&path, &hash, card, stamp())
        .await
        .unwrap_err();
    assert!(matches!(err, CardError::Invalid(_)), "{err:?}");
    assert!(!card_file_on_disk(dir.path(), "a.md.json").exists());
    let err = vault
        .write_card(&VaultPath::new("/gone.md"), &hash, sample_card(), stamp())
        .await
        .unwrap_err();
    assert!(matches!(err, CardError::NoSuchNote), "{err:?}");
}

#[test]
fn source_hash_ignores_path_and_mtime() {
    let text = "# Same\n\nsame text";
    let (a, _, _) = NoteDetails::index_data_of(&VaultPath::new("/a.md"), text);
    let (b, _, _) = NoteDetails::index_data_of(&VaultPath::new("/deep/b.md"), text);
    assert_eq!(a.hash, b.hash);
    assert_eq!(
        crate::card::source_hash_of(text),
        format!("{:016x}", a.hash)
    );
}

#[tokio::test]
async fn note_source_hash_is_the_same_for_the_same_text() {
    let (_d, vault, path) = vault_with_note("same text").await;
    let other = VaultPath::new("/sub/c.md");
    vault.create_note(&other, "same text").await.unwrap();
    let a = vault.note_source_hash(&path).await.unwrap();
    assert_eq!(a, vault.note_source_hash(&other).await.unwrap());
    assert_eq!(a.len(), 16);
}

#[tokio::test]
async fn card_arriving_by_sync_is_indexed_on_next_scan() {
    let (dir, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    let hash = vault.note_source_hash(&path).await.unwrap();
    let file = card_file_on_disk(dir.path(), "a.md.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        card_json("/a.md", &hash, "zebrafish", "2026-12-01T10:00:00Z"),
    )
    .unwrap();
    vault.index_notes(NotesValidation::Fast).await.unwrap();
    assert_eq!(search_paths(&vault, "zebrafish").await, vec!["/a.md"]);

    // The card changes and the note does not: the next scan sees it.
    std::fs::write(
        &file,
        card_json("/a.md", &hash, "platypus", "2026-12-01T11:00:00Z"),
    )
    .unwrap();
    vault.index_notes(NotesValidation::None).await.unwrap();
    assert_eq!(search_paths(&vault, "platypus").await, vec!["/a.md"]);
    assert!(search_paths(&vault, "zebrafish").await.is_empty());

    // The card goes away: so does its row.
    std::fs::remove_file(&file).unwrap();
    vault.index_notes(NotesValidation::None).await.unwrap();
    assert!(search_paths(&vault, "platypus").await.is_empty());
}

#[tokio::test]
async fn conflict_copy_with_matching_hash_wins() {
    let (dir, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    let hash = vault.note_source_hash(&path).await.unwrap();
    let own = card_file_on_disk(dir.path(), "a.md.json");
    let copy = card_file_on_disk(
        dir.path(),
        "a.md.sync-conflict-20261201-120000-ABCDEFG.json",
    );
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    // The own file is newer but stale; the copy matches the note.
    std::fs::write(
        &own,
        card_json(
            "/a.md",
            "0000000000000000",
            "zebrafish",
            "2026-12-01T12:00:00Z",
        ),
    )
    .unwrap();
    std::fs::write(
        &copy,
        card_json("/a.md", &hash, "platypus", "2026-12-01T09:00:00Z"),
    )
    .unwrap();
    vault.index_notes(NotesValidation::Fast).await.unwrap();
    assert_eq!(search_paths(&vault, "platypus").await, vec!["/a.md"]);
    assert!(search_paths(&vault, "zebrafish").await.is_empty());
    assert!(!copy.exists());
    assert!(std::fs::read_to_string(&own).unwrap().contains("platypus"));
}

#[tokio::test]
async fn conflict_copy_without_matching_hash_keeps_the_later_card() {
    let (dir, vault, _path) = vault_with_note("we dropped messages when the queue filled").await;
    let own = card_file_on_disk(dir.path(), "a.md.json");
    let copy = card_file_on_disk(dir.path(), "a.md (Ana's conflicted copy 2026-12-01).json");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(
        &own,
        card_json(
            "/a.md",
            "0000000000000000",
            "zebrafish",
            "2026-12-01T08:00:00Z",
        ),
    )
    .unwrap();
    std::fs::write(
        &copy,
        card_json(
            "/a.md",
            "0000000000000001",
            "platypus",
            "2026-12-01T09:00:00Z",
        ),
    )
    .unwrap();
    vault.index_notes(NotesValidation::Fast).await.unwrap();
    assert_eq!(search_paths(&vault, "platypus").await, vec!["/a.md"]);
    assert!(!copy.exists());
}

#[tokio::test]
async fn wiki_frontmatter_is_the_card() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
    crate::nfs::wiki_declaration::write_wiki_declaration(&ws, &declaration)
        .await
        .unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let page = VaultPath::new("/wiki/queues.md");
    vault
        .create_note(
            &page,
            "---\ndescription: How queues fill.\nkeywords: [backpressure, overflow]\n---\n# Queues\n",
        )
        .await
        .unwrap();
    let row = vault.index.card_row(&page).await.unwrap();
    assert_eq!(
        row,
        Some((
            "How queues fill.".to_string(),
            "backpressure overflow".to_string()
        ))
    );
    let free = VaultPath::new("/free.md");
    vault
        .create_note(&free, "---\nsummary: Not a wiki page.\n---\ntext")
        .await
        .unwrap();
    assert_eq!(vault.index.card_row(&free).await.unwrap(), None);

    let hash = vault.note_source_hash(&page).await.unwrap();
    let err = vault
        .write_card(&page, &hash, sample_card(), stamp())
        .await
        .unwrap_err();
    assert!(matches!(err, CardError::Invalid(_)), "{err:?}");
}

#[tokio::test]
async fn write_card_refuses_a_wiki_index_or_log_note() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/wiki/sources"), &VaultPath::new("/wiki"));
    crate::nfs::wiki_declaration::write_wiki_declaration(&ws, &declaration)
        .await
        .unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let text = vec!["word"; 80].join(" ");
    for p in [
        "/wiki/index.md",
        "/wiki/bees/log.md",
        "/notes/index.md",
        "/wiki/sources/index.md",
    ] {
        vault.create_note(&VaultPath::new(p), &text).await.unwrap();
    }
    for p in ["/wiki/index.md", "/wiki/bees/log.md"] {
        let path = VaultPath::new(p);
        let hash = vault.note_source_hash(&path).await.unwrap();
        let err = vault
            .write_card(&path, &hash, sample_card(), stamp())
            .await
            .unwrap_err();
        // The message names the reason: the name is reserved. The note may
        // be one the user wrote, so it does not call the note generated.
        assert!(
            matches!(&err, CardError::Invalid(m) if m.contains("reserves")),
            "{p}: {err:?}"
        );
    }
    let cards = dir.path().join(".kimun").join("cards");
    let written = std::fs::read_dir(&cards).map(|d| d.count()).unwrap_or(0);
    assert_eq!(written, 0, "a refused note left a card file");
    for p in ["/notes/index.md", "/wiki/sources/index.md"] {
        let free = VaultPath::new(p);
        let hash = vault.note_source_hash(&free).await.unwrap();
        vault
            .write_card(&free, &hash, sample_card(), stamp())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn takes_card_file_is_false_for_wiki_pages_and_reserved_notes() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/wiki/sources"), &VaultPath::new("/wiki"));
    crate::nfs::wiki_declaration::write_wiki_declaration(&ws, &declaration)
        .await
        .unwrap();
    let vault = make_vault(dir.path()).await;
    for p in ["/wiki/queues.md", "/wiki/index.md", "/wiki/log.md"] {
        assert!(!vault.takes_card_file(&VaultPath::new(p)), "{p}");
    }
    for p in ["/free.md", "/notes/index.md", "/wiki/sources/index.md"] {
        assert!(vault.takes_card_file(&VaultPath::new(p)), "{p}");
    }
}

#[tokio::test]
async fn card_summary_is_a_wiki_pages_description_only() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
    crate::nfs::wiki_declaration::write_wiki_declaration(&ws, &declaration)
        .await
        .unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let page = VaultPath::new("/wiki/queues.md");
    vault
        .create_note(
            &page,
            "---\ndescription: How  queues   fill.\n---\n# Queues\n",
        )
        .await
        .unwrap();
    let free = VaultPath::new("/free.md");
    vault
        .create_note(&free, "---\ndescription: Imported gist.\n---\n# Free\n")
        .await
        .unwrap();
    assert_eq!(
        vault.card_summary(&page).await.as_deref(),
        Some("How queues fill.")
    );
    assert_eq!(vault.card_summary(&free).await, None);
}

#[tokio::test]
async fn card_summary_of_a_stale_card_is_none_even_with_a_description() {
    let (dir, vault, _p) = vault_with_note("text").await;
    let path = VaultPath::new("/d.md");
    vault
        .create_note(&path, "---\ndescription: Imported gist.\n---\n# D\n")
        .await
        .unwrap();
    let file = card_file_on_disk(dir.path(), "d.md.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        card_json("/d.md", "0000000000000000", "word", "2026-12-01T10:00:00Z"),
    )
    .unwrap();
    assert!(matches!(
        vault.card_status(&path).await.unwrap(),
        CardStatus::Stale(_)
    ));
    assert_eq!(vault.card_summary(&path).await, None);
}

#[tokio::test]
async fn card_summary_of_a_current_card_is_its_summary() {
    let (_d, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    assert_eq!(vault.card_summary(&path).await, None);
    let hash = vault.note_source_hash(&path).await.unwrap();
    vault
        .write_card(&path, &hash, sample_card(), stamp())
        .await
        .unwrap();
    let expected = sample_card()
        .summary
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(vault.card_summary(&path).await, Some(expected));
}

#[tokio::test]
async fn orphan_card_is_ignored() {
    let (dir, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    let gone = card_file_on_disk(dir.path(), "gone.md.json");
    std::fs::create_dir_all(gone.parent().unwrap()).unwrap();
    std::fs::write(
        &gone,
        card_json(
            "/gone.md",
            "0000000000000000",
            "zebrafish",
            "2026-12-01T08:00:00Z",
        ),
    )
    .unwrap();
    let hash = vault.note_source_hash(&path).await.unwrap();
    vault
        .write_card(&path, &hash, sample_card(), stamp())
        .await
        .unwrap();
    vault.index_notes(NotesValidation::Full).await.unwrap();
    assert!(search_paths(&vault, "zebrafish").await.is_empty());

    // A card whose note was deleted does not appear either. The orphan the
    // vault never knew stays (Task 3 removes it), and the deleted note's own
    // card goes with it (decision 6).
    vault.delete_note(&path).await.unwrap();
    vault.index_notes(NotesValidation::Full).await.unwrap();
    assert!(search_paths(&vault, "backpressure").await.is_empty());
    assert!(gone.exists());
    assert!(!card_file_on_disk(dir.path(), "a.md.json").exists());
}

#[tokio::test]
async fn write_card_is_refused_when_switched_off() {
    let (dir, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    std::fs::create_dir_all(dir.path().join(".kimun")).unwrap();
    std::fs::write(
        dir.path().join(".kimun").join("retrieval.toml"),
        "write_cards = false\n",
    )
    .unwrap();
    // Disabled comes before every other check, a stale hash included.
    let err = vault
        .write_card(&path, "0000000000000000", sample_card(), stamp())
        .await
        .unwrap_err();
    assert!(matches!(err, CardError::Disabled), "{err:?}");
    assert!(err.to_string().contains(".kimun/retrieval.toml"));
    assert!(!card_file_on_disk(dir.path(), "a.md.json").exists());
}

#[tokio::test]
async fn missing_retrieval_toml_allows_cards() {
    let (dir, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    assert!(!dir.path().join(".kimun").join("retrieval.toml").exists());
    let hash = vault.note_source_hash(&path).await.unwrap();
    vault
        .write_card(&path, &hash, sample_card(), stamp())
        .await
        .unwrap();
    assert!(card_file_on_disk(dir.path(), "a.md.json").exists());
}

#[tokio::test]
async fn card_word_does_not_match_every_carded_note() {
    let (_d, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    let hash = vault.note_source_hash(&path).await.unwrap();
    vault
        .write_card(&path, &hash, sample_card(), stamp())
        .await
        .unwrap();
    assert_eq!(search_paths(&vault, "backpressure").await, vec!["/a.md"]);
    assert!(search_paths(&vault, "card").await.is_empty());
    assert!(search_paths(&vault, "@card").await.is_empty());
}

/// Writes a card for `note` as a sync tool would, with `keyword` first.
fn put_card_file(dir: &std::path::Path, note: &str, file: &str, hash: &str, keyword: &str) {
    let path = card_file_on_disk(dir, file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        card_json(note, hash, keyword, "2026-12-01T10:00:00Z"),
    )
    .unwrap();
}

#[tokio::test]
async fn card_term_and_body_term_combine() {
    let (_d, vault, path) = vault_with_note("we read from kafka when the queue filled").await;
    let hash = vault.note_source_hash(&path).await.unwrap();
    vault
        .write_card(&path, &hash, sample_card(), stamp())
        .await
        .unwrap();
    // "backpressure" is only in the card, "kafka" only in the body.
    assert_eq!(
        search_paths(&vault, "backpressure kafka").await,
        vec!["/a.md"]
    );
    // A question word combines with a body word too.
    assert_eq!(search_paths(&vault, "producers kafka").await, vec!["/a.md"]);
    // A query matched only by card words still finds the note.
    assert_eq!(
        search_paths(&vault, "backpressure throttling").await,
        vec!["/a.md"]
    );
    // The card words survive a save of the note and a full rescan.
    vault
        .save_note(&path, "we read from kafka when the queue filled up")
        .await
        .unwrap();
    assert_eq!(
        search_paths(&vault, "backpressure kafka").await,
        vec!["/a.md"]
    );
    vault.index_notes(NotesValidation::Full).await.unwrap();
    assert_eq!(
        search_paths(&vault, "backpressure kafka").await,
        vec!["/a.md"]
    );
    // The summary is not copied to the sections.
    assert!(search_paths(&vault, "service kafka").await.is_empty());
}

#[tokio::test]
async fn card_change_replaces_the_words_on_the_sections() {
    let (dir, vault, path) = vault_with_note("we read from kafka when the queue filled").await;
    let hash = vault.note_source_hash(&path).await.unwrap();
    put_card_file(dir.path(), "/a.md", "a.md.json", &hash, "zebrafish");
    vault.index_notes(NotesValidation::Fast).await.unwrap();
    assert_eq!(search_paths(&vault, "zebrafish kafka").await, vec!["/a.md"]);
    put_card_file(dir.path(), "/a.md", "a.md.json", &hash, "platypus");
    vault.index_notes(NotesValidation::None).await.unwrap();
    assert_eq!(search_paths(&vault, "platypus kafka").await, vec!["/a.md"]);
    assert!(search_paths(&vault, "zebrafish kafka").await.is_empty());
    std::fs::remove_file(card_file_on_disk(dir.path(), "a.md.json")).unwrap();
    vault.index_notes(NotesValidation::None).await.unwrap();
    assert!(search_paths(&vault, "platypus kafka").await.is_empty());
    assert_eq!(search_paths(&vault, "kafka").await, vec!["/a.md"]);
}

#[tokio::test]
async fn wiki_card_term_and_body_term_combine() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
    crate::nfs::wiki_declaration::write_wiki_declaration(&ws, &declaration)
        .await
        .unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let page = VaultPath::new("/wiki/queues.md");
    vault
        .create_note(
            &page,
            "---\nsummary: How queues fill.\nkeywords: [backpressure, overflow]\n---\n# Queues\n\nkafka topics\n",
        )
        .await
        .unwrap();
    assert_eq!(
        search_paths(&vault, "backpressure kafka").await,
        vec!["/wiki/queues.md"]
    );
}

#[tokio::test]
async fn exclusion_ignores_card_words() {
    let (_d, vault, path) = vault_with_note("we read from kafka when the queue filled").await;
    let hash = vault.note_source_hash(&path).await.unwrap();
    let mut card = sample_card();
    card.keywords[0] = "meeting".to_string();
    vault.write_card(&path, &hash, card, stamp()).await.unwrap();
    // The card says "meeting", the note does not: `-meeting` keeps it.
    assert_eq!(search_paths(&vault, "kafka -meeting").await, vec!["/a.md"]);
    // A word of the note still excludes it.
    assert!(search_paths(&vault, "kafka -queue").await.is_empty());
}

#[tokio::test]
async fn rebuild_indexes_every_card() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let words = ["zebrafish", "platypus", "axolotl", "narwhal", "pangolin"];
    for (i, word) in words.iter().enumerate() {
        let path = VaultPath::new(format!("/n{i}.md"));
        vault
            .create_note(&path, &format!("kafka note number {i}"))
            .await
            .unwrap();
        let hash = vault.note_source_hash(&path).await.unwrap();
        put_card_file(
            dir.path(),
            &format!("/n{i}.md"),
            &format!("n{i}.md.json"),
            &hash,
            word,
        );
    }
    vault.recreate_index().await.unwrap();
    for (i, word) in words.iter().enumerate() {
        assert_eq!(search_paths(&vault, word).await, vec![format!("/n{i}.md")]);
        assert_eq!(
            search_paths(&vault, &format!("{word} kafka")).await,
            vec![format!("/n{i}.md")]
        );
    }
}

#[tokio::test]
async fn subtree_scan_indexes_its_cards() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let words = ["zebrafish", "platypus", "axolotl"];
    for (i, _) in words.iter().enumerate() {
        vault
            .create_note(
                &VaultPath::new(format!("/sub/n{i}.md")),
                &format!("kafka note number {i}"),
            )
            .await
            .unwrap();
    }
    for (i, word) in words.iter().enumerate() {
        let path = VaultPath::new(format!("/sub/n{i}.md"));
        let hash = vault.note_source_hash(&path).await.unwrap();
        put_card_file(
            dir.path(),
            &format!("/sub/n{i}.md"),
            &format!("sub/n{i}.md.json"),
            &hash,
            word,
        );
    }
    let options = VaultBrowseOptionsBuilder::new(&VaultPath::new("/sub"))
        .recursive(true)
        .build();
    vault.browse_vault(options).await.unwrap();
    for (i, word) in words.iter().enumerate() {
        assert_eq!(
            search_paths(&vault, &format!("{word} kafka")).await,
            vec![format!("/sub/n{i}.md")]
        );
    }
}

// ---- cards follow their note ----

async fn write_card_for(vault: &NoteVault, path: &VaultPath) {
    let hash = vault.note_source_hash(path).await.unwrap();
    vault
        .write_card(path, &hash, sample_card(), stamp())
        .await
        .unwrap();
}

#[tokio::test]
async fn card_follows_a_note_rename() {
    let (dir, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    write_card_for(&vault, &path).await;
    let to = VaultPath::new("/sub/c.md");
    vault.rename_note(&path, &to).await.unwrap();

    assert!(!card_file_on_disk(dir.path(), "a.md.json").exists());
    let written = std::fs::read_to_string(card_file_on_disk(dir.path(), "sub/c.md.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(json["source_path"], "/sub/c.md");
    assert!(matches!(
        vault.card_status(&to).await.unwrap(),
        CardStatus::Current(_)
    ));
    assert_eq!(
        search_paths(&vault, "backpressure").await,
        vec!["/sub/c.md"]
    );
    vault.index_notes(NotesValidation::Full).await.unwrap();
    assert_eq!(
        search_paths(&vault, "backpressure").await,
        vec!["/sub/c.md"]
    );
}

#[tokio::test]
async fn card_follows_a_note_with_capitals_in_its_path() {
    let dir = TempDir::new().unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    std::fs::create_dir_all(dir.path().join("Work")).unwrap();
    std::fs::write(dir.path().join("Work").join("A.md"), "we dropped messages").unwrap();
    vault.index_notes(NotesValidation::Full).await.unwrap();
    let from = VaultPath::new("/work/a.md");
    write_card_for(&vault, &from).await;
    assert!(card_file_on_disk(dir.path(), "work/a.md.json").exists());

    let to = VaultPath::new("/work/b.md");
    vault.rename_note(&from, &to).await.unwrap();
    assert!(matches!(
        vault.card_status(&to).await.unwrap(),
        CardStatus::Current(_)
    ));
}

#[tokio::test]
async fn a_moved_card_is_stale_when_the_move_rewrote_its_links() {
    let (_d, vault, _p) = vault_with_note("text").await;
    let from = VaultPath::new("/d/a.md");
    vault
        .create_note(&from, "see [b](../b.md) we dropped messages")
        .await
        .unwrap();
    write_card_for(&vault, &from).await;
    let to = VaultPath::new("/d/sub/a.md");
    vault.rename_note(&from, &to).await.unwrap();
    assert!(matches!(
        vault.card_status(&to).await.unwrap(),
        CardStatus::Stale(_)
    ));
    assert_eq!(
        search_paths(&vault, "backpressure").await,
        vec!["/d/sub/a.md"]
    );
}

#[tokio::test]
async fn card_follows_a_directory_rename() {
    let (dir, vault, _p) = vault_with_note("text").await;
    let from = VaultPath::new("/d/a.md");
    vault
        .create_note(&from, "we dropped messages")
        .await
        .unwrap();
    write_card_for(&vault, &from).await;
    vault
        .rename_directory(&VaultPath::new("/d"), &VaultPath::new("/e"))
        .await
        .unwrap();
    assert!(card_file_on_disk(dir.path(), "e/a.md.json").exists());
    assert!(!card_file_on_disk(dir.path(), "d/a.md.json").exists());
    vault.index_notes(NotesValidation::Full).await.unwrap();
    assert_eq!(search_paths(&vault, "backpressure").await, vec!["/e/a.md"]);
}

#[tokio::test]
async fn a_directory_move_replaces_orphans_and_keeps_other_files() {
    let (dir, vault, _p) = vault_with_note("text").await;
    let from = VaultPath::new("/d/a.md");
    vault
        .create_note(&from, "we dropped messages")
        .await
        .unwrap();
    write_card_for(&vault, &from).await;
    let e = card_file_on_disk(dir.path(), "e");
    std::fs::create_dir_all(&e).unwrap();
    std::fs::write(
        e.join("a.md.json"),
        card_json(
            "/e/a.md",
            "0000000000000000",
            "orphanword",
            "2026-12-01T10:00:00Z",
        ),
    )
    .unwrap();
    std::fs::write(
        e.join("other.md.json"),
        card_json(
            "/e/other.md",
            "0000000000000000",
            "otherword",
            "2026-12-01T10:00:00Z",
        ),
    )
    .unwrap();
    vault
        .rename_directory(&VaultPath::new("/d"), &VaultPath::new("/e"))
        .await
        .unwrap();
    let card = vault
        .read_card(&VaultPath::new("/e/a.md"))
        .await
        .unwrap()
        .unwrap();
    assert!(card.card.keywords.iter().any(|k| k == "backpressure"));
    assert!(!card.card.keywords.iter().any(|k| k == "orphanword"));
    assert!(e.join("other.md.json").exists());
}

#[tokio::test]
async fn card_is_removed_with_its_note() {
    let (dir, vault, path) = vault_with_note("we dropped messages").await;
    write_card_for(&vault, &path).await;
    vault.delete_note(&path).await.unwrap();
    assert!(!card_file_on_disk(dir.path(), "a.md.json").exists());
    vault.create_note(&path, "other text").await.unwrap();
    assert_eq!(vault.card_status(&path).await.unwrap(), CardStatus::None);
    vault.index_notes(NotesValidation::Full).await.unwrap();
    assert!(search_paths(&vault, "backpressure").await.is_empty());
}

#[tokio::test]
async fn a_deleted_note_takes_the_conflict_copies_of_its_card() {
    let (dir, vault, path) = vault_with_note("we dropped messages").await;
    write_card_for(&vault, &path).await;
    let copy = "a.md.sync-conflict-20261201-120000-ABCDEFG.json";
    std::fs::write(
        card_file_on_disk(dir.path(), copy),
        card_json(
            "/a.md",
            "0000000000000000",
            "copyword",
            "2026-12-01T10:00:00Z",
        ),
    )
    .unwrap();
    vault.delete_note(&path).await.unwrap();
    assert!(!card_file_on_disk(dir.path(), "a.md.json").exists());
    assert!(!card_file_on_disk(dir.path(), copy).exists());
}

#[tokio::test]
async fn cards_are_removed_with_their_directory() {
    let (dir, vault, _p) = vault_with_note("text").await;
    let note = VaultPath::new("/d/a.md");
    vault
        .create_note(&note, "we dropped messages")
        .await
        .unwrap();
    write_card_for(&vault, &note).await;
    assert!(card_file_on_disk(dir.path(), "d").exists());
    vault.delete_directory(&VaultPath::new("/d")).await.unwrap();
    assert!(!card_file_on_disk(dir.path(), "d").exists());
}

#[tokio::test]
async fn a_failed_card_move_never_fails_the_rename() {
    let (dir, vault, path) = vault_with_note("we dropped messages").await;
    write_card_for(&vault, &path).await;
    let blocker = card_file_on_disk(dir.path(), "sub");
    std::fs::write(&blocker, "not a folder").unwrap();
    let to = VaultPath::new("/sub/c.md");
    vault.rename_note(&path, &to).await.unwrap();
    assert!(dir.path().join("sub").join("c.md").exists());
}

#[tokio::test]
async fn a_card_moved_to_a_relative_path_gets_an_absolute_source_path() {
    let (dir, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    write_card_for(&vault, &path).await;
    vault
        .rename_note(&path, &VaultPath::new("sub/c.md"))
        .await
        .unwrap();
    let written = std::fs::read_to_string(card_file_on_disk(dir.path(), "sub/c.md.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(json["source_path"], "/sub/c.md");
}

// ---- orphan cards ----

/// A full scan with no grace period, so an orphan counts as old at once.
async fn full_scan_with_no_grace(vault: &NoteVault) {
    crate::sync::VaultSync::new(&vault.index, vault.workspace_path())
        .with_orphan_grace(Duration::ZERO)
        .run(&VaultPath::root(), true, NotesValidation::Fast, None)
        .await
        .unwrap();
}

/// Writes a card file for `note` as a sync tool would, outside the vault API.
fn write_orphan_card(dir: &std::path::Path, name: &str, note: &str, source_hash: &str) {
    let file = card_file_on_disk(dir, name);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        card_json(note, source_hash, "orphanword", "2026-12-01T10:00:00Z"),
    )
    .unwrap();
}

#[tokio::test]
async fn an_externally_moved_note_gets_its_card_back() {
    let (dir, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    write_card_for(&vault, &path).await;
    std::fs::rename(dir.path().join("a.md"), dir.path().join("moved.md")).unwrap();
    vault.index_notes(NotesValidation::Fast).await.unwrap();

    let moved = VaultPath::new("/moved.md");
    assert!(matches!(
        vault.card_status(&moved).await.unwrap(),
        CardStatus::Current(_)
    ));
    assert!(!card_file_on_disk(dir.path(), "a.md.json").exists());
    assert_eq!(
        search_paths(&vault, "backpressure").await,
        vec!["/moved.md"]
    );
}

#[tokio::test]
async fn a_reattached_card_leaves_no_conflict_copy_behind() {
    let (dir, vault, path) = vault_with_note("we dropped messages when the queue filled").await;
    write_card_for(&vault, &path).await;
    let copy = "a.md.sync-conflict-20261201-120000-ABCDEFG.json";
    write_orphan_card(dir.path(), copy, "/a.md", "0000000000000000");
    std::fs::rename(dir.path().join("a.md"), dir.path().join("moved.md")).unwrap();
    vault.index_notes(NotesValidation::Fast).await.unwrap();

    assert!(matches!(
        vault
            .card_status(&VaultPath::new("/moved.md"))
            .await
            .unwrap(),
        CardStatus::Current(_)
    ));
    assert!(!card_file_on_disk(dir.path(), copy).exists());
}

#[tokio::test]
async fn two_notes_with_the_same_text_get_no_reattached_card() {
    let text = "we dropped messages when the queue filled";
    let (dir, vault, path) = vault_with_note(text).await;
    write_card_for(&vault, &path).await;
    let c = VaultPath::new("/c.md");
    let d = VaultPath::new("/d.md");
    vault.create_note(&c, text).await.unwrap();
    vault.create_note(&d, text).await.unwrap();
    std::fs::remove_file(dir.path().join("a.md")).unwrap();
    vault.index_notes(NotesValidation::Fast).await.unwrap();

    assert_eq!(vault.card_status(&c).await.unwrap(), CardStatus::None);
    assert_eq!(vault.card_status(&d).await.unwrap(), CardStatus::None);
    // The orphan is new on this machine, so the grace period keeps it.
    assert!(card_file_on_disk(dir.path(), "a.md.json").exists());
}

#[tokio::test]
async fn an_old_orphan_card_is_removed_with_its_conflict_copies() {
    let (dir, vault, _p) = vault_with_note("text").await;
    write_orphan_card(dir.path(), "gone.md.json", "/gone.md", "0000000000000000");
    write_orphan_card(
        dir.path(),
        "gone.md.sync-conflict-20261201-120000-ABCDEFG.json",
        "/gone.md",
        "0000000000000000",
    );
    full_scan_with_no_grace(&vault).await;

    assert!(!card_file_on_disk(dir.path(), "gone.md.json").exists());
    assert!(!card_file_on_disk(
        dir.path(),
        "gone.md.sync-conflict-20261201-120000-ABCDEFG.json"
    )
    .exists());
}

#[tokio::test]
async fn a_card_written_long_ago_but_just_arrived_is_kept() {
    let (dir, vault, _p) = vault_with_note("text").await;
    let text = "the later note arrives after its card";
    let hash = crate::card::format_source_hash(crate::nfs::hash_text(text));
    write_orphan_card(dir.path(), "later.md.json", "/later.md", &hash);
    let file = card_file_on_disk(dir.path(), "later.md.json");
    let month_ago = std::time::SystemTime::now() - Duration::from_secs(30 * 24 * 60 * 60);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(month_ago)
        .unwrap();
    vault.index_notes(NotesValidation::Fast).await.unwrap();
    assert!(file.exists());

    let later = VaultPath::new("/later.md");
    vault.create_note(&later, text).await.unwrap();
    vault.index_notes(NotesValidation::Fast).await.unwrap();
    assert!(matches!(
        vault.card_status(&later).await.unwrap(),
        CardStatus::Current(_)
    ));
}

#[tokio::test]
async fn a_folder_scan_never_removes_cards() {
    let (dir, vault, _p) = vault_with_note("text").await;
    vault
        .create_note(&VaultPath::new("/d/x.md"), "a note in the folder")
        .await
        .unwrap();
    write_orphan_card(
        dir.path(),
        "d/gone.md.json",
        "/d/gone.md",
        "0000000000000000",
    );
    crate::sync::VaultSync::new(&vault.index, vault.workspace_path())
        .with_orphan_grace(Duration::ZERO)
        .run(&VaultPath::new("/d"), false, NotesValidation::Fast, None)
        .await
        .unwrap();
    assert!(card_file_on_disk(dir.path(), "d/gone.md.json").exists());

    full_scan_with_no_grace(&vault).await;
    assert!(!card_file_on_disk(dir.path(), "d/gone.md.json").exists());
}

/// A move that takes a note into or out of the wiki folder re-indexes its
/// card: the frontmatter card in the wiki, the card file outside it. A scan
/// skips wiki pages, so nothing else would correct it. Both a note move and
/// a folder move, in both directions.
#[tokio::test]
async fn a_move_across_the_wiki_border_reindexes_the_card() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
    crate::nfs::wiki_declaration::write_wiki_declaration(&ws, &declaration)
        .await
        .unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let text = "---\ndescription: How queues fill.\nkeywords: [backpressure, overflow]\n---\n# Q\n";
    let frontmatter_card = Some((
        "How queues fill.".to_string(),
        "backpressure overflow".to_string(),
    ));
    for (note, file) in [
        ("/notes/q.md", "notes/q.md.json"),
        ("/notes/dir/r.md", "notes/dir/r.md.json"),
    ] {
        vault
            .create_note(&VaultPath::new(note), text)
            .await
            .unwrap();
        let card = card_file_on_disk(dir.path(), file);
        std::fs::create_dir_all(card.parent().unwrap()).unwrap();
        std::fs::write(
            &card,
            card_json(note, "0", "cardword", "2026-12-01T10:00:00Z"),
        )
        .unwrap();
    }
    vault.index_notes(NotesValidation::Fast).await.unwrap();
    let outside = vault
        .index
        .card_row(&VaultPath::new("/notes/q.md"))
        .await
        .unwrap();
    assert!(
        outside
            .as_ref()
            .is_some_and(|(_, k)| k.contains("cardword")),
        "{outside:?}"
    );

    // A note move, in and out.
    let (from, to) = (VaultPath::new("/notes/q.md"), VaultPath::new("/wiki/q.md"));
    vault.rename_note(&from, &to).await.unwrap();
    assert_eq!(vault.index.card_row(&to).await.unwrap(), frontmatter_card);
    vault.rename_note(&to, &from).await.unwrap();
    assert_eq!(vault.index.card_row(&from).await.unwrap(), outside);

    // A folder move, in and out.
    let (from, to) = (VaultPath::new("/notes/dir"), VaultPath::new("/wiki/dir"));
    let (note_out, note_in) = (
        VaultPath::new("/notes/dir/r.md"),
        VaultPath::new("/wiki/dir/r.md"),
    );
    let before = vault.index.card_row(&note_out).await.unwrap();
    vault.rename_directory(&from, &to).await.unwrap();
    assert_eq!(
        vault.index.card_row(&note_in).await.unwrap(),
        frontmatter_card
    );
    vault.rename_directory(&to, &from).await.unwrap();
    assert_eq!(vault.index.card_row(&note_out).await.unwrap(), before);
}

#[tokio::test]
async fn a_wiki_pages_stray_card_survives_a_full_scan() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
    crate::nfs::wiki_declaration::write_wiki_declaration(&ws, &declaration)
        .await
        .unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let page = VaultPath::new("/wiki/queues.md");
    vault
        .create_note(
            &page,
            "---\ndescription: How queues fill.\nkeywords: [backpressure, overflow]\n---\n# Queues\n",
        )
        .await
        .unwrap();
    let hash = vault.note_source_hash(&page).await.unwrap();
    // A stray card file for the page, and an orphan whose source hash is
    // the page's, so a reattach would pick the page if it were allowed.
    let stray = card_file_on_disk(dir.path(), "wiki/queues.md.json");
    std::fs::create_dir_all(stray.parent().unwrap()).unwrap();
    std::fs::write(
        &stray,
        card_json(
            "/wiki/queues.md",
            &hash,
            "strayword",
            "2026-12-01T10:00:00Z",
        ),
    )
    .unwrap();
    write_orphan_card(dir.path(), "gone.md.json", "/gone.md", &hash);
    // A second page with no card file, and an orphan with its hash.
    let bare = VaultPath::new("/wiki/logs.md");
    vault
        .create_note(&bare, "---\ndescription: How logs rotate.\n---\n# Logs\n")
        .await
        .unwrap();
    let bare_hash = vault.note_source_hash(&bare).await.unwrap();
    write_orphan_card(dir.path(), "old.md.json", "/old.md", &bare_hash);

    full_scan_with_no_grace(&vault).await;

    assert!(
        !card_file_on_disk(dir.path(), "wiki/logs.md.json").exists(),
        "an orphan card was reattached to a wiki page"
    );

    let kept = std::fs::read_to_string(&stray).expect("the stray card file is kept");
    assert!(kept.contains("strayword"), "{kept}");
    assert!(
        !kept.contains("orphanword"),
        "the orphan moved onto the page: {kept}"
    );
    assert_eq!(
        vault.index.card_row(&page).await.unwrap(),
        Some((
            "How queues fill.".to_string(),
            "backpressure overflow".to_string()
        ))
    );
    assert!(search_paths(&vault, "strayword").await.is_empty());
    assert!(search_paths(&vault, "orphanword").await.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn a_full_scan_with_read_errors_keeps_orphan_cards() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, vault, _p) = vault_with_note("text").await;
    let note = VaultPath::new("/d/a.md");
    vault
        .create_note(&note, "a note in a folder that cannot be read")
        .await
        .unwrap();
    write_card_for(&vault, &note).await;
    let folder = dir.path().join("d");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o000)).unwrap();
    // A user who reads every folder anyway (root) cannot run this test.
    let unreadable = std::fs::read_dir(&folder).is_err();
    if unreadable {
        full_scan_with_no_grace(&vault).await;
    }
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    if !unreadable {
        return;
    }
    assert!(card_file_on_disk(dir.path(), "d/a.md.json").exists());

    std::fs::remove_file(folder.join("a.md")).unwrap();
    full_scan_with_no_grace(&vault).await;
    assert!(!card_file_on_disk(dir.path(), "d/a.md.json").exists());
}

/// A move that takes the declaration along (the wiki folder itself, here)
/// keeps every page a wiki page, so each page keeps its card row. The index
/// still holds the layout from the vault's open, which must not decide it.
#[tokio::test]
async fn moving_the_wiki_folder_keeps_the_page_cards() {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
    crate::nfs::wiki_declaration::write_wiki_declaration(&ws, &declaration)
        .await
        .unwrap();
    let vault = make_vault(dir.path()).await;
    vault.validate_and_init().await.unwrap();
    let page = VaultPath::new("/wiki/queues.md");
    vault
        .create_note(
            &page,
            "---\ndescription: How queues fill.\nkeywords: [backpressure, overflow]\n---\n# Queues\n",
        )
        .await
        .unwrap();
    let card = vault.index.card_row(&page).await.unwrap();
    assert!(card.is_some());

    vault
        .rename_directory(&VaultPath::new("/wiki"), &VaultPath::new("/kb"))
        .await
        .unwrap();
    let moved = VaultPath::new("/kb/queues.md");
    assert_eq!(vault.index.card_row(&moved).await.unwrap(), card);
}
