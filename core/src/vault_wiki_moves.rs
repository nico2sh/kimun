//! Wiki moves on [`NoteVault`]: what a rename or move of a note, an
//! attachment or a folder changes in a wiki. It keeps the paths of
//! `.kimun/wiki.toml` and the `resource` of each source entry pointing at
//! what moved. The move itself is in `vault_entries.rs` and
//! `vault_attachments.rs`, which call this module.

use crate::error::VaultError;
use crate::nfs::wiki_declaration::{self, WIKI_DECLARATION_LABEL};
use crate::nfs::{self, VaultPath};
use crate::note::link_target::percent_decode;
use crate::note::NoteDetails;
use crate::{DeclarationChange, NoteVault, RenameOutcome, WikiDeclaration};

impl NoteVault {
    /// The wiki pages whose text holds the file name of one of `sources`,
    /// in any case, as written or after its `%XX` sequences are decoded the
    /// way a `resource` is. These are the pages that may cite one of them.
    /// It is a cheap filter before the frontmatter is parsed, so a page in
    /// the list may still cite none. A page that cannot be read is left out,
    /// and a page under `skip` is left out without being read.
    async fn pages_naming_sources(
        &self,
        d: &WikiDeclaration,
        sources: &[VaultPath],
        skip: Option<&VaultPath>,
    ) -> Result<Vec<VaultPath>, VaultError> {
        let mut names: Vec<String> = sources
            .iter()
            .map(|source| source.get_name().to_lowercase())
            .collect();
        names.sort();
        names.dedup();
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let mut pages = Vec::new();
        for page in self.wiki_pages(d).await? {
            if skip.is_some_and(|folder| folder.is_ancestor_of(&page)) {
                continue;
            }
            let Ok(text) = nfs::load_note(self.workspace_path(), &page).await else {
                continue;
            };
            let plain = text.to_lowercase();
            // Decoded line by line: one `%XX` that is not UTF-8 makes the
            // decode give the raw text, and must not hide the other lines.
            let decoded: String = text
                .lines()
                .map(|line| percent_decode(line).to_lowercase())
                .collect::<Vec<_>>()
                .join("\n");
            let names_one =
                |name: &String| plain.contains(name.as_str()) || decoded.contains(name.as_str());
            if names.iter().any(names_one) {
                pages.push(page);
            }
        }
        Ok(pages)
    }

    /// The valid declaration a rename reads once, before it moves
    /// anything. `None` when the vault has no declaration or its file does
    /// not parse or breaks a rule: such a rename goes on as before.
    pub(crate) async fn declaration_for_rename(&self) -> Option<WikiDeclaration> {
        self.wiki_declaration().await.ok().flatten()
    }

    /// Writes `moved`, the declaration a rename made, after the move on
    /// disk. A failed write is logged and gives an empty outcome: the
    /// rename has happened, and `wiki check` shows the result.
    pub(crate) async fn write_moved_declaration(
        &self,
        moved: Option<MovedDeclaration>,
    ) -> RenameOutcome {
        let Some((declaration, changes)) = moved else {
            return RenameOutcome::default();
        };
        match wiki_declaration::write_wiki_declaration(self.workspace_path(), &declaration).await {
            Ok(()) => RenameOutcome {
                declaration_changes: changes,
            },
            Err(e) => {
                log::warn!("wiki: could not update {WIKI_DECLARATION_LABEL} after a move: {e}");
                RenameOutcome::default()
            }
        }
    }

    /// The notes whose `sources` entries a move of the folder `from` to `to`
    /// may change, each as its path before and after the move. These are
    /// every note under `from`, and, when the folder can hold sources, the
    /// wiki pages outside it that name one of the moved sources (notes and
    /// attachments). Empty
    /// when the vault has no valid declaration (`declaration` is `None`).
    /// Never an error: a failed scan is logged and gives what it found, so
    /// the move goes on.
    pub(crate) async fn folder_source_candidates(
        &self,
        declaration: Option<&WikiDeclaration>,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Vec<(VaultPath, VaultPath)> {
        let Some(d) = declaration else {
            return Vec::new();
        };
        let (from, to) = (from.flatten().absolute(), to.flatten().absolute());
        // Attachments too: a page may cite a PDF or an image.
        let files = self.files_under(&from).await.unwrap_or_else(|e| {
            log::warn!("wiki: could not list the files of a moved folder: {e}");
            Vec::new()
        });
        let mut notes: Vec<(VaultPath, VaultPath)> = files
            .iter()
            .filter(|file| file.is_note())
            .filter_map(|note| note.relocated(&from, &to).map(|n| (note.clone(), n)))
            .collect();
        let sources = d.sources_path().flatten().absolute();
        let holds_sources = sources.is_at_or_below(&from) || from.is_at_or_below(&sources);
        if !holds_sources {
            return notes;
        }
        let moved: Vec<VaultPath> = files
            .into_iter()
            .filter(|file| sources.is_ancestor_of(file))
            .collect();
        // The pages under `from` are in `notes` already, so the scan
        // skips them without reading them.
        match self.pages_naming_sources(d, &moved, Some(&from)).await {
            Ok(pages) => notes.extend(pages.into_iter().map(|page| (page.clone(), page))),
            Err(e) => log::warn!("wiki: could not scan the pages that cite moved sources: {e}"),
        }
        notes
    }

    /// The notes under the folder `from`, each with its path after a move of
    /// the folder to `to`. Read before the move. A folder that cannot be
    /// listed gives an empty list, and the move goes on.
    pub(crate) async fn notes_moved_with(
        &self,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Vec<(VaultPath, VaultPath)> {
        let (from, to) = (from.flatten().absolute(), to.flatten().absolute());
        let files = self.files_under(&from).await.unwrap_or_else(|e| {
            log::warn!("wiki: could not list the notes of a moved folder: {e}");
            Vec::new()
        });
        files
            .into_iter()
            .filter(|file| file.is_note())
            .filter_map(|note| note.relocated(&from, &to).map(|n| (note, n)))
            .collect()
    }

    /// The new text of each of `notes` (paths before and after a move of
    /// the folder `from` to `to`) whose `sources` entries change, as the
    /// path before, the path after and the text. A note that cannot be
    /// read, has nothing to change, or whose frontmatter refuses the edit is
    /// left out.
    async fn folder_source_rewrites(
        &self,
        from: &VaultPath,
        to: &VaultPath,
        notes: &[(VaultPath, VaultPath)],
    ) -> Vec<(VaultPath, VaultPath, String)> {
        let (from, to) = (from.flatten().absolute(), to.flatten().absolute());
        let moved = |target: &VaultPath| target.relocated(&from, &to);
        let mut out = Vec::new();
        for (old, new) in notes {
            let Ok(text) = nfs::load_note(self.workspace_path(), old).await else {
                continue;
            };
            if let Some(updated) =
                crate::wiki_okf::retarget_sources(&nfs::to_lf(&text), old, new, moved)
            {
                out.push((old.clone(), new.clone(), updated));
            }
        }
        out
    }

    /// Takes the per-note locks of `notes` (paths before and after a move
    /// of `from` to `to`) at both paths, then reads them again under the
    /// locks and gives the new text of each whose `sources` entries change,
    /// as [`Self::folder_source_rewrites`] does. When backups are on, each
    /// one is backed up before the caller moves anything, so a failed backup
    /// aborts the move cleanly (fail-closed). The guards stay held through
    /// [`Self::save_source_rewrites`] and are released when
    /// [`Self::index_source_rewrites`] has put the notes into the note index.
    pub(crate) async fn lock_source_rewrites(
        &self,
        from: &VaultPath,
        to: &VaultPath,
        notes: &[(VaultPath, VaultPath)],
    ) -> Result<SourceRewrites, VaultError> {
        // A first pass finds the notes that change, so only those are locked.
        let changing: Vec<(VaultPath, VaultPath)> = self
            .folder_source_rewrites(from, to, notes)
            .await
            .into_iter()
            .map(|(old, new, _)| (old, new))
            .collect();
        let guards = self
            .note_locks
            .lock_notes(changing.iter().flat_map(|(old, new)| [old, new]))
            .await;
        let rewrites = self.folder_source_rewrites(from, to, &changing).await;
        if self.backup {
            for (old, _, _) in &rewrites {
                let backup = nfs::backup_note(self.workspace_path(), old).await?;
                self.log_backup(backup.as_ref());
            }
        }
        Ok(SourceRewrites { guards, rewrites })
    }

    /// Writes each rewrite of `rewrites` at its path after the move. Each
    /// write is best-effort: the move has happened, so a failure is logged.
    /// It gives the written notes, for [`Self::index_source_rewrites`], with
    /// the locks of `rewrites` still held.
    pub(crate) async fn save_source_rewrites(
        &self,
        rewrites: SourceRewrites,
    ) -> WrittenSourceRewrites {
        let SourceRewrites { guards, rewrites } = rewrites;
        let mut written = Vec::with_capacity(rewrites.len());
        for (_, new, text) in rewrites {
            match nfs::save_note(self.workspace_path(), &new, &text).await {
                Ok(saved) => written.push((new, saved)),
                Err(e) => log::warn!("wiki: could not rewrite the sources of {new}: {e}"),
            }
        }
        WrittenSourceRewrites {
            _guards: guards,
            written,
        }
    }

    /// Puts the notes [`Self::save_source_rewrites`] wrote into the note
    /// index. Each update is best-effort and a failure is logged. The locks
    /// that `written` holds are released when it returns.
    pub(crate) async fn index_source_rewrites(&self, written: WrittenSourceRewrites) {
        for (path, (entry, text)) in written.written {
            if let Err(e) = self
                .index
                .save_note(&entry, &NoteDetails::new(&path, text))
                .await
            {
                log::warn!("wiki: could not index the rewritten sources of {path}: {e}");
            }
        }
    }

    /// The wiki pages a rename of `from`, a note or an attachment, may have
    /// to rewrite, so that their `sources` entries follow it. `None` when
    /// the rename moves no source: the vault has no valid declaration
    /// (`declaration` is `None`), or `from` lies outside the sources folder.
    /// Never an error: a failed scan gives an empty list and the rename goes
    /// on.
    pub(crate) async fn source_citing_pages(
        &self,
        declaration: Option<&WikiDeclaration>,
        from: &VaultPath,
    ) -> Option<Vec<VaultPath>> {
        let declaration = declaration?;
        let from = from.flatten().absolute();
        if !declaration.sources_path().is_ancestor_of(&from) {
            return None;
        }
        match self.pages_naming_sources(declaration, &[from], None).await {
            Ok(pages) => Some(pages),
            Err(e) => {
                log::warn!("wiki: could not scan the pages that cite a renamed source: {e}");
                Some(Vec::new())
            }
        }
    }
}

/// The per-note locks of the notes a move rewrites. Each guard holds one
/// note still, at its path before or after the move.
type NoteGuards = Vec<tokio::sync::OwnedMutexGuard<()>>;

/// The rewrites [`NoteVault::lock_source_rewrites`] made ready for a move:
/// each note's path before and after the move and its new text, and the
/// locks that keep the notes still. [`NoteVault::save_source_rewrites`]
/// takes it by value and hands the locks on in [`WrittenSourceRewrites`].
pub(crate) struct SourceRewrites {
    guards: NoteGuards,
    rewrites: Vec<(VaultPath, VaultPath, String)>,
}

/// The notes [`NoteVault::save_source_rewrites`] wrote, as each path after
/// the move, its index entry and its text, with the locks of the
/// [`SourceRewrites`] they came from. The locks must outlive the index
/// update in [`NoteVault::index_source_rewrites`]. Without them, another
/// edit could land between the write and the index update, and the index
/// would then hold the text of the rewrite, not the text on disk.
pub(crate) struct WrittenSourceRewrites {
    _guards: NoteGuards,
    written: Vec<(VaultPath, (nfs::NoteEntryData, String))>,
}

/// A declaration after a move, and the keys the move changed with their
/// new paths, in the order sources, wiki, log, schema.
pub(crate) type MovedDeclaration = (WikiDeclaration, Vec<DeclarationChange>);

/// [`WikiDeclaration::after_move`] on the declaration a rename read, checked
/// with [`WikiDeclaration::validate`]. A move that would break the
/// declaration is refused before anything changes on disk.
pub(crate) fn checked_declaration_move(
    declaration: Option<&WikiDeclaration>,
    from: &VaultPath,
    to: &VaultPath,
) -> Result<Option<MovedDeclaration>, VaultError> {
    let Some(moved) = declaration.and_then(|d| d.after_move(from, to)) else {
        return Ok(None);
    };
    moved.0.validate().map_err(|detail| {
        VaultError::InvalidInput(format!(
            "This move would break {WIKI_DECLARATION_LABEL}: {detail}. Nothing was moved."
        ))
    })?;
    Ok(Some(moved))
}
