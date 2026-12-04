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
use crate::system::{self, SystemPath};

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
pub(crate) async fn read_retrieval_settings(
    workspace_path: &SystemPath,
) -> Result<RetrievalSettings, FSError> {
    match tokio::fs::read_to_string(retrieval_path(workspace_path)).await {
        Ok(body) => RetrievalSettings::from_toml(&body),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(RetrievalSettings::default()),
        Err(e) => Err(FSError::ReadFileError(e)),
    }
}

fn read_body_blocking(workspace_path: &SystemPath) -> Result<Option<String>, FSError> {
    match std::fs::read_to_string(retrieval_path(workspace_path)) {
        Ok(body) => Ok(Some(body)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(FSError::ReadFileError(e)),
    }
}

/// Blocking reader that takes a workspace path, for callers without an open
/// vault or that are not async. Preferences edits a workspace that may not be
/// open, so it uses this and not `NoteVault::retrieval_settings`. A missing
/// file gives the defaults. A file that does not parse gives
/// [`FSError::SerializationError`] naming the file.
pub fn read_retrieval_settings_blocking(
    workspace_path: &SystemPath,
) -> Result<RetrievalSettings, FSError> {
    match read_body_blocking(workspace_path)? {
        Some(body) => RetrievalSettings::from_toml(&body),
        None => Ok(RetrievalSettings::default()),
    }
}

/// Sets `write_cards` in the vault's retrieval settings and leaves every
/// other key and comment as they are. Creates `.kimun/` and the file when
/// they are missing. The write is an atomic replace.
///
/// It takes a workspace path, for callers without an open vault. Preferences
/// edits a workspace that may not be open.
///
/// If the existing file does not parse, returns the error and writes
/// nothing. This function always writes. The rule "write only when the value
/// changes" belongs to the caller, so a vault that never touches the switch
/// never gets a new file.
pub fn write_write_cards(workspace_path: &SystemPath, on: bool) -> Result<(), FSError> {
    let mut doc = match read_body_blocking(workspace_path)? {
        Some(body) => {
            // Reject a wrong type such as `write_cards = 3`, not only bad syntax.
            RetrievalSettings::from_toml(&body)?;
            body.parse::<toml_edit::DocumentMut>()
                .map_err(|e| FSError::SerializationError(format!("{RETRIEVAL_FILE}: {e}")))?
        }
        None => toml_edit::DocumentMut::new(),
    };
    doc["write_cards"] = toml_edit::value(on);
    system::replace_atomically(&retrieval_path(workspace_path), doc.to_string().as_bytes())?;
    Ok(())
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

    fn ws() -> (tempfile::TempDir, SystemPath) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = crate::system::sys(dir.path());
        (dir, path)
    }

    #[test]
    fn blocking_read_of_missing_file_gives_defaults() {
        let (_dir, path) = ws();
        assert!(read_retrieval_settings_blocking(&path).unwrap().write_cards);
    }

    #[test]
    fn write_creates_file_and_directory() {
        let (_dir, path) = ws();
        write_write_cards(&path, false).unwrap();
        assert!(!read_retrieval_settings_blocking(&path).unwrap().write_cards);
        write_write_cards(&path, true).unwrap();
        assert!(read_retrieval_settings_blocking(&path).unwrap().write_cards);
    }

    #[test]
    fn write_keeps_comments_and_other_keys() {
        let (_dir, path) = ws();
        let file = retrieval_path(&path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "# note\nfuture = 1\nwrite_cards = true\n").unwrap();
        write_write_cards(&path, false).unwrap();
        let body = std::fs::read_to_string(&file).unwrap();
        assert!(body.contains("# note"));
        assert!(body.contains("future = 1"));
        assert!(body.contains("write_cards = false"));
        assert!(!read_retrieval_settings_blocking(&path).unwrap().write_cards);
    }

    #[test]
    fn write_refuses_a_file_that_does_not_parse() {
        let (_dir, path) = ws();
        let file = retrieval_path(&path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "write_cards = 3\n").unwrap();
        let err = write_write_cards(&path, false).unwrap_err();
        assert!(matches!(err, FSError::SerializationError(_)));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "write_cards = 3\n");
    }
}
