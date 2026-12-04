//! Card rules of a sync: which cards changed, and what happens to orphans.

use std::collections::HashMap;
use std::time::SystemTime;

use log::warn;

use crate::card::format_source_hash;
use crate::error::VaultError;
use crate::index::IndexedCard;
use crate::nfs::{self, VaultPath};

use super::VaultSync;

impl VaultSync<'_> {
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
    pub(super) async fn card_changes(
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
            // The same match as `source_hash_matches`, as a map lookup.
            let target = by_hash
                .get_mut(&scanned.source_hash.trim().to_ascii_lowercase())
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
