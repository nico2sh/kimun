//! Machine-managed state about the terminal app (`terminal_app_state.toml`).
//! Holds the pair of versions for which the desktop app does not warn about a
//! terminal app mismatch. Only the desktop app writes this file.
//!
//! The pair does not live in `update_state.toml` on purpose: the terminal app
//! rewrites that file after each update check, and an older terminal app drops
//! the fields that it does not know. An older terminal app is the exact case the
//! warning is for, so the dismissal would disappear.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

const STATE_FILE: &str = "terminal_app_state.toml";

const STATE_HEADER: &str = "\
# Kimün terminal app state — auto-generated, do not edit.
# Holds the pair of versions for which the desktop app does not warn about a
# terminal app mismatch. Your settings live in config.toml, not here.
";

/// A desktop app version and a terminal app version, as the user saw them
/// when they chose not to be warned again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionPair {
    pub desktop: String,
    pub terminal: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TerminalAppState {
    /// The one dismissed pair. A new dismissal replaces it, because any version
    /// change means an older pair can never match again.
    #[serde(default)]
    pub dismissed_pair: Option<VersionPair>,
}

impl TerminalAppState {
    /// Load from `config_dir`, returning the default (empty) state if the file
    /// is absent or unreadable — a missing or corrupt file must never be fatal.
    pub fn load(config_dir: &Path) -> Self {
        std::fs::read_to_string(config_dir.join(STATE_FILE))
            .ok()
            .and_then(|raw| toml::from_str(&raw).ok())
            .unwrap_or_default()
    }

    /// Persist to `config_dir`, prefixed with the do-not-edit header.
    pub fn save(&self, config_dir: &Path) -> io::Result<()> {
        let body = toml::to_string(self).map_err(io::Error::other)?;
        kimun_core::system::replace_atomically(
            &config_dir.join(STATE_FILE),
            format!("{STATE_HEADER}{body}").as_bytes(),
        )
        .map_err(|e| io::Error::other(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(desktop: &str, terminal: &str) -> VersionPair {
        VersionPair {
            desktop: desktop.into(),
            terminal: terminal.into(),
        }
    }

    #[test]
    fn a_missing_file_loads_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            TerminalAppState::load(dir.path()),
            TerminalAppState::default()
        );
    }

    #[test]
    fn a_corrupt_file_loads_empty_and_save_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(STATE_FILE), "not = [toml").unwrap();
        assert_eq!(
            TerminalAppState::load(dir.path()),
            TerminalAppState::default()
        );

        let state = TerminalAppState {
            dismissed_pair: Some(pair("0.26.0", "0.24.8")),
        };
        state.save(dir.path()).unwrap();
        assert_eq!(TerminalAppState::load(dir.path()), state);
    }

    #[test]
    fn a_saved_pair_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let state = TerminalAppState {
            dismissed_pair: Some(pair("0.26.0", "0.24.8")),
        };
        state.save(dir.path()).unwrap();
        assert_eq!(TerminalAppState::load(dir.path()), state);
        let raw = std::fs::read_to_string(dir.path().join(STATE_FILE)).unwrap();
        assert!(raw.starts_with("# Kimün terminal app state"), "{raw}");
    }

    #[test]
    fn a_new_dismissal_replaces_the_old_pair() {
        let dir = tempfile::tempdir().unwrap();
        let first = TerminalAppState {
            dismissed_pair: Some(pair("0.26.0", "0.24.8")),
        };
        first.save(dir.path()).unwrap();
        let second = TerminalAppState {
            dismissed_pair: Some(pair("0.26.0", "0.27.0")),
        };
        second.save(dir.path()).unwrap();
        assert_eq!(
            TerminalAppState::load(dir.path()).dismissed_pair,
            Some(pair("0.26.0", "0.27.0"))
        );
    }
}
