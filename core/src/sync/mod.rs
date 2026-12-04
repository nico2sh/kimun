//! VaultSync — brings the NoteIndex in step with the vault on disk.
//!
//! One call ([`VaultSync::run`]) owns the whole pipeline: read the cached
//! entries from the index, walk the subtree in parallel, diff against the
//! cache under a validation mode, and apply the resulting [`IndexDiff`] —
//! optionally streaming discovered entries to the caller as they are found.
//! The parallel walker, its thread-state plumbing, and the async/blocking
//! bridge are implementation details and never cross this interface.

mod cards;
mod visitor;

use std::collections::HashMap;
use std::time::Duration;

use crate::system::SystemPath;
use futures_channel::mpsc::UnboundedSender as Sender;

use log::debug;

use crate::error::VaultError;
use crate::index::NoteIndex;
use crate::nfs::{self, VaultPath};
use crate::{NotesValidation, SearchResult};

use visitor::NoteListVisitorBuilder;

/// The sync pipeline over one vault: a [`NoteIndex`] plus the workspace root
/// it mirrors. Cheap to construct per call.
pub(crate) struct VaultSync<'a> {
    index: &'a NoteIndex,
    workspace_path: &'a SystemPath,
    /// How long an orphan card that cannot be reattached stays.
    orphan_grace: Duration,
}

impl<'a> VaultSync<'a> {
    pub(crate) fn new(index: &'a NoteIndex, workspace_path: &'a SystemPath) -> Self {
        Self {
            index,
            workspace_path,
            orphan_grace: nfs::cards::ORPHAN_GRACE,
        }
    }

    /// Sets the grace period of orphan cards. Only tests call it, because a
    /// test cannot set a file's creation time.
    #[cfg(test)]
    pub(crate) fn with_orphan_grace(self, grace: Duration) -> Self {
        Self {
            orphan_grace: grace,
            ..self
        }
    }

    /// Syncs the subtree at `path` into the index: cached entries are read,
    /// the filesystem is walked in parallel, every note is validated against
    /// the cache under `validation`, and the resulting [`IndexDiff`] is
    /// applied atomically. When `sender` is given, every discovered entry
    /// (note, directory, attachment) is streamed to it as the walk finds it.
    ///
    /// [`IndexDiff`]: crate::index::IndexDiff
    pub(crate) async fn run(
        &self,
        path: &VaultPath,
        recursive: bool,
        validation: NotesValidation,
        sender: Option<Sender<SearchResult>>,
    ) -> Result<(), VaultError> {
        debug!("Syncing subtree at {}", path);
        let cached_notes = self.index.get_notes(path, recursive).await?;
        let mut note_hashes: HashMap<VaultPath, u64> = cached_notes
            .iter()
            .map(|(entry, content)| (entry.path.canonical(), content.hash))
            .collect();
        let builder =
            NoteListVisitorBuilder::new(self.workspace_path, validation, cached_notes, sender);
        let walker = nfs::get_file_walker(self.workspace_path, path, recursive);
        let builder = run_walker_blocking(walker, builder).await?;
        let read_errors = builder.had_read_errors();
        let mut diff = builder.into_diff();
        for deleted in &diff.to_delete {
            note_hashes.remove(deleted);
        }
        for (entry, text) in diff.to_add.iter().chain(diff.to_modify.iter()) {
            note_hashes.insert(entry.path.canonical(), nfs::hash_text(text));
        }
        diff.cards = self
            .card_changes(path, recursive, read_errors, &note_hashes)
            .await?;
        self.index.apply(diff).await?;
        Ok(())
    }
}

/// Runs the synchronous parallel walker on a blocking thread so the async
/// runtime is not stalled while the vault subtree is enumerated.
async fn run_walker_blocking(
    walker: ignore::WalkParallel,
    builder: NoteListVisitorBuilder,
) -> Result<NoteListVisitorBuilder, VaultError> {
    tokio::task::spawn_blocking(move || {
        let mut builder = builder;
        walker.visit(&mut builder);
        builder
    })
    .await
    .map_err(|e| VaultError::TaskJoin(format!("vault walker: {}", e)))
}
