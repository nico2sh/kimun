//! Retrieval settings on [`NoteVault`]: the vault's `.kimun/retrieval.toml`.

use crate::error::FSError;
use crate::nfs::retrieval_settings;
use crate::{NoteVault, RetrievalSettings};

impl NoteVault {
    /// The vault's retrieval settings. A missing file gives the defaults. A
    /// file that does not parse gives [`FSError::SerializationError`] naming
    /// the file.
    ///
    /// For a workspace that may not be open, use
    /// [`crate::read_retrieval_settings_blocking`] with its path.
    pub async fn retrieval_settings(&self) -> Result<RetrievalSettings, FSError> {
        retrieval_settings::read_retrieval_settings(self.workspace_path()).await
    }
}
