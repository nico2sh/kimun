//! Kimün's `[global]` and `[workspaces.*]` tables in `config.toml`.
//!
//! The registry itself is core's [`WorkspaceRegistry`]. This module only keeps
//! the file layout: the private `OnDisk` struct is what serde reads and
//! writes, so the tables look the same as before the registry moved to core.

use kimun_core::workspace::WorkspaceRegistry;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub use kimun_core::workspace::WorkspaceEntry;

/// Kimün's `[global]` and `[workspaces.*]` tables. Same layout as before:
/// (de)serialized through a private on-disk struct with `global` and
/// `workspaces`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "OnDisk", into = "OnDisk")]
pub struct WorkspaceConfig {
    /// The workspaces and the pointer to the current one.
    pub registry: WorkspaceRegistry,
    /// Whether kimün may contact GitHub to check for a newer release. User-owned
    /// (toggled in onboarding and preferences). Defaults on. All machine-managed
    /// update state lives separately in `update_state.toml`, never here.
    pub update_check: bool,
    /// Whether kimün captures the mouse for in-app use (divider drag, list
    /// scroll, click-to-focus). When off, the mouse is left to the terminal so
    /// its native selection and middle-click paste work. Mouse reporting is
    /// all-or-nothing, so there is no per-button middle ground.
    /// Read only at startup. Defaults on.
    pub mouse: bool,
}

impl WorkspaceConfig {
    /// No workspaces, both switches on.
    pub fn new_empty() -> Self {
        Self {
            registry: WorkspaceRegistry::new(),
            update_check: true,
            mouse: true,
        }
    }
}

/// The `[global]` table as written in `config.toml`.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct GlobalOnDisk {
    current_workspace: String,
    #[serde(default = "default_update_check")]
    update_check: bool,
    #[serde(default = "default_mouse")]
    mouse: bool,
}

/// The two tables as written in `config.toml`.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct OnDisk {
    global: GlobalOnDisk,
    /// Keyed by workspace name. A `BTreeMap`, so every save writes the
    /// `[workspaces.*]` sections in the same order.
    workspaces: BTreeMap<String, WorkspaceEntry>,
}

fn default_update_check() -> bool {
    true
}

fn default_mouse() -> bool {
    true
}

impl From<OnDisk> for WorkspaceConfig {
    fn from(disk: OnDisk) -> Self {
        Self {
            registry: WorkspaceRegistry::from_parts(disk.global.current_workspace, disk.workspaces),
            update_check: disk.global.update_check,
            mouse: disk.global.mouse,
        }
    }
}

impl From<WorkspaceConfig> for OnDisk {
    fn from(config: WorkspaceConfig) -> Self {
        Self {
            global: GlobalOnDisk {
                current_workspace: config.registry.current_name_raw().to_string(),
                update_check: config.update_check,
                mouse: config.mouse,
            },
            workspaces: config
                .registry
                .entries()
                .map(|(name, entry)| (name.to_string(), entry.clone()))
                .collect(),
        }
    }
}

#[cfg(test)]
mod server_key_tests {
    use crate::settings::AppSettings;

    /// A `config.toml` written while Kimün still had a companion server keeps
    /// its server keys. The app must still load it, and a save must not write
    /// those keys back.
    #[test]
    fn config_with_server_url_still_loads() {
        let text = r#"
config_version = 8
theme = "Gruvbox Dark"

[global]
current_workspace = "notes"
kimun_server_url = "http://localhost:7573"
kimun_server_token = "secret"

[workspaces.notes]
path = "/tmp/notes"
created = "2025-01-01T00:00:00Z"
"#;
        let settings: AppSettings = toml::from_str(text).expect("an old config still loads");
        assert!(settings.workspace_config.is_some(), "workspaces load");
        assert_eq!(settings.registry().current_name(), Some("notes"));

        let saved = toml::to_string(&settings).expect("the config saves");
        assert!(
            !saved.contains("kimun_server"),
            "a save must drop the server keys:\n{saved}"
        );
    }
}
