//! The `vault_info` tool: the facts an agent needs before it searches or writes.
//! Today's date, the date keys the search tools accept, and whether the vault
//! is a wiki.

use kimun_core::NoteVault;
use kimun_core::error::VaultError;

/// The date keys exactly as the search tools accept them: `journal` for the
/// journal source, each property key as is, and `property:journal` for a date
/// property literally named journal.
pub(super) async fn searchable_date_keys(vault: &NoteVault) -> Result<Vec<String>, VaultError> {
    let mut keys = Vec::new();
    if vault.has_journal_dates().await? {
        keys.push("journal".to_string());
    }
    for key in vault.date_property_keys().await? {
        if key == "journal" {
            keys.push("property:journal".to_string());
        } else {
            keys.push(key);
        }
    }
    Ok(keys)
}

/// The tool's text, one fact per line.
pub(super) async fn render(vault: &NoteVault) -> Result<String, VaultError> {
    let today = chrono::Local::now().format("%Y-%m-%d");
    let keys = searchable_date_keys(vault).await?;
    let keys = if keys.is_empty() {
        "(none)".to_string()
    } else {
        keys.join(", ")
    };
    let mut out = format!("today: {today}\ndate keys: {keys}\n");
    out.push_str(&wiki_lines(vault).await);
    Ok(out)
}

/// What the vault says about its wiki, one fact per line. A declaration that
/// cannot be read gives one error line, so a broken file never hides the date
/// keys.
async fn wiki_lines(vault: &NoteVault) -> String {
    match vault.wiki_declaration().await {
        Ok(None) => "wiki: not declared".to_string(),
        Ok(Some(d)) => format!(
            "wiki: declared\nwiki sources: {}\nwiki pages: {}\nwiki log: {}\nwiki schema: {}\nwiki required properties: {}",
            d.sources_path(),
            d.wiki_path(),
            d.log_path().to_bare_string(),
            d.schema_path().to_bare_string(),
            d.required_properties.join(", ")
        ),
        Err(e) => {
            let message = e.user_message().unwrap_or_else(|| e.to_string());
            format!(
                "wiki: declaration error: {}",
                message.replace(['\r', '\n'], " ")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::commands::mcp::KimunHandler;
    use kimun_core::VaultConfig;
    use kimun_core::nfs::VaultPath;
    use rmcp::model::RawContent;
    use tempfile::TempDir;

    async fn open_vault(dir: &TempDir) -> NoteVault {
        let vault = NoteVault::new(VaultConfig::new(crate::test_support::sys(dir.path())))
            .await
            .unwrap();
        vault.validate_and_init().await.unwrap();
        vault
    }

    async fn info_text(handler: &KimunHandler) -> String {
        let result = handler.vault_info().await.unwrap();
        match &result.content[0].raw {
            RawContent::Text(t) => t.text.clone(),
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn vault_info_reports_the_date_and_the_wiki_and_no_server() {
        let dir = TempDir::new().unwrap();
        let handler = KimunHandler::new(open_vault(&dir).await);
        let text = info_text(&handler).await;
        let lines: Vec<&str> = text.lines().collect();
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        assert_eq!(lines[0], format!("today: {today}"));
        assert_eq!(lines[1], "date keys: (none)");
        assert_eq!(lines[2], "wiki: not declared");
        assert_eq!(lines.len(), 3, "{text}");
        // MCP no longer uses a server: no state line and no hint about one.
        assert!(!text.contains("semantic search"), "{text}");
        assert!(!text.contains("hint"), "{text}");
        assert!(!text.to_lowercase().contains("server"), "{text}");
    }

    #[tokio::test]
    async fn vault_info_lists_date_keys_exactly_as_searchable() {
        let dir = TempDir::new().unwrap();
        let vault = open_vault(&dir).await;
        vault
            .create_note(&VaultPath::new("/journal/2026-11-20.md"), "# day\n")
            .await
            .unwrap();
        vault
            .create_note(
                &VaultPath::new("a.md"),
                "---\ndue: 2026-11-25\njournal: 2026-11-01\n---\nx\n",
            )
            .await
            .unwrap();
        vault.validate_and_init().await.unwrap();
        let handler = KimunHandler::new(vault);
        let text = info_text(&handler).await;
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[1], "date keys: journal, due, property:journal");
        assert_eq!(lines[2], "wiki: not declared");
        assert_eq!(lines.len(), 3, "{text}");
    }

    /// The lines of the reply that tell about the wiki.
    fn wiki_lines(text: &str) -> Vec<&str> {
        text.lines().filter(|l| l.starts_with("wiki")).collect()
    }

    #[tokio::test]
    async fn vault_info_with_a_default_declaration_lists_the_wiki_facts() {
        let dir = TempDir::new().unwrap();
        let vault = open_vault(&dir).await;
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        let handler = KimunHandler::new(vault);
        let text = info_text(&handler).await;
        assert_eq!(
            wiki_lines(&text),
            [
                "wiki: declared",
                "wiki sources: /wiki/sources",
                "wiki pages: /wiki",
                "wiki log: /wiki/log",
                "wiki schema: /wiki/schema",
                "wiki required properties: type, description, sources, generated",
            ],
            "{text}"
        );
    }

    #[tokio::test]
    async fn vault_info_shows_custom_folders_as_absolute_paths() {
        let dir = TempDir::new().unwrap();
        let vault = open_vault(&dir).await;
        vault
            .wiki_init(kimun_core::WikiInitOptions {
                sources: Some(VaultPath::new("./raw")),
                wiki: Some(VaultPath::new("./notes/wiki")),
            })
            .await
            .unwrap();
        let handler = KimunHandler::new(vault);
        let text = info_text(&handler).await;
        let lines = wiki_lines(&text);
        assert!(lines.contains(&"wiki sources: /raw"), "{text}");
        assert!(lines.contains(&"wiki pages: /notes/wiki"), "{text}");
        assert!(lines.contains(&"wiki schema: /notes/wiki/schema"), "{text}");
    }

    #[tokio::test]
    async fn vault_info_with_a_broken_declaration_says_so_and_keeps_the_rest() {
        let dir = TempDir::new().unwrap();
        let vault = open_vault(&dir).await;
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        std::fs::write(
            dir.path().join(".kimun").join("wiki.toml"),
            "not_a_known_key = 1\n",
        )
        .unwrap();
        let handler = KimunHandler::new(vault);
        let text = info_text(&handler).await;
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[1], "date keys: (none)");
        let wiki = wiki_lines(&text);
        assert_eq!(wiki.len(), 1, "{text}");
        assert!(wiki[0].starts_with("wiki: declaration error: "), "{text}");
        assert!(wiki[0].len() > "wiki: declaration error: ".len(), "{text}");
    }
}
