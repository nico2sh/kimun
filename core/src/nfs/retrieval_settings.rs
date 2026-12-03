//! Retrieval settings of a vault, persisted in `.kimun/retrieval.toml` so
//! every machine that syncs the vault behaves the same.
//!
//! ```toml
//! write_cards = true
//! ```
//!
//! `write_cards` decides whether the app may write card files into
//! `.kimun/cards/`. A missing file or key means `true`. Cards that already
//! exist stay in the index either way. All filesystem access lives here per
//! the project rule that fs ops belong in `nfs`.

use serde::Deserialize;

use crate::error::FSError;
use crate::system::SystemPath;

/// Name of the file, relative to the workspace root. Used in error messages.
pub(crate) const RETRIEVAL_FILE: &str = ".kimun/retrieval.toml";

/// The retrieval settings of a vault.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RetrievalSettings {
    /// Whether the app may write card files. Default `true`.
    pub write_cards: bool,
}

impl Default for RetrievalSettings {
    fn default() -> Self {
        Self { write_cards: true }
    }
}

impl RetrievalSettings {
    /// Parses the body of a retrieval settings file. Unknown keys are
    /// ignored, so a newer app's settings do not break an older one.
    pub fn from_toml(body: &str) -> Result<Self, FSError> {
        toml::from_str(body)
            .map_err(|e| FSError::SerializationError(format!("{RETRIEVAL_FILE}: {e}")))
    }
}

fn retrieval_path(workspace_path: &SystemPath) -> std::path::PathBuf {
    workspace_path
        .as_path()
        .join(".kimun")
        .join("retrieval.toml")
}

/// Reads the vault's retrieval settings. A missing file gives the defaults.
/// A file that does not parse gives [`FSError::SerializationError`] naming
/// the file.
pub async fn read_retrieval_settings(
    workspace_path: &SystemPath,
) -> Result<RetrievalSettings, FSError> {
    match tokio::fs::read_to_string(retrieval_path(workspace_path)).await {
        Ok(body) => RetrievalSettings::from_toml(&body),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(RetrievalSettings::default()),
        Err(e) => Err(FSError::ReadFileError(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_key_means_write_cards() {
        assert!(RetrievalSettings::from_toml("").unwrap().write_cards);
        assert!(
            RetrievalSettings::from_toml("future = 1")
                .unwrap()
                .write_cards
        );
    }

    #[test]
    fn write_cards_can_be_switched_off() {
        assert!(
            !RetrievalSettings::from_toml("write_cards = false")
                .unwrap()
                .write_cards
        );
    }

    #[test]
    fn parse_error_names_the_file() {
        let err = RetrievalSettings::from_toml("write_cards = 3").unwrap_err();
        assert!(
            matches!(&err, FSError::SerializationError(m) if m.contains(".kimun/retrieval.toml"))
        );
    }

    #[tokio::test]
    async fn missing_file_gives_defaults() {
        let dir = tempfile::TempDir::new().unwrap();
        let got = read_retrieval_settings(&crate::system::sys(dir.path()))
            .await
            .unwrap();
        assert!(got.write_cards);
    }
}
