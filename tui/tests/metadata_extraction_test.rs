//! The note metadata the CLI's JSON output reports (`JsonNoteMetadata`):
//! tags, links and headers, all read by core's `NoteMetadata`.

use kimun_notes::cli::json_output::{JsonHeader, JsonNoteMetadata};

fn extract_tags(content: &str) -> Vec<String> {
    JsonNoteMetadata::from_content(content).tags
}

fn extract_links(content: &str) -> Vec<String> {
    JsonNoteMetadata::from_content(content).links
}

fn extract_headers(content: &str) -> Vec<JsonHeader> {
    JsonNoteMetadata::from_content(content).headers
}

#[test]
fn extract_tags_from_hashtags_and_frontmatter() {
    let content = r#"---
tags: ["project", "urgent"]
tag: meeting
---
# Meeting Notes

This is #important and #todo items.
Also #project-related stuff.
"#;

    let tags = extract_tags(content);
    // `#project-related` is one tag: a single `-` between name chars is
    // part of the tag name (adr/0081).
    let mut expected = vec![
        "project",
        "urgent",
        "meeting",
        "important",
        "todo",
        "project-related",
    ];
    expected.sort();
    let mut actual = tags;
    actual.sort();

    assert_eq!(actual, expected);
}

#[test]
fn extract_tags_lowercases_frontmatter_for_parity_with_body() {
    // Frontmatter `DevOps` and body `#devops` must dedupe to one entry,
    // matching how core's labels index stores names (lowercase).
    let content = r#"---
tags: ["DevOps", "Important"]
---
body with #devops and #important
"#;
    let mut tags = extract_tags(content);
    tags.sort();
    assert_eq!(tags, vec!["devops".to_string(), "important".to_string()]);
}

#[test]
fn extract_markdown_links() {
    let content = r#"
# Notes

See [other note](other-note.md) and [external](https://example.com).
Also check [[wikilink]] and ![image](image.png).
"#;

    let links = extract_links(content);
    let expected = vec![
        "other-note.md",
        "https://example.com",
        "wikilink",
        "image.png",
    ];
    assert_eq!(links, expected);
}

#[test]
fn extract_markdown_headers() {
    let content = r#"# Main Title

## Section 1

### Subsection A

## Section 2
"#;

    let headers = extract_headers(content);
    assert_eq!(headers.len(), 4);
    assert_eq!(headers[0].text, "Main Title");
    assert_eq!(headers[0].level, 1);
    assert_eq!(headers[1].text, "Section 1");
    assert_eq!(headers[1].level, 2);
}
