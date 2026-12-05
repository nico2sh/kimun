//! What a vault action did to the notes, as core saw it happen: the notes
//! it created, changed, moved and deleted. A frontend maps it to its own
//! messages (reload an open note, refresh a listing) instead of guessing
//! from the action's fields.

use crate::nfs::VaultPath;

/// One change a vault action made to a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteChange {
    /// The action created the note.
    Created(VaultPath),
    /// The action rewrote the text of an existing note: an edit of its
    /// properties or body, a note whose links a rename rewrote, a source a
    /// stamp wrote.
    Changed(VaultPath),
    /// The action wrote text to the note and created it when it was
    /// absent: an append, a log or journal entry, a group page.
    Written(VaultPath),
    /// The action moved the note from `from` to `to`.
    Renamed { from: VaultPath, to: VaultPath },
    /// The action deleted the note.
    Deleted(VaultPath),
}

impl NoteChange {
    /// Whether this change names `path`, at either end of a move. Case is
    /// ignored.
    fn names(&self, path: &VaultPath) -> bool {
        match self {
            NoteChange::Created(p)
            | NoteChange::Changed(p)
            | NoteChange::Written(p)
            | NoteChange::Deleted(p) => p.is_like(path),
            NoteChange::Renamed { from, to } => from.is_like(path) || to.is_like(path),
        }
    }
}

/// What one successful vault action changed, in the order it did it. An
/// action that left the vault as it was gives no change. See
/// [`NoteVault::apply_action_recorded`](crate::NoteVault::apply_action_recorded).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActionEffect {
    pub changes: Vec<NoteChange>,
}

impl ActionEffect {
    pub(crate) fn push(&mut self, change: NoteChange) {
        self.changes.push(change);
    }

    /// Whether a change already names `path`.
    pub(crate) fn names(&self, path: &VaultPath) -> bool {
        self.changes.iter().any(|c| c.names(path))
    }

    /// The first note the action wrote with [`NoteChange::Written`].
    pub fn written(&self) -> Option<&VaultPath> {
        self.changes.iter().find_map(|c| match c {
            NoteChange::Written(p) => Some(p),
            _ => None,
        })
    }
}

/// What [`NoteVault::apply_action_recorded`](crate::NoteVault::apply_action_recorded)
/// gives back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppliedAction {
    /// The paths to give [`NoteVault::wiki_refresh_index`](crate::NoteVault::wiki_refresh_index)
    /// once for a whole group of actions; empty when the action changed
    /// nothing or refreshed the index itself.
    pub touched: Vec<VaultPath>,
    /// What the action changed.
    pub effect: ActionEffect,
}
