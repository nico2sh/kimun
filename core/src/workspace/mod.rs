//! A Workspace: one named folder of notes, as `config.toml` records it, and
//! the step that opens it as a [`NoteVault`].
//!
//! [`WorkspaceEntry`] is the stored form. [`Workspace`] is the resolved form,
//! with an absolute root, and knows where its Index file lives. An app reads
//! entries from its config, calls [`WorkspaceEntry::resolve_against`] with the
//! config file's folder, then [`WorkspaceEntry::workspace`], and then
//! [`Workspace::open`]. It does not build a [`VaultConfig`] itself. Skip the
//! resolve step and a relative path from `config.toml` is refused as not
//! absolute.

mod registry;

pub use registry::{RegistryError, WorkspaceRegistry};

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{FSError, VaultError};
use crate::nfs::VaultPath;
use crate::system::SystemPath;
use crate::{EditOrigin, IndexFile, NoteVault, VaultConfig, DEFAULT_INBOX_PATH};

/// One Workspace as stored in `config.toml`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceEntry {
    /// The folder, as the user wrote it: relative, `~/...` or absolute.
    pub path: PathBuf,
    /// When the Workspace was added. A hand-written entry without it reads
    /// as the Unix epoch.
    #[serde(default = "unknown_created")]
    pub created: DateTime<Utc>,
    /// Folder for quick notes, as written. `None` means the vault root.
    #[serde(default)]
    pub quick_note_path: Option<String>,
    /// Inbox folder, as written. `None` means the default inbox.
    #[serde(default)]
    pub inbox_path: Option<String>,
    /// What this workspace's index and history files are named after.
    ///
    /// A short opaque key, twelve hex characters, minted at creation, for
    /// anything a current kimün made, deliberately *not* the workspace's name:
    /// a name is a label the user owns and can change, and letting it reach a
    /// filename is what forced a rename to move an open SQLite database, which
    /// Windows refuses while any handle is on it.
    ///
    /// `None` means "my name", and exists only for configs written before this
    /// field did. Those workspaces keep resolving to `work.kimuncache` exactly
    /// as they always have, so upgrading costs no migration and no reindex; a
    /// rename pins the name in before it can change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_key: Option<String>,
    /// Absolute resolved path for runtime use. Not serialized: `path` is
    /// written to disk as the user configured it (relative, ~/..., or absolute).
    #[serde(skip)]
    pub resolved_path: Option<PathBuf>,
}

impl WorkspaceEntry {
    /// What this workspace's files are named after: [`Self::file_key`] once
    /// pinned, otherwise the name it is filed under.
    pub fn file_key_or(&self, name: &str) -> String {
        self.file_key.clone().unwrap_or_else(|| name.to_string())
    }

    /// The folder as an app uses it: the resolved absolute path when
    /// [`Self::resolve_against`] set one, otherwise the path as written.
    pub fn effective_path(&self) -> &PathBuf {
        self.resolved_path.as_ref().unwrap_or(&self.path)
    }

    /// The quick-note folder as written, or the vault root when none is set.
    pub fn effective_quick_note_path(&self) -> String {
        self.quick_note_path
            .clone()
            .unwrap_or_else(|| VaultPath::root().to_string())
    }

    /// The inbox folder as written, or the default inbox when none is set.
    pub fn effective_inbox_path(&self) -> String {
        self.inbox_path
            .clone()
            .unwrap_or_else(|| DEFAULT_INBOX_PATH.to_string())
    }

    /// Resolves `path` (`~` and relative forms) against `base`, typically the
    /// config file's folder. [`Self::resolved_path`] is set only when the
    /// result differs from `path`; `path` itself stays as written.
    pub fn resolve_against(&mut self, base: &SystemPath) {
        let resolved = SystemPath::resolve(&self.path, base).into_path_buf();
        if resolved != self.path {
            self.resolved_path = Some(resolved);
        }
    }

    /// The resolved [`Workspace`] this entry describes, filed under `name`.
    ///
    /// The name is the index file key when the entry has no `file_key`. It
    /// must pass [`crate::nfs::filename::validate_filename`], because
    /// [`IndexFile::in_dir`] joins the key and does not sanitize it.
    ///
    /// Fails when the effective path is not absolute, which means
    /// [`Self::resolve_against`] was not called for a relative entry.
    pub fn workspace(&self, name: &str) -> Result<Workspace, VaultError> {
        let path = self.effective_path();
        let root = SystemPath::try_absolute(path).map_err(|_| {
            VaultError::FSError(FSError::InvalidPath {
                path: path.to_string_lossy().into_owned(),
                message: "workspace path is not absolute".to_string(),
            })
        })?;
        Ok(Workspace {
            name: name.to_string(),
            root,
            inbox: VaultPath::new(self.effective_inbox_path()),
            quick_note: VaultPath::new(self.effective_quick_note_path()),
            file_key: self.file_key_or(name),
        })
    }
}

/// A Workspace with an absolute root: what an app opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    name: String,
    root: SystemPath,
    inbox: VaultPath,
    quick_note: VaultPath,
    file_key: String,
}

impl Workspace {
    /// A Workspace with no entry: default inbox, quick-note folder at the
    /// root, and the name as its file key.
    ///
    /// The name must pass [`crate::nfs::filename::validate_filename`], because
    /// [`IndexFile::in_dir`] joins the key and does not sanitize it.
    pub fn new(name: &str, root: SystemPath) -> Self {
        Self {
            name: name.to_string(),
            root,
            inbox: VaultPath::new(DEFAULT_INBOX_PATH),
            quick_note: VaultPath::root(),
            file_key: name.to_string(),
        }
    }

    /// The name the Workspace is filed under.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The vault's folder on disk.
    pub fn root(&self) -> &SystemPath {
        &self.root
    }

    /// The inbox folder inside the vault.
    pub fn inbox(&self) -> &VaultPath {
        &self.inbox
    }

    /// The folder inside the vault that quick notes go to.
    pub fn quick_note(&self) -> &VaultPath {
        &self.quick_note
    }

    /// Where this Workspace's Index file lives, inside `cache_dir`.
    pub fn index_file(&self, cache_dir: &SystemPath) -> IndexFile {
        IndexFile::in_dir(cache_dir, &self.file_key)
    }

    /// Opens the vault with its Index file in `cache_dir`. Call
    /// [`NoteVault::validate_and_init`] on the result before use.
    pub async fn open(
        &self,
        cache_dir: &SystemPath,
        origin: EditOrigin,
    ) -> Result<NoteVault, VaultError> {
        let config = VaultConfig::new(self.root.clone(), self.index_file(cache_dir), origin)
            .with_inbox(self.inbox.clone());
        NoteVault::new(config).await
    }
}

/// The `created` of an entry that does not record one: the Unix epoch.
fn unknown_created() -> DateTime<Utc> {
    DateTime::UNIX_EPOCH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_without_created_reads_as_the_unix_epoch() {
        let entry: WorkspaceEntry = toml::from_str("path = \"~/Documents/Notes\"\n").unwrap();
        assert_eq!(entry.path, PathBuf::from("~/Documents/Notes"));
        assert_eq!(entry.created, DateTime::UNIX_EPOCH);
    }
}
