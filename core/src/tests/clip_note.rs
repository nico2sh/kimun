// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::nfs::VaultPath;
use crate::note::PropertyValue;
use crate::{NoteVault, SaveClipRequest, SaveSourceRequest, VaultConfig, WikiDeclaration};
use tempfile::TempDir;

async fn vault_with(declared: bool) -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    if declared {
        let declaration =
            WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
        crate::nfs::wiki_declaration::write_wiki_declaration(&ws, &declaration)
            .await
            .unwrap();
    }
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

fn clip(url: &str, title: Option<&str>) -> SaveClipRequest {
    SaveClipRequest {
        url: url.to_string(),
        title: title.map(str::to_string),
        markdown: "Some text.\n".to_string(),
    }
}

fn projects() -> VaultPath {
    VaultPath::new("/projects")
}

async fn save(vault: &NoteVault, url: &str, title: &str) -> VaultPath {
    vault
        .save_clip_note(&projects(), &clip(url, Some(title)))
        .await
        .unwrap()
}

#[tokio::test]
async fn plain_clip_has_only_source_url() {
    let (_dir, vault) = vault_with(false).await;
    let request = clip("https://example.com/a", Some("A page"));
    let path = vault.save_clip_note(&projects(), &request).await.unwrap();
    let properties = vault.get_properties(&path).await.unwrap();
    assert_eq!(properties.len(), 1, "{properties:?}");
    assert_eq!(properties[0].0, "source_url");
    assert_eq!(
        properties[0].1,
        Some(PropertyValue::Text(request.url.clone()))
    );
}

#[tokio::test]
async fn plain_clip_name_is_the_title_slug_without_a_date() {
    let (_dir, vault) = vault_with(false).await;
    let path = save(
        &vault,
        "https://example.com/a",
        "How Rust handles lifetimes",
    )
    .await;
    assert_eq!(
        path,
        VaultPath::note_path_from("/projects/how-rust-handles-lifetimes")
    );
}

#[tokio::test]
async fn plain_clip_name_clash_gets_the_conflict_ending() {
    let (_dir, vault) = vault_with(false).await;
    let first = save(&vault, "https://example.com/a", "Same title").await;
    let second = save(&vault, "https://example.com/b", "Same title").await;
    assert_ne!(first, second);
    assert_eq!(second, VaultPath::note_path_from("/projects/same-title_0"));
}

#[tokio::test]
async fn plain_clip_without_title_or_letters_uses_the_host() {
    let (_dir, vault) = vault_with(false).await;
    let path = save(&vault, "https://example.com/a", "???").await;
    assert!(path.get_name().starts_with("example-com"), "{path}");
}

#[tokio::test]
async fn plain_clip_works_without_a_wiki_declaration() {
    let (_dir, vault) = vault_with(false).await;
    assert!(vault.wiki_declaration().await.unwrap().is_none());
    vault
        .save_clip_note(&projects(), &clip("https://example.com/a", None))
        .await
        .unwrap();
}

#[tokio::test]
async fn note_by_source_url_finds_a_source_and_a_plain_note() {
    let (_dir, vault) = vault_with(true).await;
    let source = vault
        .save_source(&SaveSourceRequest {
            url: "https://example.com/source".to_string(),
            title: Some("Source".to_string()),
            content_type: "text/html".to_string(),
            markdown: "text\n".to_string(),
        })
        .await
        .unwrap();
    let plain = save(&vault, "https://example.com/plain", "Plain").await;
    assert_eq!(
        vault
            .note_by_source_url("https://example.com/source")
            .await
            .unwrap(),
        Some(source)
    );
    assert_eq!(
        vault
            .note_by_source_url("https://example.com/plain")
            .await
            .unwrap(),
        Some(plain)
    );
    assert_eq!(
        vault
            .note_by_source_url("https://example.com/none")
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn note_by_text_property_finds_a_note_by_its_source() {
    let (_dir, vault) = vault_with(false).await;
    let note = VaultPath::note_path_from("/notes/bees");
    vault
        .create_note(
            &note,
            "---\nsource: \"https://a.com/bees\"\n---\n# Bees\n".to_string(),
        )
        .await
        .unwrap();
    let found = |value: &'static str| {
        let vault = &vault;
        async move { vault.note_by_text_property("source", value).await.unwrap() }
    };
    assert_eq!(found(" https://a.com/bees ").await, Some(note));
    assert_eq!(found("https://a.com/bee").await, None);
    assert_eq!(found("").await, None);
    // Another key does not match.
    assert_eq!(
        vault
            .note_by_source_url("https://a.com/bees")
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn note_by_source_url_is_exact() {
    let (_dir, vault) = vault_with(false).await;
    let with_slash = save(&vault, "https://a.com/x/", "One").await;
    assert_eq!(
        vault.note_by_source_url("https://a.com/x").await.unwrap(),
        None
    );
    let without = save(&vault, "https://a.com/x", "Two").await;
    assert_eq!(
        vault.note_by_source_url("https://a.com/x/").await.unwrap(),
        Some(with_slash)
    );
    assert_eq!(
        vault.note_by_source_url("https://a.com/x").await.unwrap(),
        Some(without)
    );
    assert_eq!(
        vault.note_by_source_url("https://A.com/x").await.unwrap(),
        None
    );
}

#[tokio::test]
async fn note_by_source_url_survives_search_syntax_characters() {
    let (_dir, vault) = vault_with(false).await;
    let urls = [
        "https://a.com/?q=\"x\"",
        "https://a.com/?q='x'",
        "https://a.com/?q=\"x'y\"",
        "https://a.com/?p=100%25",
        "https://a.com/a:b",
        "https://a.com/?q=x y",
        "https://a.com/?q=*",
    ];
    let mut saved = Vec::new();
    for (i, url) in urls.iter().enumerate() {
        saved.push(save(&vault, url, &format!("Note {i}")).await);
    }
    for (url, path) in urls.iter().zip(&saved) {
        assert_eq!(
            vault.note_by_source_url(url).await.unwrap().as_ref(),
            Some(path),
            "{url}"
        );
    }
}

/// Entries under `dir`, as names, for a before/after comparison.
fn entries(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn plain_clip_cannot_write_outside_the_vault() {
    let parent = TempDir::new().unwrap();
    let root = parent.path().join("vault");
    std::fs::create_dir(&root).unwrap();
    let ws = crate::system::sys(&root);
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    let before = entries(parent.path());
    let result = vault
        .save_clip_note(
            &VaultPath::new("/../escaped"),
            &clip("https://example.com/a", Some("A page")),
        )
        .await;
    assert_eq!(entries(parent.path()), before, "wrote outside the vault");
    // `VaultPath` keeps the `..` but the vault flattens it at the root, so the
    // note lands inside the vault and nothing is written outside it.
    let path = result.unwrap();
    assert!(root.join("escaped").join("a-page.md").exists());
    assert!(vault.get_note_text(&path).await.is_ok(), "{path}");
}

#[tokio::test]
async fn note_by_source_url_skips_an_indexed_note_whose_file_is_gone() {
    let (dir, vault) = vault_with(false).await;
    let url = "https://example.com/stale";
    let stale = save(&vault, url, "Stale").await;
    std::fs::remove_file(stale.to_pathbuf(dir.path())).unwrap();
    // The index still lists the deleted note.
    assert_eq!(vault.note_by_source_url(url).await.unwrap(), None);

    // A real note with the same address is still found.
    let live = VaultPath::new("/projects/live.md");
    vault
        .create_note(&live, &format!("---\nsource_url: {url}\n---\ntext\n"))
        .await
        .unwrap();
    assert_eq!(vault.note_by_source_url(url).await.unwrap(), Some(live));
}

/// A text file from outside the vault becomes a plain note in the folder:
/// named from the title, with `source` (the file name) and `source_date`,
/// and the file's own frontmatter kept in one block.
#[tokio::test]
async fn a_file_note_records_the_file_name_and_the_date() {
    let (_dir, vault) = vault_with(false).await;
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
    let path = vault
        .save_file_note_on(day, &projects(), "Bee notes.txt", "Bee notes", "Bees.\n")
        .await
        .unwrap();
    assert_eq!(path, VaultPath::new("/projects/bee-notes.md"));
    assert_eq!(
        vault
            .get_property(&path, crate::SOURCE_PROPERTY)
            .await
            .unwrap()
            .flatten(),
        Some(PropertyValue::Text("Bee notes.txt".into()))
    );
    assert_eq!(
        vault
            .get_property(&path, crate::SOURCE_DATE_PROPERTY)
            .await
            .unwrap()
            .flatten(),
        Some(PropertyValue::Date(day))
    );
    let text = vault.get_note_text(&path).await.unwrap();
    assert!(text.ends_with("Bees.\n"), "{text}");

    // A Markdown file with its own frontmatter keeps one block.
    let with_block = "---\ntags: bees\n---\n# Hive\n\nWax.\n";
    let second = vault
        .save_file_note_on(day, &projects(), "hive.md", "Hive", with_block)
        .await
        .unwrap();
    let text = vault.get_note_text(&second).await.unwrap();
    assert_eq!(text.matches("---\n").count(), 2, "{text}");
    assert!(text.contains("tags: bees"), "{text}");
    assert!(text.contains("source: hive.md"), "{text}");

    // The same name again gets a free one.
    let third = vault
        .save_file_note_on(day, &projects(), "Bee notes.txt", "Bee notes", "Again.\n")
        .await
        .unwrap();
    assert_ne!(third, path);
}
