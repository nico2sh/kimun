// tui/src/cli/helpers.rs
//
// Common helper functions for CLI operations to reduce code duplication.

use crate::settings::AppSettings;
use color_eyre::eyre::Result;
use kimun_core::nfs::{PATH_SEPARATOR, VaultPath};
use kimun_core::workspace::Workspace;
use kimun_core::{EditOrigin, NoteVault, SystemPath};
use std::path::PathBuf;

/// Load settings from either a specific config file path or the default location.
pub fn load_settings(config_path: Option<PathBuf>) -> Result<AppSettings> {
    Ok(match config_path {
        Some(path) => AppSettings::load_from_file(path)?,
        None => AppSettings::load_from_disk()?,
    })
}

/// Resolve workspace configuration from settings, returning the workspace path and name.
///
/// Returns an error if no workspace is configured.
pub fn resolve_workspace_config(settings: &AppSettings) -> Result<(SystemPath, String)> {
    let path = settings.resolve_workspace_path();
    let name = settings
        .workspace_config
        .as_ref()
        .map(|wc| wc.global.current_workspace.clone())
        .unwrap_or_else(|| "default".to_string());

    match path {
        Some(p) => Ok((p, name)),
        None => Err(color_eyre::eyre::eyre!(
            "No workspace configured. Run 'kimun' to set up a workspace."
        )),
    }
}

/// Load settings and resolve workspace configuration in one operation.
///
/// This is a convenience function that combines loading settings and resolving
/// the workspace configuration, which is a common pattern in CLI commands.
pub fn load_and_resolve_workspace(
    config_path: Option<PathBuf>,
) -> Result<(AppSettings, SystemPath, String)> {
    let settings = load_settings(config_path)?;
    let (workspace_path, workspace_name) = resolve_workspace_config(&settings)?;
    Ok((settings, workspace_path, workspace_name))
}

/// Returns the configured quick_note_path for the active workspace, falling
/// back to `VaultPath::root()` when there is none.
pub fn resolve_quick_note_path(settings: &AppSettings) -> String {
    let root = kimun_core::nfs::VaultPath::root().to_string();
    if let Some(ref ws_config) = settings.workspace_config
        && let Some(entry) = ws_config.get_current_workspace()
    {
        return entry.effective_quick_note_path();
    }
    root
}

/// The current workspace, resolved, as a CLI error when there is none or its
/// entry cannot be used.
pub fn current_workspace(settings: &AppSettings) -> Result<Workspace> {
    match settings.current_workspace() {
        Some(Ok(workspace)) => Ok(workspace),
        Some(Err(e)) => Err(e.into()),
        None => Err(color_eyre::eyre::eyre!(
            "No workspace configured. Run 'kimun' to set up a workspace."
        )),
    }
}

/// Resolve a user-provided note path string into a VaultPath.
///
/// Rules:
/// - Empty or whitespace-only input → error
/// - Starts with PATH_SEPARATOR → absolute from vault root (quick_note_path ignored)
/// - Otherwise → relative, joined with quick_note_path using PATH_SEPARATOR
/// - VaultPath::note_path_from normalizes path and ensures .md extension
pub fn resolve_note_path(input: &str, quick_note_path: &str) -> Result<VaultPath> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(color_eyre::eyre::eyre!(
            "Note path cannot be empty or whitespace-only"
        ));
    }
    if trimmed.len() == 1 && trimmed.starts_with(PATH_SEPARATOR) {
        return Err(color_eyre::eyre::eyre!(
            "Note path cannot be the root separator alone"
        ));
    }
    let raw = if trimmed.starts_with(PATH_SEPARATOR) {
        trimmed.to_string()
    } else {
        let base = if quick_note_path.trim().is_empty() {
            VaultPath::root().to_string()
        } else {
            quick_note_path.trim_end_matches(PATH_SEPARATOR).to_string()
        };
        format!("{}{}{}", base, PATH_SEPARATOR, trimmed)
    };
    Ok(VaultPath::note_path_from(&raw))
}

/// Returns content from the Option, or reads from stdin if not a TTY.
/// Returns an empty string if content is None and stdin is a TTY.
/// Propagates I/O errors from stdin.
pub fn resolve_content(content: Option<String>) -> color_eyre::eyre::Result<String> {
    use std::io::IsTerminal;
    match content {
        Some(c) => Ok(c),
        None => {
            if std::io::stdin().is_terminal() {
                Ok(String::new())
            } else {
                use std::io::Read;
                let mut buf = String::new();
                std::io::stdin()
                    .read_to_string(&mut buf)
                    .map_err(|e| color_eyre::eyre::eyre!("Failed to read stdin: {}", e))?;
                Ok(buf.trim_end_matches(['\n', '\r']).to_string())
            }
        }
    }
}

/// Create and initialize a vault from workspace configuration.
///
/// This handles the common pattern of creating a NoteVault from workspace settings
/// and initializing/validating its database.
pub async fn create_and_init_vault(config_path: Option<PathBuf>) -> Result<(NoteVault, String)> {
    let (settings, _workspace_path, workspace_name) = load_and_resolve_workspace(config_path)?;

    // Backups on: every command built through this helper (search/notes/labels
    // are read-only no-ops, journal writes do get backed up) and the MCP server.
    let vault = current_workspace(&settings)?
        .open(settings.cache_dir_resolved(), EditOrigin::Automated)
        .await?;
    vault.validate_and_init().await?;

    Ok((vault, workspace_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::error::VaultError;
    use kimun_core::{WikiDeclaration, workspace::Workspace};

    /// The CLI opens its vault as automated: a vault with a wiki whose
    /// sources are protected refuses to overwrite a source.
    #[tokio::test]
    async fn cli_vault_is_automated() {
        let scratch = tempfile::TempDir::new_in(crate::test_tmp::root()).unwrap();
        let notes = scratch.path().join("notes");
        std::fs::create_dir_all(&notes).unwrap();
        let cfg = scratch.path().join("config.toml");
        std::fs::write(
            &cfg,
            format!(
                r#"
config_version = {}
cache_dir = "."
history_dir = "history"

[global]
current_workspace = "ws"

[workspaces.ws]
path = '{}'
created = "2026-01-01T00:00:00Z"
"#,
                crate::settings::config_migration::CURRENT_CONFIG_VERSION,
                notes.display()
            ),
        )
        .unwrap();

        // A person sets the wiki up and puts a source in it.
        let source = VaultPath::new("/sources/a.md");
        let settings = AppSettings::load_from_file(cfg.clone()).unwrap();
        let root = settings.resolve_workspace_path().unwrap();
        let person = Workspace::new("ws", root)
            .open(settings.cache_dir_resolved(), EditOrigin::Person)
            .await
            .unwrap();
        person.validate_and_init().await.unwrap();
        person
            .wiki_configure(WikiDeclaration::with_folders(
                &VaultPath::new("/sources"),
                &VaultPath::new("/wiki"),
            ))
            .await
            .unwrap();
        person.create_note(&source, "source text").await.unwrap();
        person.close().await;

        let (vault, name) = create_and_init_vault(Some(cfg)).await.unwrap();
        assert_eq!(name, "ws");
        let result = vault.save_note(&source, "changed").await;
        assert!(
            matches!(result, Err(VaultError::SourceProtected { .. })),
            "{result:?}"
        );
        vault.close().await;
    }
}
