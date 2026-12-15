//! The configuration a [`NoteVault`](crate::NoteVault) is built from, and the
//! default directories of its journal, inbox, and attachments.

use crate::nfs::VaultPath;
use crate::{IndexFile, SystemPath};

/// Default directory for journal entries, one note per day.
pub const DEFAULT_JOURNAL_PATH: &str = "/journal";
/// Default directory for quick-capture notes (see [`NoteVault::quick_note`](crate::NoteVault::quick_note)).
pub(crate) const DEFAULT_INBOX_PATH: &str = "/inbox";
/// Default directory for attachments (see
/// [`NoteVault::default_attachments_path`](crate::NoteVault::default_attachments_path)).
pub(crate) const DEFAULT_ASSETS_PATH: &str = "/assets";

/// Who is making the edits through a vault, which decides how careful the
/// vault is with the notes it changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditOrigin {
    /// A person edits through an interface and sees each change as it happens.
    /// Edits take no backup and nothing is protected, so the person is never
    /// bound by the vault.
    Person,
    /// A script or an agent edits without anyone watching. Destructive edits
    /// copy the previous content into a hidden in-vault backup first, and
    /// edits refuse to change an existing entry in the sources folder that
    /// `.kimun/wiki.toml` declares.
    Automated,
}

/// Configuration passed to [`NoteVault::new`](crate::NoteVault::new).
///
/// The index and the edit origin have no default: the caller names both.
#[derive(Debug, Clone)]
pub struct VaultConfig {
    /// The vault's root directory on this machine.
    pub workspace_path: SystemPath,
    /// Where the vault's index lives. Required: there is no default location.
    pub index: IndexFile,
    /// Who edits through this vault (see [`EditOrigin`]).
    pub origin: EditOrigin,
    /// The directory quick-capture notes go to. `DEFAULT_INBOX_PATH` unless
    /// set with [`with_inbox`](Self::with_inbox).
    pub inbox: VaultPath,
}

impl VaultConfig {
    /// Builds a config for the vault rooted at `workspace_path`, with its
    /// index and edit origin, and the default inbox.
    ///
    /// Takes a [`SystemPath`] rather than any `Into<PathBuf>` so a path that
    /// the OS cannot use — relative, or carrying a `.` component that Windows
    /// reads literally inside a verbatim path — cannot reach `create_dir_all`
    /// or the SQLite open. Callers holding a raw path resolve it first, and
    /// the failure lands where the path is built, not where it is opened.
    pub fn new(workspace_path: SystemPath, index: IndexFile, origin: EditOrigin) -> Self {
        Self {
            workspace_path,
            index,
            origin,
            inbox: VaultPath::new(DEFAULT_INBOX_PATH),
        }
    }

    /// Sets the directory quick-capture notes go to, instead of
    /// `DEFAULT_INBOX_PATH`.
    pub fn with_inbox(mut self, inbox: VaultPath) -> Self {
        self.inbox = inbox;
        self
    }
}

#[cfg(test)]
impl VaultConfig {
    /// A person-edited vault at `root`, with the index inside the workspace.
    pub(crate) fn for_test(root: SystemPath) -> Self {
        let index = IndexFile::legacy_in_workspace(&root);
        Self::new(root, index, EditOrigin::Person)
    }
}
