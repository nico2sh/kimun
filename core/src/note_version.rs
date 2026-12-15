//! The version of a note's text, for the checked save.

use crate::nfs;

/// The version of a note's text: the hash of its bytes on disk.
///
/// Only core makes one: from [`crate::NoteVault::load_note_versioned`], from a
/// checked save, or from [`crate::note::NoteContentData::version`]. A caller
/// keeps it and hands it back to [`crate::NoteVault::save_note_checked`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NoteVersion(u64);

impl NoteVersion {
    /// The version of `text` as read from disk.
    pub(crate) fn of_text(text: &str) -> Self {
        Self(nfs::hash_text(text))
    }

    /// The version for a hash the index or a save already computed.
    pub(crate) fn from_hash(hash: u64) -> Self {
        Self(hash)
    }
}
