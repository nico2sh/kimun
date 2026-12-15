// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::error::VaultError;
use crate::nfs::VaultPath;
use crate::{NoteVault, VaultConfig, WikiDeclaration, WikiInitOptions, WikiInitReport};
use tempfile::TempDir;

async fn empty_vault() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

fn declaration_text(dir: &TempDir) -> String {
    std::fs::read_to_string(dir.path().join(".kimun").join("wiki.toml")).unwrap()
}

fn schema_path() -> VaultPath {
    VaultPath::new("/wiki").append(&VaultPath::note_path_from("schema"))
}

fn log_path() -> VaultPath {
    VaultPath::new("/wiki").append(&VaultPath::note_path_from("log"))
}

fn all_kept(report: &WikiInitReport) -> bool {
    !report.entries.is_empty() && report.entries.iter().all(|e| !e.created)
}

#[tokio::test]
async fn init_creates_the_structure() {
    let (dir, vault) = empty_vault().await;
    let report = vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    assert!(report.entries.iter().all(|e| e.created));
    assert!(vault.exists(&VaultPath::new("/wiki/sources")).await);
    assert!(vault.exists(&VaultPath::new("/wiki")).await);
    assert!(vault.exists(&schema_path()).await);
    assert!(vault.exists(&log_path()).await);
    assert!(dir.path().join(".kimun").join("wiki.toml").exists());
    let schema = vault.get_note_text(&schema_path()).await.unwrap();
    assert!(schema.contains("/wiki/sources"));
    assert!(schema.contains("/wiki"));
}

#[tokio::test]
async fn init_creates_the_sources_folder_inside_the_wiki() {
    let (_dir, vault) = empty_vault().await;
    vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    let d = vault.wiki_declaration().await.unwrap().unwrap();
    assert_eq!(d.sources_path(), VaultPath::new("/wiki/sources"));
    assert!(vault.exists(&d.sources_path()).await);
}

#[tokio::test]
async fn init_log_has_a_dated_heading() {
    let (_dir, vault) = empty_vault().await;
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
    vault
        .wiki_init_on(WikiInitOptions::default(), day)
        .await
        .unwrap();
    let log = vault.get_note_text(&log_path()).await.unwrap();
    assert_eq!(
        log,
        "# Wiki log\n\n## 2026-12-03\n\n* **Creation**: Set up the wiki.\n"
    );
}

#[tokio::test]
async fn init_twice_changes_nothing() {
    let (dir, vault) = empty_vault().await;
    vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    let toml = declaration_text(&dir);
    let schema = vault.get_note_text(&schema_path()).await.unwrap();
    let log = vault.get_note_text(&log_path()).await.unwrap();
    let report = vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    assert!(all_kept(&report));
    assert_eq!(toml, declaration_text(&dir));
    assert_eq!(schema, vault.get_note_text(&schema_path()).await.unwrap());
    assert_eq!(log, vault.get_note_text(&log_path()).await.unwrap());
}

#[tokio::test]
async fn init_keeps_an_edited_schema_note() {
    let (_dir, vault) = empty_vault().await;
    vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    vault
        .save_note(&schema_path(), "my own rules")
        .await
        .unwrap();
    vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    assert_eq!(
        "my own rules",
        vault.get_note_text(&schema_path()).await.unwrap()
    );
}

#[tokio::test]
async fn init_in_a_vault_with_notes_leaves_them_alone() {
    let (_dir, vault) = empty_vault().await;
    let note = VaultPath::note_path_from("/inbox/idea");
    vault.create_note(&note, "an idea").await.unwrap();
    vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    assert_eq!("an idea", vault.get_note_text(&note).await.unwrap());
}

#[tokio::test]
async fn init_with_custom_folders_writes_them_to_the_declaration() {
    let (_dir, vault) = empty_vault().await;
    vault
        .wiki_init(WikiInitOptions {
            sources: Some(VaultPath::new("/raw")),
            wiki: Some(VaultPath::new("/kb")),
        })
        .await
        .unwrap();
    let d = vault.wiki_declaration().await.unwrap().unwrap();
    assert_eq!(VaultPath::new("/raw"), d.sources_path());
    assert_eq!(VaultPath::new("/kb"), d.wiki_path());
    assert!(vault.exists(&d.schema_path()).await);
    assert!(vault.exists(&d.log_path()).await);
    let schema = vault.get_note_text(&d.schema_path()).await.unwrap();
    assert!(schema.contains("/raw"));
    assert!(schema.contains("/kb/"));
    assert!(
        schema.contains(&d.log),
        "the schema names the declared log {}:\n{schema}",
        d.log
    );
}

#[tokio::test]
async fn init_refuses_overlapping_folders() {
    let (dir, vault) = empty_vault().await;
    let err = vault
        .wiki_init(WikiInitOptions {
            sources: Some(VaultPath::new("/a")),
            wiki: Some(VaultPath::new("/a/b")),
        })
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::InvalidWikiDeclaration { .. }));
    assert!(!dir.path().join(".kimun").join("wiki.toml").exists());
}

#[tokio::test]
async fn init_with_an_existing_declaration_ignores_the_options() {
    let (_dir, vault) = empty_vault().await;
    vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    let before: WikiDeclaration = vault.wiki_declaration().await.unwrap().unwrap();
    let report = vault
        .wiki_init(WikiInitOptions {
            sources: Some(VaultPath::new("/raw")),
            wiki: Some(VaultPath::new("/kb")),
        })
        .await
        .unwrap();
    assert!(all_kept(&report));
    assert_eq!(before, vault.wiki_declaration().await.unwrap().unwrap());
    assert!(!vault.exists(&VaultPath::new("/raw")).await);
}

/// The frontmatter example of the "Page format" section, with its `---`
/// lines.
fn example_frontmatter(template: &str) -> &str {
    let start = template.find("```\n---\n").expect("the example block") + "```\n".len();
    let end = start + template[start..].find("```").expect("the end of the block");
    &template[start..end]
}

#[tokio::test]
async fn schema_example_page_passes_the_check() {
    // An agent that copies the example page, cites the example source in the
    // text, and links it from a parent page writes a page that `wiki check`
    // accepts (design constraint 3).
    let (_dir, vault) = empty_vault().await;
    let d = WikiDeclaration::defaults();
    vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    let template = crate::wiki::schema_template(&d);
    let page = d
        .wiki_path()
        .append(&VaultPath::note_path_from("spaced-repetition"));
    let text = format!(
        "{}# Spaced repetition\n\nReviews at growing intervals beat cramming.[^wozniak-supermemo]\n\n[^wozniak-supermemo]: Wozniak on SuperMemo.\n",
        example_frontmatter(&template)
    );
    vault.create_note(&page, text).await.unwrap();
    let source = d
        .sources_path()
        .append(&VaultPath::note_path_from("wozniak-supermemo"));
    vault
        .create_note(&source, "# Wozniak on SuperMemo\n")
        .await
        .unwrap();
    let report = vault.wiki_check().await.unwrap();
    let on_page: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.path.is_like(&page) && f.rule != crate::WikiRule::Orphan)
        .collect();
    assert!(on_page.is_empty(), "{on_page:?}");
}

#[tokio::test]
async fn init_with_a_malformed_declaration_changes_nothing() {
    let (dir, vault) = empty_vault().await;
    let file = dir.path().join(".kimun").join("wiki.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let bad = "sources = \"/sources\"\nwiki = \"/wiki\"\nlog = \"/wiki/log.md\"\nschema = \"/wiki/schema.md\"\nrequired_properties = []\nbogus = 1\n";
    std::fs::write(&file, bad).unwrap();
    let err = vault
        .wiki_init(WikiInitOptions::default())
        .await
        .unwrap_err();
    assert!(matches!(err, VaultError::InvalidWikiDeclaration { .. }));
    assert_eq!(bad, std::fs::read_to_string(&file).unwrap());
    assert!(!vault.exists(&VaultPath::new("/sources")).await);
    assert!(!vault.exists(&VaultPath::new("/wiki")).await);
}

#[tokio::test]
async fn init_with_dot_relative_folders_protects_the_sources() {
    let (dir, vault) = empty_vault().await;
    vault
        .wiki_init(WikiInitOptions {
            sources: Some(VaultPath::new("./raw")),
            wiki: Some(VaultPath::new("./kb")),
        })
        .await
        .unwrap();
    let d = vault.wiki_declaration().await.unwrap().unwrap();
    assert_eq!(d.sources, "/raw");
    assert_eq!(d.wiki, "/kb");
    let source = VaultPath::new("/raw").append(&VaultPath::note_path_from("a"));
    vault.create_note(&source, "source text").await.unwrap();

    let protected = NoteVault::new(VaultConfig {
        origin: crate::EditOrigin::Automated,
        ..VaultConfig::for_test(crate::system::sys(dir.path()))
    })
    .await
    .unwrap();
    assert!(matches!(
        protected.save_note(&source, "changed").await,
        Err(VaultError::SourceProtected { .. })
    ));
    assert_eq!(vault.get_note_text(&source).await.unwrap(), "source text");

    let report = vault.wiki_check().await.unwrap();
    for f in &report.findings {
        assert!(
            !f.path.is_like(&d.log_path()) && !f.path.is_like(&d.schema_path()),
            "log or schema checked as a page: {f:?}"
        );
    }
}

#[tokio::test]
async fn init_with_a_note_path_folder_writes_nothing_and_does_not_get_stuck() {
    let (dir, vault) = empty_vault().await;
    for bad in ["a.md", "/.."] {
        let err = vault
            .wiki_init(WikiInitOptions {
                sources: Some(VaultPath::new(bad)),
                wiki: None,
            })
            .await
            .unwrap_err();
        assert!(
            matches!(err, VaultError::InvalidWikiDeclaration { .. }),
            "{bad}: {err:?}"
        );
        assert!(
            !dir.path().join(".kimun").join("wiki.toml").exists(),
            "{bad}"
        );
    }
    // A later init with good folders works.
    let report = vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    assert!(report.entries.iter().all(|e| e.created));
}

const DEFAULT_SCHEMA: &str = r####"# Wiki schema

This note tells you how this wiki works. An AI agent and a human both follow it.
Edit it to fit your needs.

## The bundle

This wiki uses the Open Knowledge Format (OKF) v0.3. Other tools can read it without Kimün.
The folder `/wiki` is the bundle. If you copy that folder, the wiki works in another tool.

- Sources are in `/wiki/sources`. They are raw notes. They are the ground truth.
- The wiki is in `/wiki`. It holds pages that you write and keep up to date.
- This schema note tells you how to do the work.

Write pages only under `/wiki`. Never change a note in `/wiki/sources` after it is saved.

In this note, a path that starts with `/` is a vault path for the Kimün tools.
Inside a wiki file, every path is relative to the file that holds it. It never starts with `/`.

## Page format

Every wiki page starts with a YAML frontmatter block between two `---` lines.
This example page is `/wiki/spaced-repetition.md`:

```
---
type: Concept
title: Spaced repetition
description: Reviewing at growing intervals beats cramming for long-term recall.
tags: [learning, memory]
generated: { by: claude-code/opus-5.5, at: 2026-12-03T10:00:00Z }
sources:
  - resource: sources/wozniak-supermemo.md
    id: wozniak-supermemo
keywords: [srs, anki]
questions: [what interval works best?]
---
```

- `type` says what kind of thing the page is about. It is free text, such as `Concept`, `Person`, `Project` or `Topic`.
- `title` is the name of the page. Without it, tools show the file name.
- `description` is one sentence that says what the page covers. The index notes and the catalogue show it. Keep it under 200 characters.
- `tags` is a list of short labels.
- `generated` says who changed the page last, and when. See "The generated stamp".
- `sources` lists the source notes that the page draws on. See "Sources and citations".
- `keywords`, `questions` and `entities` are optional. They help Kimün search find the page. Other tools ignore them.

Every page must have `type`, `description`, `sources` and `generated`.

## Naming

Use kebab-case for page names. Use lower case. Use hyphens between words.
Example: `spaced-repetition`.
Never name a page `index` or `log`. Those names belong to Kimün's files.

## The generated stamp

Each time you create or change a page, set `generated` on it:

```
generated: { by: claude-code/opus-5.5, at: 2026-12-03T10:00:00Z }
```

A page you did not write last is the user's page. Revise it in small steps.

- `by` names who made the change. An agent writes `<producer>/<version>`, such as `claude-code/opus-5.5`. A person writes `human:<id>`, such as `human:ana`.
- `at` is the time of the change in ISO 8601, with an offset such as `Z` or `+02:00`. If you do not know the exact time with its offset, write the date alone, for example `at: 2026-12-03`.

## Sources and citations

Each entry of `sources` names one source note:

```
sources:
  - resource: sources/wozniak-supermemo.md
    id: wozniak-supermemo
```

- `resource` is the path of the source note, relative to the page. From a page in a subfolder, the path starts with `../`.
- `id` is the file name of the source without its extension. If another entry of the page has that id, add `-2`, then `-3`, and so on.
- Cite the source in the text with a footnote whose label is the id, such as `[^wozniak-supermemo]`. At the end of the page, define the footnote with the name of the source.

## Links

- Link pages to each other with Markdown links and paths relative to the page, such as `[forgetting curve](forgetting-curve.md)`.
- Never use wikilinks. Other tools cannot follow them.
- Link each concept page from a parent page, so that no page is an orphan. A link from an `index.md` file or from the log does not count.

## Folders

While the wiki has no subfolders, put each page at the top of `/wiki`.
When the wiki has subfolders, put each page in the subfolder of its topic, and link it from the group page of that subfolder.
A group page has the name of its subfolder, such as `/wiki/bees/bees`.
A group page has a `description` that says what the group holds. It needs no `sources`.

## The log

The log is `/wiki/log.md`. Add one entry to it for each piece of work.

- Each day has a heading `## YYYY-MM-DD`. The newest day comes first.
- Add each entry as the first bullet under today's heading. If that heading is missing, add it above the other days.
- Each entry is one bullet that starts with `*`. It says what you did, the source, the pages you touched, and the main finding. Link the source and the pages with paths relative to the log.
- The log has no frontmatter.

```
## 2026-12-03

* Ingest of [Wozniak on SuperMemo](sources/wozniak-supermemo.md). Created [spaced repetition](spaced-repetition.md). Reviews at growing intervals beat cramming.
```

## Index notes

Kimün writes an `index.md` file in `/wiki` and in each of its subfolders that holds pages.
Each one lists the pages of its folder with their descriptions, and its subfolders.
To find pages without Kimün, start at the `index.md` file of `/wiki`.
Never create or edit an `index.md` file yourself.
Kimün rewrites the index notes after each change that its MCP tools or Ask make. Other changes leave the index notes as they were. If you change pages with the command line or another tool, run `kimun wiki index` at the end of your work, or call the `wiki_index` tool.

## Ingest

Follow these steps for each new source:

1. Save the source as a new note in `/wiki/sources`. With Kimün, `wiki clip` saves a web page, and `wiki stamp` stamps a source that you saved yourself.
2. Read the source in full.
3. Find the wiki pages that the source touches.
4. Change those pages. Create a new page when a concept has none.
5. Add the source to the `sources` of every page you touched, and cite it with a footnote.
6. Set `generated` on every page you created or changed.
7. Add an entry to the log at `/wiki/log.md`.

## Answer a question

1. Read the catalogue (`wiki catalogue`) and pick the pages that fit the question.
2. Read those pages. Follow links when you need more.
3. Search the rest of the vault when the wiki does not cover the question.
4. Read the sources when the wiki is unclear or seems wrong.
5. Say which pages you used.
6. When you find a gap, fix it in the wiki.

## Lint

Run `wiki check` for the rules that Kimün tests. Then look for these problems:

- Pages that miss a required property.
- Pages that no other page links to.
- Links that point to files that do not exist.
- Claims that the cited sources do not support.
- Pages whose `generated` time is before the `ingested_at` date of a source that they cite.
- Pages that contradict each other.

Fix what you can, and set `generated` on each page that you change. Report the rest.
"####;

#[test]
fn schema_template_for_the_default_declaration_is_unchanged() {
    assert_eq!(
        crate::wiki::schema_template(&WikiDeclaration::defaults()),
        DEFAULT_SCHEMA
    );
}

fn page_format(text: &str) -> &str {
    let start = text.find("## Page format").unwrap();
    let end = text.find("## Naming").unwrap();
    &text[start..end]
}

#[test]
fn schema_template_lists_a_custom_property_list() {
    let mut d = WikiDeclaration::defaults();
    d.required_properties = vec!["summary".to_string(), "owner".to_string()];
    let text = crate::wiki::schema_template(&d);
    let block = page_format(&text);
    assert!(block.contains("owner: <value>"), "{block}");
    assert!(
        block.contains("- `owner` is required on every page."),
        "{block}"
    );
    assert!(block.contains("summary"), "{block}");
    assert!(!block.contains("`updated`"), "{block}");
    assert!(!block.contains("updated:"), "{block}");
    // `type` is required whatever the declaration lists.
    assert!(
        block.contains("Every page must have `type`, `summary` and `owner`."),
        "{block}"
    );
}

#[test]
fn schema_template_lists_type_once_when_it_is_required() {
    let mut d = WikiDeclaration::defaults();
    d.required_properties = vec!["type".to_string()];
    let text = crate::wiki::schema_template(&d);
    let block = page_format(&text);
    assert_eq!(block.matches("- `type`").count(), 1, "{block}");
    assert!(block.contains("Every page must have `type`."), "{block}");
}

#[test]
fn schema_note_teaches_the_okf_page() {
    let text = crate::wiki::schema_template(&WikiDeclaration::defaults());
    for needle in [
        "type:",
        "description:",
        "generated:",
        "resource:",
        "## YYYY-MM-DD",
        "index.md",
    ] {
        assert!(text.contains(needle), "{needle} missing in:\n{text}");
    }
    assert!(!text.contains("[["), "a wikilink in:\n{text}");
    assert!(
        !text.contains("updated"),
        "the old updated property in:\n{text}"
    );
}

#[tokio::test]
async fn init_with_a_plain_file_where_a_folder_is_wanted_is_an_error() {
    let (dir, vault) = empty_vault().await;
    std::fs::create_dir(dir.path().join("wiki")).unwrap();
    std::fs::write(dir.path().join("wiki").join("sources"), "a plain file").unwrap();
    let result = vault.wiki_init(WikiInitOptions::default()).await;
    assert!(result.is_err(), "{result:?}");
    // wiki_init writes the declaration first, so the file stays. A second
    // run reports the same error until the file in the way is moved.
    assert!(dir.path().join(".kimun").join("wiki.toml").exists());
}

#[test]
fn the_schema_says_where_a_page_goes() {
    let text = crate::wiki::schema_template(&WikiDeclaration::defaults());
    for sentence in [
        "While the wiki has no subfolders, put each page at the top of `/wiki`.",
        "When the wiki has subfolders, put each page in the subfolder of its topic, and link it from the group page of that subfolder.",
        "A group page has the name of its subfolder, such as `/wiki/bees/bees`.",
        "1. Read the catalogue (`wiki catalogue`) and pick the pages that fit the question.",
    ] {
        assert!(text.contains(sentence), "{sentence}\n{text}");
    }
    let start = text.find("## Answer a question").unwrap();
    let section = text[start..].lines().nth(2).unwrap();
    assert_eq!(
        section,
        "1. Read the catalogue (`wiki catalogue`) and pick the pages that fit the question."
    );
}
