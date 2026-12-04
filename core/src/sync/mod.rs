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
use std::time::{Duration, SystemTime};

use crate::system::SystemPath;
use futures_channel::mpsc::UnboundedSender as Sender;

use log::{debug, warn};

use crate::card::format_source_hash;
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

    /// The notes in scope whose card file differs from the one indexed: a
    /// card that appeared, changed or went away, compared by the hash of the
    /// file's text. `note_hashes` holds every note in scope after the walk.
    /// A card for a wiki page is left out. When the card folder cannot be
    /// read, no card changes, so a read error never drops indexed cards.
    ///
    /// A card left with no note in scope is an orphan. Only a scan of the
    /// whole vault (the root, recursive) handles orphans, because a folder
    /// scan does not know every note and so never removes a card (decision
    /// 11). The scan first reattaches each orphan whose `source_hash` matches
    /// exactly one note that has no card, and moves the card to that note
    /// (decision 12). It removes an orphan that cannot be reattached, with
    /// its conflict copies, once the file arrived on this machine more than
    /// the grace period ago (decision 13). Each failure is logged and never
    /// fails the scan (decision 14). When the walk met `read_errors`, a note
    /// it could not read looks missing, so the scan skips orphans entirely.
    async fn card_changes(
        &self,
        path: &VaultPath,
        recursive: bool,
        read_errors: bool,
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
        let mut without_card: Vec<(&VaultPath, u64)> = Vec::new();
        for (note, hash) in note_hashes {
            // A wiki page's card is its frontmatter: a stray card file for it
            // is never indexed, so it is never a change either. Nor is it an
            // orphan, because its note exists.
            if self.index.is_wiki_page(note) {
                scanned.remove(note);
                continue;
            }
            let found = scanned.remove(note);
            if found.is_none() {
                without_card.push((note, *hash));
            }
            if found.as_ref().map(|c| c.file_hash) != stored.get(note).copied() {
                let card = found.map(|c| IndexedCard {
                    card: c.card,
                    file_hash: c.file_hash,
                });
                changes.push((note.clone(), card));
            }
        }
        if path.is_root_or_empty() && recursive {
            if read_errors {
                warn!(
                    "The vault scan could not read some folders or notes; \
                     leaving orphan cards as they are"
                );
            } else {
                self.handle_orphans(scanned, without_card, &mut changes)
                    .await;
            }
        }
        Ok(changes)
    }

    /// Reattaches or removes the orphan cards of a whole-vault scan, as
    /// [`Self::card_changes`] describes. `without_card` holds the notes in
    /// scope that have no card file and are not wiki pages.
    async fn handle_orphans(
        &self,
        orphans: HashMap<VaultPath, nfs::cards::ScannedCard>,
        without_card: Vec<(&VaultPath, u64)>,
        changes: &mut Vec<(VaultPath, Option<IndexedCard>)>,
    ) {
        // Source hash to the one note that has it. `None` marks a hash that
        // two or more notes share, which allows no reattach.
        let mut by_hash: HashMap<String, Option<VaultPath>> = HashMap::new();
        for (note, hash) in without_card {
            by_hash
                .entry(format_source_hash(hash))
                .and_modify(|n| *n = None)
                .or_insert_with(|| Some(note.clone()));
        }
        let now = SystemTime::now();
        for (orphan, scanned) in orphans {
            let target = by_hash
                .get_mut(&scanned.source_hash.to_ascii_lowercase())
                .and_then(Option::take);
            if let Some(note) = target {
                match nfs::cards::move_card(self.workspace_path, &orphan, &note).await {
                    Ok(Some(text)) => {
                        // The card file is gone from the old path. Its
                        // conflict copies would turn into the card of a new
                        // note made there, so they go too.
                        if let Err(e) =
                            nfs::cards::remove_orphan_card(self.workspace_path, &orphan).await
                        {
                            warn!("Could not remove the conflict copies of {orphan}: {e}");
                        }
                        // The note had no card file, so a change for it can
                        // only be its indexed card going away. The moved
                        // card replaces that change.
                        changes.retain(|(path, _)| path != &note);
                        changes.push((
                            note,
                            Some(IndexedCard {
                                card: scanned.card,
                                file_hash: nfs::hash_text(&text),
                            }),
                        ));
                    }
                    Ok(None) => {}
                    Err(e) => warn!("Could not move the orphan card of {orphan} to {note}: {e}"),
                }
                continue;
            }
            if nfs::cards::orphan_expired(scanned.arrived, self.orphan_grace, now) {
                if let Err(e) = nfs::cards::remove_orphan_card(self.workspace_path, &orphan).await {
                    warn!("Could not remove the orphan card of {orphan}: {e}");
                }
            }
        }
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
