//! VaultSync — brings the NoteIndex in step with the vault on disk.
//!
//! One call ([`VaultSync::run`]) owns the whole pipeline: read the cached
//! entries from the index, walk the subtree in parallel, diff against the
//! cache under a validation mode, and apply the resulting [`IndexDiff`] —
//! optionally streaming discovered entries to the caller as they are found.
//! The parallel walker, its thread-state plumbing, and the async/blocking
//! bridge are implementation details and never cross this interface.

mod visitor;

use std::collections::HashMap;

use crate::system::SystemPath;
use futures_channel::mpsc::UnboundedSender as Sender;

use log::{debug, warn};

use crate::error::VaultError;
use crate::index::{IndexedCard, NoteIndex};
use crate::nfs::{self, VaultPath};
use crate::{NotesValidation, SearchResult};

use visitor::NoteListVisitorBuilder;

/// The sync pipeline over one vault: a [`NoteIndex`] plus the workspace root
/// it mirrors. Cheap to construct per call.
pub(crate) struct VaultSync<'a> {
    index: &'a NoteIndex,
    workspace_path: &'a SystemPath,
}

impl<'a> VaultSync<'a> {
    pub(crate) fn new(index: &'a NoteIndex, workspace_path: &'a SystemPath) -> Self {
        Self {
            index,
            workspace_path,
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
        let mut diff = builder.into_diff();
        for deleted in &diff.to_delete {
            note_hashes.remove(deleted);
        }
        for (entry, text) in diff.to_add.iter().chain(diff.to_modify.iter()) {
            note_hashes.insert(entry.path.canonical(), nfs::hash_text(text));
        }
        diff.cards = self.card_changes(path, recursive, &note_hashes).await?;
        self.index.apply(diff).await?;
        Ok(())
    }

    /// The notes in scope whose card file differs from the one indexed: a
    /// card that appeared, changed or went away, compared by the hash of the
    /// file's text. `note_hashes` holds every note in scope after the walk.
    /// A card for no note in scope, or for a wiki page, is left out. When the
    /// card folder cannot be read, no card changes, so a read error never
    /// drops indexed cards.
    async fn card_changes(
        &self,
        path: &VaultPath,
        recursive: bool,
        note_hashes: &HashMap<VaultPath, u64>,
    ) -> Result<Vec<(VaultPath, Option<IndexedCard>)>, VaultError> {
        let mut scanned =
            match nfs::cards::scan_cards(self.workspace_path, path, recursive, note_hashes).await {
                Ok(scanned) => scanned,
                Err(e) => {
                    warn!("Could not read the cards under {path}: {e}; keeping indexed cards");
                    return Ok(Vec::new());
                }
            };
        let stored = self.index.card_hashes(path, recursive).await?;
        let mut changes = Vec::new();
        for note in note_hashes.keys() {
            // A wiki page's card is its frontmatter: a stray card file for it
            // is never indexed, so it is never a change either.
            if self.index.is_wiki_page(note) {
                continue;
            }
            let found = scanned.remove(note);
            if found.as_ref().map(|c| c.file_hash) != stored.get(note).copied() {
                let card = found.map(|c| IndexedCard {
                    card: c.card,
                    file_hash: c.file_hash,
                });
                changes.push((note.clone(), card));
            }
        }
        Ok(changes)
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
