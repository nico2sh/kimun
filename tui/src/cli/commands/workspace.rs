// tui/src/cli/commands/workspace.rs
//
// Workspace management CLI commands: init, list, use, rename, remove, reindex.

use std::path::PathBuf;

use clap::Subcommand;
use color_eyre::eyre::{Result, eyre};
use kimun_core::EditOrigin;
use kimun_core::error::VaultError;

use kimun_core::system;

use kimun_core::workspace::{RegistryError, WorkspaceRegistry};

use crate::settings::{AppSettings, RegistryUpdateError};

#[derive(Subcommand, Debug)]
pub enum WorkspaceSubcommand {
    /// Initialize a new workspace
    Init {
        /// Name for the workspace (defaults to "default" for first workspace)
        #[arg(long)]
        name: Option<String>,
        /// Path to the workspace directory
        path: PathBuf,
    },
    /// List all configured workspaces
    List,
    /// Switch to a different workspace
    Use {
        /// Name of the workspace to switch to
        name: String,
    },
    /// Rename a workspace
    Rename {
        /// Current workspace name
        old_name: String,
        /// New workspace name
        new_name: String,
    },
    /// Remove a workspace from the configuration
    Remove {
        /// Name of the workspace to remove
        name: String,
    },
    /// Reindex a workspace
    Reindex {
        /// Workspace name (defaults to current workspace)
        #[arg(long)]
        name: Option<String>,
    },
}

pub async fn run(subcommand: WorkspaceSubcommand, settings: &mut AppSettings) -> Result<()> {
    match subcommand {
        WorkspaceSubcommand::Init { name, path } => run_init(settings, name, path).await,
        WorkspaceSubcommand::List => run_list(settings),
        WorkspaceSubcommand::Use { name } => run_use(settings, name),
        WorkspaceSubcommand::Rename { old_name, new_name } => {
            run_rename(settings, old_name, new_name)
        }
        WorkspaceSubcommand::Remove { name } => run_remove(settings, name),
        WorkspaceSubcommand::Reindex { name } => run_reindex(settings, name).await,
    }
}

async fn run_init(settings: &mut AppSettings, name: Option<String>, path: PathBuf) -> Result<()> {
    let workspace_name = match name {
        Some(n) => WorkspaceRegistry::normalize_name(&n).map_err(name_error)?,
        None => {
            if settings.registry().is_empty() {
                "default".to_string()
            } else {
                return Err(eyre!(
                    "A workspace name is required when other workspaces already exist. \
                     Use: kimun workspace init --name <name> <path>"
                ));
            }
        }
    };

    // Checked before the folder is created, with the copy just loaded. The
    // registry checks again when the entry is written.
    if let Some(existing) = settings.registry().get(&workspace_name) {
        return Err(duplicate_on_init(&workspace_name, Some(&existing.path)));
    }

    // Validate/create the target path
    let created = !path.exists();
    let canonical_path = system::create_dir(&path).map_err(|e| {
        eyre!(
            "Failed to create workspace directory {}: {}",
            path.display(),
            e
        )
    })?;
    if created {
        println!("Created directory: {}", path.display());
    }

    // The entry goes in BEFORE the index is named. The registry mints the key
    // the files are called after, so asking for the index first would create
    // it under the workspace's *name* and then look for it under the key: a
    // database written once and never found again.
    let folder = canonical_path.clone().into_path_buf();
    settings
        .update_registry(|r| r.add(&workspace_name, folder))
        .map_err(|e| match e {
            RegistryUpdateError::Registry(RegistryError::Duplicate { name }) => {
                duplicate_on_init(&name, None)
            }
            RegistryUpdateError::Registry(e) => name_error(e),
            e => eyre!("{}", e),
        })?;

    println!("Initializing workspace database...");
    let hint = registered_hint(&workspace_name);
    let workspace = settings
        .registry()
        .get(&workspace_name)
        .ok_or_else(|| eyre!("Workspace '{}' not found.", workspace_name))?
        .workspace(&workspace_name)
        .map_err(|e| eyre!("Failed to create vault at {}: {}{hint}", canonical_path, e))?;
    let vault = workspace
        .open(settings.cache_dir_resolved(), EditOrigin::Person)
        .await
        .map_err(|e| eyre!("Failed to create vault at {}: {}{hint}", canonical_path, e))?;
    let init_result = vault.validate_and_init().await;
    // This vault existed only to create the database; release its handle on the
    // cache file rather than leaving that to pool drop, which merely schedules
    // the close. A later `workspace remove` in the same process (the TUI, or a
    // test driving several commands) has to delete that file, and Windows will
    // not delete a file that is still open. Closed before the `?` too: a failed
    // init leaves the cache file on disk, so bailing out with it still open is
    // the same locked file with nobody left holding a handle to close it.
    vault.close().await;
    init_result.map_err(|e| eyre!("Failed to initialize vault database: {}{hint}", e))?;

    println!(
        "Workspace '{}' initialized at {}",
        workspace_name, canonical_path
    );

    if settings.registry().current_name() == Some(workspace_name.as_str()) {
        println!("Set as current workspace.");
    }

    Ok(())
}

/// What `init` adds to an error that comes after the entry is written. The
/// workspace stays registered, so a second `init` is refused as a duplicate.
fn registered_hint(name: &str) -> String {
    format!(
        "\nThe workspace '{name}' is registered. Fix the folder, then run \
         `kimun workspace reindex --name {name}` to build its index."
    )
}

/// The message for a name the registry refused as a name: the filename rule's
/// own text, as before the registry moved to core.
fn name_error(e: RegistryError) -> color_eyre::eyre::Report {
    match e {
        RegistryError::InvalidName { error, .. } => eyre!("{}", error),
        e => eyre!("{}", e),
    }
}

/// The message for `init` with a name already in use.
fn duplicate_on_init(name: &str, existing: Option<&std::path::Path>) -> color_eyre::eyre::Report {
    match existing {
        Some(path) => eyre!(
            "Workspace '{}' already exists at {}. \
             Use a different name or remove the existing workspace first.",
            name,
            path.display()
        ),
        None => eyre!(
            "Workspace '{}' already exists. \
             Use a different name or remove the existing workspace first.",
            name
        ),
    }
}

fn run_list(settings: &AppSettings) -> Result<()> {
    let registry = settings.registry();
    if registry.is_empty() {
        println!("No workspaces configured. Run 'kimun workspace init <path>' to create one.");
        return Ok(());
    }
    println!("Configured workspaces:");
    for (name, entry) in registry.entries() {
        let marker = if registry.current_name_raw() == name {
            "* "
        } else {
            "  "
        };
        println!("{}{}  ({})", marker, name, entry.path.display());
    }
    Ok(())
}

/// The message for `use` with a name that has no workspace.
fn not_found_on_use(settings: &AppSettings, name: &str) -> color_eyre::eyre::Report {
    let available: Vec<&str> = settings.registry().entries().map(|(n, _)| n).collect();
    eyre!(
        "Workspace '{}' not found. Available workspaces: {}",
        name,
        available.join(", ")
    )
}

fn run_use(settings: &mut AppSettings, name: String) -> Result<()> {
    if settings.workspace_config.is_none() {
        return Err(eyre!("No workspaces configured."));
    }

    let entry = settings
        .registry()
        .get(&name)
        .ok_or_else(|| not_found_on_use(settings, &name))?;

    // Validate workspace path still exists
    if !entry.effective_path().exists() {
        return Err(eyre!(
            "Workspace '{}' path no longer exists: {}. \
             Update the path or remove this workspace.",
            name,
            entry.effective_path().display()
        ));
    }

    settings
        .update_registry(|r| r.switch(&name))
        .map_err(|e| match e {
            RegistryUpdateError::Registry(RegistryError::NotFound { .. }) => {
                not_found_on_use(settings, &name)
            }
            e => eyre!("{}", e),
        })?;

    println!("Switched to workspace '{}'.", name);
    Ok(())
}

fn run_rename(settings: &mut AppSettings, old_name: String, new_name: String) -> Result<()> {
    let new_name = WorkspaceRegistry::normalize_name(&new_name).map_err(name_error)?;

    if settings.workspace_config.is_none() {
        return Err(eyre!("No workspaces configured."));
    }
    let not_found = |old: &str| eyre!("Workspace '{}' not found.", old);
    let duplicate = |new: &str| {
        eyre!(
            "Workspace '{}' already exists. Choose a different name.",
            new
        )
    };
    if !settings.registry().contains(&old_name) {
        return Err(not_found(&old_name));
    }
    if settings.registry().contains(&new_name) {
        return Err(duplicate(&new_name));
    }

    // Nothing on disk moves. The index and history keep the name they were
    // created under, which the registry pins into the entry (see
    // `WorkspaceEntry::file_key`). Renaming used to move an open SQLite
    // database, and Windows will not move a file any handle still holds, so
    // this is the one rename that cannot fail halfway.
    settings
        .update_registry(|r| r.rename(&old_name, &new_name))
        .map_err(|e| match e {
            RegistryUpdateError::Registry(RegistryError::NotFound { name }) => not_found(&name),
            RegistryUpdateError::Registry(RegistryError::Duplicate { name }) => duplicate(&name),
            RegistryUpdateError::Registry(e) => name_error(e),
            e => eyre!("{}", e),
        })?;

    println!("Workspace '{}' renamed to '{}'.", old_name, new_name);
    Ok(())
}

fn run_remove(settings: &mut AppSettings, name: String) -> Result<()> {
    if settings.workspace_config.is_none() {
        return Err(eyre!("No workspaces configured."));
    }
    let not_found = |name: &str| eyre!("Workspace '{}' not found.", name);
    let is_current = |name: &str| {
        eyre!(
            "Cannot remove the current workspace '{}'. \
             Switch to a different workspace first with: kimun workspace use <name>",
            name
        )
    };
    if !settings.registry().contains(&name) {
        return Err(not_found(&name));
    }
    if settings.registry().current_name_raw() == name {
        return Err(is_current(&name));
    }

    let entry = settings
        .update_registry(|r| r.remove(&name))
        .map_err(|e| match e {
            RegistryUpdateError::Registry(RegistryError::NotFound { name }) => not_found(&name),
            RegistryUpdateError::Registry(RegistryError::IsCurrent { name }) => is_current(&name),
            e => eyre!("{}", e),
        })?;

    // Only once the entry is gone from the file. The file names come from the
    // removed entry's `file_key`.
    let (index, history) = settings.artifacts_of(&name, &entry);
    let leftovers = crate::settings::delete_artifacts(&index, &history);

    println!("Workspace '{}' removed.", name);
    if let Some(report) = leftover_report(&leftovers) {
        // stderr, not stdout: the removal did happen, and a script reading
        // stdout should not have to parse this out of the success line.
        eprintln!("{report}");
    }
    Ok(())
}

/// What to tell the user about files that would not delete, or `None` when
/// everything went.
fn leftover_report(leftovers: &[String]) -> Option<String> {
    (!leftovers.is_empty()).then(|| {
        format!(
            "\nWarning: these files could not be deleted and are safe to \
             delete by hand:\n{}",
            leftovers.join("\n")
        )
    })
}

async fn run_reindex(settings: &AppSettings, name: Option<String>) -> Result<()> {
    if settings.workspace_config.is_none() {
        return Err(eyre!("No workspaces configured."));
    }

    let workspace_name = match name {
        Some(n) => n,
        None => settings.registry().current_name_raw().to_string(),
    };

    if workspace_name.is_empty() {
        return Err(eyre!("No current workspace set. Specify a workspace name."));
    }

    let entry = settings
        .registry()
        .get(&workspace_name)
        .ok_or_else(|| eyre!("Workspace '{}' not found.", workspace_name))?;

    if !entry.effective_path().exists() {
        return Err(eyre!(
            "Workspace '{}' path no longer exists: {}",
            workspace_name,
            entry.effective_path().display()
        ));
    }

    println!("Reindexing workspace '{}'...", workspace_name);

    let workspace = entry
        .workspace(&workspace_name)
        .map_err(|e| eyre!("Workspace '{}' has an unusable path: {}", workspace_name, e))?;
    let vault = workspace
        .open(settings.cache_dir_resolved(), EditOrigin::Person)
        .await
        .map_err(|e| eyre!("Failed to open vault at {}: {}", workspace.root(), e))?;

    let index_result = vault.recreate_index().await;
    // Reindexing is done with the vault; close it (on the error paths too)
    // instead of letting the process hold the cache file open, which blocks a
    // later rename or remove of that workspace on Windows.
    vault.close().await;

    let report = match index_result {
        Ok(r) => r,
        Err(VaultError::CaseConflict { conflicts }) => {
            eprintln!(
                "Error: vault '{}' has case-sensitivity conflicts:",
                workspace_name
            );
            for c in &conflicts {
                eprintln!("  {}", c);
            }
            eprintln!(
                "\nResolve the conflicts on disk, then run `kimun workspace use {}` to re-select the vault.",
                workspace_name
            );
            return Err(eyre!(
                "Vault '{}' has case-sensitivity conflicts",
                workspace_name
            ));
        }
        Err(e) => {
            return Err(eyre!(
                "Failed to reindex workspace '{}': {}",
                workspace_name,
                e
            ));
        }
    };

    let _ = report; // IndexReport only contains timing info
    println!("Reindex complete for workspace '{}'.", workspace_name);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::history::HistoryFile;
    use kimun_core::IndexFile;
    use kimun_core::system::SystemPath;

    fn sys(path: &std::path::Path) -> SystemPath {
        SystemPath::try_absolute(path).unwrap()
    }

    /// The whole point of returning the leftovers: a delete that fails has to
    /// reach the user. It only ever went to `tracing::warn!` before, which in a
    /// CLI with no subscriber attached is the same as silence — and the command
    /// printed success over an index it had not deleted.
    #[test]
    fn a_file_that_will_not_delete_is_reported() {
        let dir = tempfile::TempDir::new().unwrap();
        let index = IndexFile::in_dir(&sys(dir.path()), "stuck");
        let history = HistoryFile::in_dir(&sys(dir.path()), "stuck");
        // A non-empty directory where the index file should be: `remove_file`
        // cannot delete it. A stand-in for the Windows lock, which cannot be
        // provoked on demand — the reporting is what is under test.
        std::fs::create_dir(index.path().as_path()).unwrap();
        std::fs::write(index.path().as_path().join("occupied"), b"x").unwrap();

        let leftovers = crate::settings::delete_artifacts(&index, &history);

        assert_eq!(leftovers.len(), 1, "got {leftovers:?}");
        assert!(leftovers[0].contains("stuck.kimuncache"), "{leftovers:?}");
        let report = leftover_report(&leftovers).expect("a leftover must be reported");
        assert!(report.contains("could not be deleted"), "{report}");
        assert!(report.contains("stuck.kimuncache"), "{report}");
    }

    /// The ordinary case stays quiet: nothing left behind, nothing printed.
    #[test]
    fn a_clean_delete_reports_nothing() {
        let dir = tempfile::TempDir::new().unwrap();
        let index = IndexFile::in_dir(&sys(dir.path()), "gone");
        let history = HistoryFile::in_dir(&sys(dir.path()), "gone");
        std::fs::write(index.path().as_path(), b"index").unwrap();
        std::fs::write(history.path().as_path(), b"a.md\n").unwrap();

        let leftovers = crate::settings::delete_artifacts(&index, &history);

        assert!(leftovers.is_empty(), "got {leftovers:?}");
        assert!(leftover_report(&leftovers).is_none());
        assert!(!index.exists());
    }
}
