//! The record of one confirmed Ask group and the **Group undo** that reverses
//! it (`design/adr/0073`, decision 3). [`NoteVault::apply_action_recorded`]
//! fills an [`UndoRecord`] while the group runs: the backup of each note the
//! group changed, the notes it created, and the hash of each note right after
//! the group wrote it. [`NoteVault::undo`] restores the changed notes,
//! removes the created ones, and skips any note whose text no longer matches
//! its hash: the user edited it after the group ran.
//!
//! [`NoteVault::save_undo_record`] can keep the last record in
//! `.kimun/last-group.json`, under the 30-day rule of the backups it points
//! at. No app writes or reads that file yet: it holds host paths, and undo
//! after a restart is an open decision (`design/adr/0073`, amendment of
//! 2026-12-05).

use serde::{Deserialize, Serialize};

use crate::error::VaultError;
use crate::nfs::{self, BackupRef, VaultPath};
use crate::system::SystemPath;
use crate::NoteDetails;
use crate::NoteVault;

/// What one confirmed group did, enough to reverse it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UndoRecord {
    /// The backup of each existing note the group changed, the oldest
    /// backup only (the text before the group), one per note.
    pub changed: Vec<BackupRef>,
    /// The notes the group created.
    pub created: Vec<VaultPath>,
    /// The hash of each recorded note right after the group wrote it. A note
    /// with no entry did not exist after the group (a rename moved it away).
    pub hashes: Vec<(VaultPath, String)>,
    /// Some action of the group could not be recorded (a stamp of the
    /// sources, a regroup). Undo leaves what it did in place.
    pub partial: bool,
    /// Each note the group moved, so undo reverses the move as one: it puts
    /// the old note back only when it can remove the new one.
    pub renames: Vec<RenamedNote>,
}

/// One move a group made, for [`UndoRecord::renames`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenamedNote {
    /// Where the note was before the group.
    pub from: VaultPath,
    /// Where the note is after the group.
    pub to: VaultPath,
    /// The other notes whose links the move rewrote.
    pub rewritten: Vec<VaultPath>,
}

impl UndoRecord {
    /// Whether the record holds no note to restore or remove.
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.created.is_empty()
    }

    /// Whether the record already holds `path`, as changed or created.
    fn knows(&self, path: &VaultPath) -> bool {
        self.created.iter().any(|p| p.is_like(path))
            || self.changed.iter().any(|b| b.note.is_like(path))
    }

    /// The hash recorded for `path`.
    fn hash_of(&self, path: &VaultPath) -> Option<&str> {
        self.hashes
            .iter()
            .find(|(p, _)| p.is_like(path))
            .map(|(_, h)| h.as_str())
    }

    /// Adds the move of `from` to `to`, which rewrote the links of
    /// `rewritten`. A move of a note the group already moved extends that
    /// move, so undo puts the note back where it was before the group.
    pub(crate) fn note_rename(
        &mut self,
        from: &VaultPath,
        to: &VaultPath,
        rewritten: Vec<VaultPath>,
    ) {
        if let Some(earlier) = self.renames.iter_mut().find(|r| r.to.is_like(from)) {
            earlier.to = to.clone();
            for note in rewritten {
                if !earlier.rewritten.iter().any(|p| p.is_like(&note)) {
                    earlier.rewritten.push(note);
                }
            }
            return;
        }
        self.renames.push(RenamedNote {
            from: from.clone(),
            to: to.clone(),
            rewritten,
        });
    }

    /// Sets the hash of `path`, or removes it when `hash` is `None`.
    fn set_hash(&mut self, path: &VaultPath, hash: Option<String>) {
        self.hashes.retain(|(p, _)| !p.is_like(path));
        if let Some(hash) = hash {
            self.hashes.push((path.clone(), hash));
        }
    }
}

/// What [`NoteVault::undo`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UndoReport {
    /// The notes put back to their text before the group.
    pub restored: Vec<VaultPath>,
    /// The notes the group created, now removed.
    pub removed: Vec<VaultPath>,
    /// The notes left alone, each with the reason in plain words.
    pub skipped: Vec<(VaultPath, String)>,
    /// The group held an action that undo cannot reverse.
    pub partial: bool,
    /// Each move undo reversed, as the path it removed and the path it put
    /// back. Both paths are also in `removed` and `restored`.
    pub renamed: Vec<(VaultPath, VaultPath)>,
}

/// The hash a record keeps of a note's text.
fn text_hash(text: &str) -> String {
    format!("{:016x}", nfs::hash_text(text))
}

/// The stored form of the record, with the day it was saved.
#[derive(Serialize, Deserialize)]
struct StoredRecord {
    saved_on: String,
    partial: bool,
    changed: Vec<StoredBackup>,
    created: Vec<VaultPath>,
    hashes: Vec<(VaultPath, String)>,
    #[serde(default)]
    renames: Vec<RenamedNote>,
}

#[derive(Serialize, Deserialize)]
struct StoredBackup {
    note: VaultPath,
    file: std::path::PathBuf,
}

impl NoteVault {
    /// The hash of the text of `path` now, `None` when there is no such note.
    /// A read error other than a missing note is the error.
    async fn current_hash(&self, path: &VaultPath) -> Result<Option<String>, VaultError> {
        match self.get_note_text(path).await {
            Ok(text) => Ok(Some(text_hash(&text))),
            Err(e) if e.is_not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Adds one action's effect to `rec`: each target that did not exist
    /// before (`existed`) and exists now is created, unless the record knows
    /// it already; each backup the action wrote is a changed note, unless the
    /// record knows the note (its first backup, or its creation, wins). Then
    /// the hash of every note the action touched is brought up to date.
    pub(crate) async fn record_step(
        &self,
        rec: &mut UndoRecord,
        targets: &[VaultPath],
        existed: &[bool],
        backups: Vec<BackupRef>,
    ) {
        let mut touched: Vec<VaultPath> = Vec::new();
        for (path, existed) in targets.iter().zip(existed) {
            if !existed && self.exists(path).await && !rec.knows(path) {
                rec.created.push(path.clone());
            }
            touched.push(path.clone());
        }
        for backup in backups {
            touched.push(backup.note.clone());
            if !rec.knows(&backup.note) {
                rec.changed.push(backup);
            }
        }
        touched.retain(|p| rec.knows(p));
        for path in &touched {
            let hash = match self.current_hash(path).await {
                Ok(hash) => hash,
                Err(e) => {
                    log::warn!("Could not read {path} to record it for undo: {e}");
                    None
                }
            };
            rec.set_hash(path, hash);
        }
    }

    /// Records `path` as a note the group created outside a vault action (a
    /// saved source), with the hash of its text now.
    pub async fn record_created_note(&self, rec: &mut UndoRecord, path: &VaultPath) {
        self.record_step(rec, std::slice::from_ref(path), &[false], Vec::new())
            .await;
    }

    /// Why `path` must be left alone: its text now does not match the hash
    /// the record holds. `None` when it matches.
    async fn changed_since(&self, rec: &UndoRecord, path: &VaultPath) -> Option<String> {
        let current = match self.current_hash(path).await {
            Ok(current) => current,
            Err(e) => return Some(format!("It could not be read: {e}")),
        };
        match (rec.hash_of(path), current.as_deref()) {
            (expected, current) if expected == current => None,
            (Some(_), None) => Some("It was deleted after the group ran.".to_string()),
            (None, Some(_)) => {
                Some("A note was made at this path after the group ran.".to_string())
            }
            _ => Some("It was edited after the group ran.".to_string()),
        }
    }

    /// Indexes the note at `path` from its text on disk.
    async fn index_from_disk(&self, path: &VaultPath) -> Result<(), VaultError> {
        let entry = nfs::entry_data_at(self.workspace_path(), path).await?;
        let text = self.get_note_text(path).await?;
        self.index
            .save_note(&entry, &NoteDetails::new(path, text))
            .await?;
        Ok(())
    }

    /// Puts `backup` back under the note lock, after the hash check. The
    /// text there now is backed up first, so the undo can be undone by hand.
    async fn restore_one(&self, rec: &UndoRecord, backup: &BackupRef) -> Result<(), String> {
        let path = &backup.note;
        let _guard = self.lock_note(path).await;
        if let Some(reason) = self.changed_since(rec, path).await {
            return Err(reason);
        }
        nfs::restore_backup_saving_current(self.workspace_path(), backup)
            .await
            .map_err(|e| format!("It could not be restored from its backup: {e}"))?;
        if let Err(e) = self.index_from_disk(path).await {
            log::warn!("Could not index {path} after an undo: {e}");
        }
        Ok(())
    }

    /// Removes the created note `path` after the hash check. `Ok(false)` when
    /// it is already gone and the record expected that.
    async fn remove_one(&self, rec: &UndoRecord, path: &VaultPath) -> Result<bool, String> {
        if let Some(reason) = self.changed_since(rec, path).await {
            return Err(reason);
        }
        if !self.exists(path).await {
            return Ok(false);
        }
        // Backed up like any delete, and allowed in the sources folder: the
        // group put it there.
        let mut writer = self.clone();
        writer.backup = true;
        writer.protect_sources = false;
        writer.backup_log = None;
        writer
            .delete_note(path)
            .await
            .map_err(|e| format!("It could not be removed: {e}"))?;
        Ok(true)
    }

    /// Reverses the group behind `rec` (CONTEXT.md: **Group undo**). Each
    /// changed note gets its text from before the group back, and each
    /// created note is removed, unless its text no longer matches the hash
    /// the record took right after the group: the user edited it since. That
    /// note is listed in `skipped` with the reason, and the rest is undone
    /// all the same. A backup file the 30-day purge removed skips its note
    /// too. Each restored or removed note is indexed again, and the wiki
    /// index is refreshed once at the end, like a group run.
    pub async fn undo(&self, rec: &UndoRecord) -> Result<UndoReport, VaultError> {
        let mut report = UndoReport {
            partial: rec.partial,
            ..UndoReport::default()
        };
        // A move is undone as one: when the note at its new path must stay
        // (edited or gone since), or a note now holds its old path, the old
        // note is not put back and the new one is not removed. The notes
        // whose links it rewrote keep pointing at the new path.
        let mut kept_moves: Vec<&RenamedNote> = Vec::new();
        for rename in &rec.renames {
            let (from, to) = (&rename.from, &rename.to);
            let (to_reason, from_reason) = match self.changed_since(rec, to).await {
                Some(reason) => (
                    format!("{reason} So its move from {from} is not undone."),
                    format!("It was moved to {to}, which stays."),
                ),
                None => match self.changed_since(rec, from).await {
                    Some(reason) => (
                        format!("A note was made at {from}, where it was before the move, so the move is not undone."),
                        format!("{reason} So {to} is not moved back here."),
                    ),
                    None => continue,
                },
            };
            kept_moves.push(rename);
            report.skipped.push((to.clone(), to_reason));
            report.skipped.push((from.clone(), from_reason));
            for note in &rename.rewritten {
                if rec.changed.iter().any(|b| b.note.is_like(note)) {
                    report.skipped.push((
                        note.clone(),
                        format!("Its links point to {to}, which stays."),
                    ));
                }
            }
        }
        let kept = |path: &VaultPath| {
            kept_moves.iter().any(|r| {
                r.from.is_like(path)
                    || r.to.is_like(path)
                    || r.rewritten.iter().any(|p| p.is_like(path))
            })
        };
        for backup in rec.changed.iter().filter(|b| !kept(&b.note)) {
            match self.restore_one(rec, backup).await {
                Ok(()) => report.restored.push(backup.note.clone()),
                Err(reason) => report.skipped.push((backup.note.clone(), reason)),
            }
        }
        for path in rec.created.iter().filter(|p| !kept(p)) {
            match self.remove_one(rec, path).await {
                Ok(true) => report.removed.push(path.clone()),
                Ok(false) => {}
                Err(reason) => report.skipped.push((path.clone(), reason)),
            }
        }
        for rename in &rec.renames {
            let removed = report.removed.iter().find(|p| p.is_like(&rename.to));
            let restored = report.restored.iter().find(|p| p.is_like(&rename.from));
            if let (Some(removed), Some(restored)) = (removed, restored) {
                report.renamed.push((removed.clone(), restored.clone()));
            }
        }
        let touched: Vec<VaultPath> = report
            .restored
            .iter()
            .chain(&report.removed)
            .cloned()
            .collect();
        if !touched.is_empty() {
            if let Err(e) = self.automated().wiki_refresh_index(&touched).await {
                log::warn!("Could not refresh the wiki index after an undo: {e}");
            }
        }
        Ok(report)
    }

    /// Keeps `rec` as the record of the last confirmed group, in place of
    /// the one before.
    pub async fn save_undo_record(&self, rec: &UndoRecord) -> Result<(), VaultError> {
        self.save_undo_record_on(rec, chrono::Utc::now().date_naive())
            .await
    }

    /// [`Self::save_undo_record`] with `day` as the day it was saved.
    pub(crate) async fn save_undo_record_on(
        &self,
        rec: &UndoRecord,
        day: chrono::NaiveDate,
    ) -> Result<(), VaultError> {
        let stored = StoredRecord {
            saved_on: crate::dates::format_iso_date(day),
            partial: rec.partial,
            changed: rec
                .changed
                .iter()
                .map(|b| StoredBackup {
                    note: b.note.clone(),
                    file: b.file.as_path().to_path_buf(),
                })
                .collect(),
            created: rec.created.clone(),
            hashes: rec.hashes.clone(),
            renames: rec.renames.clone(),
        };
        let body = serde_json::to_string_pretty(&stored)
            .map_err(|e| crate::error::FSError::SerializationError(e.to_string()))?;
        nfs::write_group_record(self.workspace_path(), body).await?;
        Ok(())
    }

    /// The record of the last confirmed group. `None` when there is none, or
    /// when it is older than the backups it points at (30 days), and then
    /// the stale file is removed. A file that does not parse counts as none.
    ///
    /// No app calls this yet, and no app writes the record either: an Ask
    /// thread does not survive a restart and so has no card to undo from.
    /// A restart entry point is a deferred decision.
    pub async fn load_undo_record(&self) -> Result<Option<UndoRecord>, VaultError> {
        let Some(body) = nfs::read_group_record(self.workspace_path()).await? else {
            return Ok(None);
        };
        let stored: StoredRecord = match serde_json::from_str(&body) {
            Ok(stored) => stored,
            Err(e) => {
                log::warn!("The record of the last Ask group does not parse: {e}");
                return Ok(None);
            }
        };
        let cutoff =
            chrono::Utc::now().date_naive() - chrono::Duration::days(nfs::BACKUP_RETENTION_DAYS);
        let fresh = crate::dates::parse_iso_date(&stored.saved_on).is_some_and(|d| d >= cutoff);
        if !fresh {
            self.clear_undo_record().await?;
            return Ok(None);
        }
        let mut changed = Vec::with_capacity(stored.changed.len());
        for b in stored.changed {
            // A file that is not absolute was not written by this code.
            if let Ok(file) = SystemPath::try_absolute(&b.file) {
                changed.push(BackupRef { note: b.note, file });
            }
        }
        Ok(Some(UndoRecord {
            changed,
            created: stored.created,
            hashes: stored.hashes,
            partial: stored.partial,
            renames: stored.renames,
        }))
    }

    /// Forgets the stored record of the last group.
    pub async fn clear_undo_record(&self) -> Result<(), VaultError> {
        nfs::remove_group_record(self.workspace_path()).await?;
        Ok(())
    }
}
