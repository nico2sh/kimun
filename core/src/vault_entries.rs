//! Deleting, renaming, and moving vault entries on [`NoteVault`]: notes,
//! directories, and (through [`NoteVault::entry_kind`]) attachments. A move is
//! a rename across directories. The note rename itself is `NoteRename`'s, in
//! `note_rename.rs`.

use crate::error::VaultError;
use crate::nfs::{self, pinned_notes, VaultPath};
use crate::note_rename::{rename_dest_err, NoteRename};
use crate::vault_wiki_moves::checked_declaration_move;
use crate::{EntryKind, NoteVault, RenameOutcome};

impl NoteVault {
    /// Deletes the note at `path` (backing it up first when backups are
    /// enabled). The index row is removed before the file, so the index never
    /// points at a missing file.
    pub async fn delete_note(&self, path: &VaultPath) -> Result<(), VaultError> {
        let path = path.flatten();
        path.ensure_note()?;
        self.ensure_not_protected(&path).await?;
        let _guard = self.lock_note(&path).await;
        self.backup_if_enabled(&path).await?;

        // Delete in the index first so it never points at a missing file.
        self.index.delete_notes(std::slice::from_ref(&path)).await?;

        nfs::delete_note(self.workspace_path(), &path).await?;

        // Best-effort: a pin-file failure never fails a delete that already
        // succeeded on disk and in the index.
        pinned_notes::on_note_deleted(self.workspace_path(), &path).await;
        nfs::cards::on_note_deleted(self.workspace_path(), &path).await;

        Ok(())
    }

    /// Deletes the directory at `path` and its contents, removing the
    /// corresponding index rows first.
    pub async fn delete_directory(&self, path: &VaultPath) -> Result<(), VaultError> {
        let path = path.flatten();
        path.ensure_directory()?;
        self.ensure_directory_not_protected(&path).await?;

        self.index
            .delete_directories(std::slice::from_ref(&path))
            .await?;

        nfs::delete_directory(self.workspace_path(), &path).await?;

        // Best-effort: a pin-file failure never fails a delete that already
        // succeeded on disk and in the index.
        pinned_notes::on_directory_deleted(self.workspace_path(), &path).await;
        nfs::cards::on_directory_deleted(self.workspace_path(), &path).await;

        Ok(())
    }

    /// Renames the note `from` to `to`, rewriting links to it (wikilinks,
    /// Markdown links, and the note's own self-links) in every backlinking note
    /// so they keep pointing at the renamed note. A name link that also leads
    /// to another note of the same name is ambiguous and left alone; a
    /// rewritten one names `to` by the shortest suffix that names it alone
    /// (at least as many folders as written); a move keeping a unique name
    /// rewrites no name link. After a move, the note's own relative links
    /// are rewritten from its new folder. When the vault is a wiki and `from`
    /// lies in its sources folder, every wiki page that cites `from` in its
    /// `sources` list gets the entry rewritten to name `to`, in the same
    /// locks, backups and index update as the link rewrites. A page whose
    /// frontmatter refuses the edit is left alone. Fails if `to` already
    /// exists.
    /// When `from` is the log or the schema note that `.kimun/wiki.toml`
    /// declares, the declaration follows the rename. A rename that would
    /// break the declaration is refused before anything changes. See
    /// [`Self::rename_entry`], which also says what changed.
    /// The whole operation — locks, filesystem move, link rewrites, index
    /// commit — is `NoteRename`'s (`note_rename.rs`); see its docs for the stage order and
    /// failure atomicity.
    pub async fn rename_note(&self, from: &VaultPath, to: &VaultPath) -> Result<(), VaultError> {
        self.rename_note_outcome(from, to).await.map(|_| ())
    }

    /// [`Self::rename_note`], giving what it changed beyond the move.
    async fn rename_note_outcome(
        &self,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Result<RenameOutcome, VaultError> {
        self.ensure_rename_not_protected(from).await?;
        // Read once, checked before anything changes on disk.
        let declaration = self.declaration_for_rename().await;
        let moved = checked_declaration_move(declaration.as_ref(), from, to)?;
        let citing = self.source_citing_pages(declaration.as_ref(), from).await;
        let renamed = NoteRename::new(
            &self.index,
            self.workspace_path(),
            self.backup,
            &self.note_locks,
        )
        .citing_pages(citing)
        .backup_log(self.backup_log.clone())
        .rename(from, to)
        .await;
        match renamed {
            Ok(()) => {
                let after = moved.as_ref().map(|(d, _)| d.clone());
                let outcome = self.write_moved_declaration(moved).await;
                self.reindex_moved_cards(
                    declaration.as_ref(),
                    after.as_ref().or(declaration.as_ref()),
                    &[(from.clone(), to.clone())],
                )
                .await;
                Ok(outcome)
            }
            Err(e) => {
                // A step after the move on disk can fail. The note has moved
                // then, so the declaration follows it all the same.
                if moved.is_some() && self.exists(to).await && !self.exists(from).await {
                    self.write_moved_declaration(moved).await;
                }
                Err(e)
            }
        }
    }

    /// Renames the directory `from` to `to`, updating the index paths of all
    /// notes beneath it. Fails if `to` already exists. No link text is
    /// rewritten: path links into the folder, and wikilinks naming it as a
    /// folder part, break (a known gap).
    ///
    /// When the vault is a wiki, the relative `resource` of each `sources`
    /// entry keeps its target. A note under the folder gets the path from
    /// its new place. When the folder holds source notes, or lies inside the
    /// sources folder, each wiki page outside it that cites a moved source
    /// gets the source's new path. These notes are locked for the whole
    /// move and backed up before it (when backups are on), the same as the
    /// notes a note rename rewrites. A note whose frontmatter refuses the
    /// edit is left alone. A rewrite that fails after the move is logged and
    /// never fails the rename.
    ///
    /// When the folder is, or holds, a folder or note that
    /// `.kimun/wiki.toml` declares, the declaration follows the move. A move
    /// that would break the declaration is refused before anything changes.
    /// See [`Self::rename_entry`], which also says what changed.
    pub async fn rename_directory(
        &self,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Result<(), VaultError> {
        self.rename_directory_outcome(from, to).await.map(|_| ())
    }

    /// [`Self::rename_directory`], giving what it changed beyond the move.
    async fn rename_directory_outcome(
        &self,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Result<RenameOutcome, VaultError> {
        let from = from.flatten();
        let to = to.flatten();
        self.ensure_directory_not_protected(&from).await?;
        // Read once, checked before anything changes on disk.
        let declaration = self.declaration_for_rename().await;
        let moved = checked_declaration_move(declaration.as_ref(), &from, &to)?;

        // The notes whose `sources` change are locked at their old and new
        // paths for the rest of the move, and backed up before it, so a
        // failed backup aborts cleanly (fail-closed).
        let candidates = self
            .folder_source_candidates(declaration.as_ref(), &from, &to)
            .await;
        let rewrites = self.lock_source_rewrites(&from, &to, &candidates).await?;
        // Without a wiki, no note is a wiki page before or after the move.
        let moved_notes = match declaration.as_ref() {
            Some(_) => self.notes_moved_with(&from, &to).await,
            None => Vec::new(),
        };

        nfs::rename_directory(self.workspace_path(), &from, &to)
            .await
            .map_err(rename_dest_err)?;

        // Best-effort: a pin-file failure never fails a rename that already
        // succeeded on disk. Fine before the index call too — that step
        // cannot roll back the filesystem move either.
        pinned_notes::on_directory_renamed(self.workspace_path(), &from, &to).await;
        nfs::cards::on_directory_renamed(self.workspace_path(), &from, &to).await;

        // Best-effort too, and before the index call for the same reason.
        let after = moved.as_ref().map(|(d, _)| d.clone());
        let outcome = self.write_moved_declaration(moved).await;

        // Written before the index moves, so a failed index update leaves
        // the files right. Each one is best-effort: the folder has moved.
        let written = self.save_source_rewrites(rewrites).await;

        self.index.rename_directory(&from, &to).await?;

        self.index_source_rewrites(written).await;
        self.reindex_moved_cards(
            declaration.as_ref(),
            after.as_ref().or(declaration.as_ref()),
            &moved_notes,
        )
        .await;

        Ok(outcome)
    }

    /// Classifies the entry at `path` with a single filesystem stat: a
    /// directory, a note (`.md`), or an attachment (any other file). The one
    /// door callers use to pick the right rename/delete path for a vault entry.
    /// Errors with [`VaultError::FSError`] / `VaultPathNotFound` when nothing
    /// exists at `path`.
    pub async fn entry_kind(&self, path: &VaultPath) -> Result<EntryKind, VaultError> {
        let path = path.flatten();
        let meta = nfs::metadata_at(self.workspace_path(), &path).await?;
        Ok(nfs::classify(&meta, &path))
    }

    /// Deletes the entry at `path`, dispatching on its [`EntryKind`]: a note
    /// (index- and backup-aware), a directory (recursive, reindexed), or an
    /// attachment (plain file). The one door the UI uses to delete any entry
    /// without classifying it itself.
    pub async fn delete_entry(&self, path: &VaultPath) -> Result<(), VaultError> {
        match self.entry_kind(path).await? {
            EntryKind::Note => self.delete_note(path).await,
            EntryKind::Directory => self.delete_directory(path).await,
            EntryKind::Attachment => self.delete_attachment(path).await,
        }
    }

    /// Renames or moves the entry at `from` to `to`, dispatching on `from`'s
    /// [`EntryKind`]: a note (rewrites backlinks), a directory (reindexes the
    /// notes beneath it), or an attachment (plain file rename — references to it
    /// are not rewritten, except the `sources` entries of wiki pages that cite
    /// it, see [`Self::rename_attachment`]). A move is just a cross-directory
    /// rename. The one door the UI uses to rename or move any entry without
    /// classifying it itself.
    ///
    /// When the move takes a folder or note that `.kimun/wiki.toml`
    /// declares, the declaration follows it, and the [`RenameOutcome`] names
    /// each key that changed and its new path. A move that would break the
    /// declaration is refused before anything changes, with an error that
    /// names `.kimun/wiki.toml`. A vault without a valid declaration renames
    /// as before and gets an empty outcome.
    pub async fn rename_entry(
        &self,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Result<RenameOutcome, VaultError> {
        match self.entry_kind(from).await? {
            EntryKind::Note => self.rename_note_outcome(from, to).await,
            EntryKind::Directory => self.rename_directory_outcome(from, to).await,
            EntryKind::Attachment => self
                .rename_attachment(from, to)
                .await
                .map(|()| RenameOutcome::default()),
        }
    }
}
