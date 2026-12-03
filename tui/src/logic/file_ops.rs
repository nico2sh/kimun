//! File operations on vault entries, toolkit-free: the target paths the
//! rename / move dialogs build, the availability check they show while the
//! user types, and the core calls behind delete / rename / move / create /
//! quick note / journal, each mapped to the [`FileOp`] (or path) the frontend
//! reports. The TUI dialogs and the GUI's file-op dialogs both call these, so
//! the two cannot drift.
//!
//! Every mutation goes through `NoteVault` (core); nothing here touches the
//! filesystem. Paths are built with core's `VaultPath` helpers, never by
//! joining strings.
//!
//! The target builders are `rename_target` and `move_target`: they validate
//! first and return a user-facing reason when the input cannot name a sibling
//! (rename) or the destination is the entry itself or inside it (move). Both
//! frontends use them. The unvalidated `*_candidate` builders under them are
//! private.

use kimun_core::error::{FSError, VaultError};
use kimun_core::nfs::VaultPath;
use kimun_core::{NoteVault, RenameOutcome};

use crate::logic::list::{ListRow, fuzzy_rank};
use crate::logic::message::{AppTx, AppTxExt, FileOp};

/// Tracks the current state of an async name / destination availability
/// check, as the rename and move dialogs show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationState {
    /// No check has been triggered yet (initial state).
    Idle,
    /// A check is in progress.
    Pending,
    /// The name / destination is available (does not already exist).
    Available,
    /// The name / destination is already taken.
    Taken,
}

/// The result of [`availability`]: whether an entry can be created at a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// Nothing exists there.
    Free,
    /// An entry already exists there.
    Taken,
    /// The path names the vault root (or nothing): no entry can go there.
    Invalid,
}

impl Availability {
    /// `true` only for [`Availability::Free`].
    pub fn is_free(self) -> bool {
        self == Availability::Free
    }
}

impl From<Availability> for ValidationState {
    /// `Free` → `Available`; `Taken` and `Invalid` → `Taken` (the dialogs
    /// have no third state: either the confirm key works or it does not).
    fn from(a: Availability) -> Self {
        if a.is_free() {
            ValidationState::Available
        } else {
            ValidationState::Taken
        }
    }
}

/// `name` as the last component of an entry like `from`: a note keeps (or
/// gains) the note extension, a directory or attachment takes it as is.
fn entry_name_like(from: &VaultPath, name: &str) -> VaultPath {
    if from.is_note() {
        VaultPath::note_path_from(name)
    } else {
        VaultPath::new(name)
    }
}

/// The path `from` would have after renaming it to `input` in its own
/// directory. No validation; [`rename_target`] adds it.
fn rename_candidate(from: &VaultPath, input: &str) -> VaultPath {
    let parent = from.get_parent_path().0;
    parent.append(&entry_name_like(from, input))
}

/// The path `from` would have after renaming it to `input`, refused when `input` does not name exactly one entry
/// in `from`'s directory (empty, `.`/`..`, or a path with several components).
pub fn rename_target(from: &VaultPath, input: &str) -> Result<VaultPath, String> {
    if input.trim().is_empty() {
        return Err("Name cannot be empty".to_string());
    }
    let parent = from.get_parent_path().0;
    let candidate = rename_candidate(from, input);
    // Flattening drops `.` / `..` components: a plain name survives it intact.
    let flat = candidate.flatten();
    let one_plain_name = flat.is_like(&candidate)
        && flat.get_slices().len() == parent.get_slices().len() + 1
        && parent.is_ancestor_of(&flat);
    if !one_plain_name {
        return Err("Enter a name, not a path".to_string());
    }
    Ok(candidate)
}

/// The path `from` would have after moving it into `dest_dir` (same name).
/// No validation; [`move_target`] adds it.
fn move_candidate(from: &VaultPath, dest_dir: &VaultPath) -> VaultPath {
    let filename = from.get_parent_path().1;
    dest_dir.append(&entry_name_like(from, &filename))
}

/// The path `from` would have after moving it into `dest_dir`, refused when `dest_dir` is `from` itself or lies inside
/// it (a directory cannot move into itself).
pub fn move_target(from: &VaultPath, dest_dir: &VaultPath) -> Result<VaultPath, String> {
    if dest_dir.is_like(from) || from.is_ancestor_of(dest_dir) {
        return Err("Cannot move a directory into itself".to_string());
    }
    Ok(move_candidate(from, dest_dir))
}

/// Where `path` lives after `from` was renamed or moved to `to`: `to` itself
/// when `path` is `from`, the same place under `to` when `from` is a
/// directory holding `path`, `None` when the operation did not touch it.
/// Slice-based (core's `is_ancestor_of` / `get_relative_to` / `append`), so
/// case and absolute / relative spellings do not matter.
pub fn relocated(path: &VaultPath, from: &VaultPath, to: &VaultPath) -> Option<VaultPath> {
    if path.is_like(from) {
        return Some(to.clone());
    }
    if !from.is_ancestor_of(path) {
        return None;
    }
    // `from` is a proper prefix of `path`: what is left is plain components.
    let rest = path.get_relative_to(from);
    Some(to.append(&rest))
}

/// Whether `path` is `base` itself or lies below it (`base` a folder
/// holding it): what a rename, move or delete of `base` touches. Compared
/// by components (core's `is_like` / `is_ancestor_of`), so case and
/// absolute / relative spellings do not matter.
pub fn path_at_or_below(path: &VaultPath, base: &VaultPath) -> bool {
    path.is_like(base) || base.is_ancestor_of(path)
}

/// What a file operation does to the path a view is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShownPathEffect {
    /// The operation did not touch the shown path.
    Unchanged,
    /// The shown path moved: show it at this new place.
    Retarget(VaultPath),
    /// The shown path is gone: close the view.
    Close,
}

/// What `op` does to the path `shown`: a rename or move of it (or of a
/// folder holding it) retargets it, a delete of it (or of a folder holding
/// it) closes it, anything else leaves it alone.
pub fn effect_on(shown: &VaultPath, op: &FileOp) -> ShownPathEffect {
    match op {
        FileOp::Renamed { from, to } | FileOp::Moved { from, to } => {
            relocated(shown, from, to).map_or(ShownPathEffect::Unchanged, ShownPathEffect::Retarget)
        }
        FileOp::Deleted(gone) if path_at_or_below(shown, gone) => ShownPathEffect::Close,
        _ => ShownPathEffect::Unchanged,
    }
}

/// Whether an entry could be created at `candidate` — the check the rename
/// and move dialogs run as the input / selection changes.
pub async fn availability(vault: &NoteVault, candidate: &VaultPath) -> Availability {
    if candidate.is_root_or_empty() {
        return Availability::Invalid;
    }
    if vault.exists(candidate).await {
        Availability::Taken
    } else {
        Availability::Free
    }
}

/// Delete the note, directory or attachment at `path` (core classifies it).
pub async fn delete(vault: &NoteVault, path: &VaultPath) -> Result<FileOp, String> {
    vault
        .delete_entry(path)
        .await
        .map(|()| FileOp::Deleted(path.clone()))
        .map_err(|e| e.to_string())
}

/// What a rename or a move reports: the [`FileOp`], and the notice to flash
/// when the move changed `.kimun/wiki.toml` ([`declaration_notice`]).
pub type MoveReport = (FileOp, Option<String>);

/// The notice a frontend flashes when a rename or a move changed the wiki
/// declaration: one clause per changed key, in core's order (sources, wiki,
/// log, schema). `None` when the declaration did not change.
pub fn declaration_notice(outcome: &RenameOutcome) -> Option<String> {
    if !outcome.declaration_changed() {
        return None;
    }
    let clauses: Vec<String> = outcome
        .declaration_changes
        .iter()
        .map(|change| format!("{} is now {}", change.key, change.path))
        .collect();
    Some(format!(
        "Updated .kimun/wiki.toml to follow the move: {}.",
        clauses.join(", ")
    ))
}

/// Rename `from` to `to` (core classifies the entry and rewrites links for
/// notes). The notice is set when the declaration followed the rename.
pub async fn rename(
    vault: &NoteVault,
    from: &VaultPath,
    to: &VaultPath,
) -> Result<MoveReport, String> {
    vault
        .rename_entry(from, to)
        .await
        .map(|outcome| {
            let op = FileOp::Renamed {
                from: from.clone(),
                to: to.clone(),
            };
            (op, declaration_notice(&outcome))
        })
        .map_err(|e| e.to_string())
}

/// Move `from` to `to` — a cross-directory rename, reported as
/// [`FileOp::Moved`]. The notice is set when the declaration followed the
/// move.
pub async fn move_entry(
    vault: &NoteVault,
    from: &VaultPath,
    to: &VaultPath,
) -> Result<MoveReport, String> {
    vault
        .rename_entry(from, to)
        .await
        .map(|outcome| {
            let op = FileOp::Moved {
                from: from.clone(),
                to: to.clone(),
            };
            (op, declaration_notice(&outcome))
        })
        .map_err(|e| e.to_string())
}

/// The note a create / journal resolved to, and whether it was made just now
/// (`false`: it already existed and was loaded instead).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteOutcome {
    pub path: VaultPath,
    pub created: bool,
}

impl NoteOutcome {
    /// Report it: [`FileOp::Created`] when fresh, then open it.
    pub fn announce_and_open(self, tx: &AppTx) {
        tx.announce_and_open(self.path, self.created);
    }
}

/// The create-note dialog's confirm. With `content` (pre-filled text, e.g. a
/// saved Ask answer) the note always lands in a fresh file — a taken `path`
/// gets a conflict suffix, never a silent drop into the existing note. With
/// no content an existing note at `path` is loaded instead of created.
pub async fn create_note(
    vault: &NoteVault,
    path: &VaultPath,
    content: Option<String>,
) -> Result<NoteOutcome, String> {
    let result = match content {
        Some(text) => vault
            .create_note_avoiding_conflicts(path, text)
            .await
            .map(|path| NoteOutcome {
                path,
                created: true,
            }),
        None => vault
            .load_or_create_note(path, None)
            .await
            .map(|(_, created)| NoteOutcome {
                path: path.clone(),
                created,
            }),
    };
    result.map_err(|e| e.to_string())
}

/// The directory a new note or directory goes into by default: the one the
/// file browser shows, else the directory of the open note, else the vault
/// root.
///
/// Always absolute: a path read off the open note may be relative, and the
/// names typed under it resolve to vault paths either way.
pub fn new_entry_base(browser_dir: Option<&VaultPath>, open_note: Option<&VaultPath>) -> VaultPath {
    if let Some(dir) = browser_dir {
        return dir.clone().absolute();
    }
    if let Some(note) = open_note {
        return note.get_parent_path().0.absolute();
    }
    VaultPath::root()
}

/// What the new-note dialog starts with when FILES offers `Create: …` for
/// `path` while browsing `base`: the name as the dialog types it (relative to
/// `base`, no extension), or from the vault root when `path` lies outside
/// `base`.
pub fn new_note_initial_text(base: &VaultPath, path: &VaultPath) -> String {
    if base.is_ancestor_of(path) {
        path.get_relative_to(base).to_bare_string()
    } else {
        path.to_bare_string()
    }
}

/// The note the new-note dialog would create for `input` typed while
/// browsing `base`, or the reason `input` cannot name one. Missing
/// directories in `input` are created with the note.
pub fn new_note_target(base: &VaultPath, input: &str) -> Result<VaultPath, String> {
    VaultPath::new_note_in(base, input).map_err(|e| invalid_name_message(&e))
}

/// The directory the new-directory dialog would create for `input` typed
/// while browsing `base`, or the reason `input` cannot name one.
pub fn new_directory_target(base: &VaultPath, input: &str) -> Result<VaultPath, String> {
    VaultPath::new_directory_in(base, input).map_err(|e| invalid_name_message(&e))
}

/// The reason alone, without the path core's error also names (the dialog
/// already shows what was typed).
fn invalid_name_message(e: &FSError) -> String {
    match e {
        FSError::InvalidPath { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

/// A create failure in words for the dialog. `exists` is the message for the
/// entry itself being taken; a parent that is a file (so the directories
/// leading to the new entry cannot be made) is the other collision a typed
/// path can hit. Shared by [`create_new_note`] and [`create_directory`].
fn create_failure(e: VaultError, taken: &str, is_taken: impl Fn(&VaultError) -> bool) -> String {
    use std::io::ErrorKind;
    if is_taken(&e) {
        return taken.to_string();
    }
    match e {
        VaultError::FSError(FSError::ReadFileError(io))
            if matches!(
                io.kind(),
                ErrorKind::AlreadyExists | ErrorKind::NotADirectory
            ) =>
        {
            "A file with the same name as one of the parent directories already exists".to_string()
        }
        other => other.to_string(),
    }
}

/// The new-note dialog's confirm: a fresh note at `path` holding `content`
/// (empty when `None`; the seam a template fills). Unlike [`create_note`] an
/// existing note is an error, never loaded, so the dialog can say so and
/// stay open.
pub async fn create_new_note(
    vault: &NoteVault,
    path: &VaultPath,
    content: Option<String>,
) -> Result<NoteOutcome, String> {
    vault
        .create_note(path, content.unwrap_or_default())
        .await
        .map(|_| NoteOutcome {
            path: path.clone(),
            created: true,
        })
        .map_err(|e| {
            create_failure(e, "A note with that name already exists", |e| {
                matches!(e, VaultError::NoteExists { .. })
            })
        })
}

/// The new-directory dialog's confirm: create the directory at `path`,
/// reported as [`FileOp::Created`] (its parent's listing refreshes, which is
/// where the new directory shows up).
pub async fn create_directory(vault: &NoteVault, path: &VaultPath) -> Result<FileOp, String> {
    vault
        .create_directory(path)
        .await
        .map(|_| FileOp::Created(path.clone()))
        .map_err(|e| {
            create_failure(e, "A directory with that name already exists", |e| {
                matches!(e, VaultError::DirectoryExists { .. })
            })
        })
}

/// What the new-entry dialog creates. One value drives the dialog's wording,
/// how a typed name resolves and what the confirm does, so the note and
/// directory flows (and the TUI and GUI dialogs) share one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewEntryKind {
    Note,
    Directory,
}

/// What a confirmed new-entry dialog made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewEntry {
    Note(NoteOutcome),
    Directory(VaultPath),
}

impl NewEntryKind {
    /// The dialog's title.
    pub fn title(self) -> &'static str {
        match self {
            NewEntryKind::Note => "New note",
            NewEntryKind::Directory => "New directory",
        }
    }

    /// The caption over the input.
    pub fn field_label(self) -> &'static str {
        match self {
            NewEntryKind::Note => "NOTE NAME",
            NewEntryKind::Directory => "DIRECTORY NAME",
        }
    }

    /// The path `input` names while browsing `base`, or why it cannot.
    pub fn target(self, base: &VaultPath, input: &str) -> Result<VaultPath, String> {
        match self {
            NewEntryKind::Note => new_note_target(base, input),
            NewEntryKind::Directory => new_directory_target(base, input),
        }
    }

    /// Create the entry at `path` (from [`NewEntryKind::target`]). `content`
    /// seeds a note (the templates seam) and is ignored for a directory.
    pub async fn create(
        self,
        vault: &NoteVault,
        path: &VaultPath,
        content: Option<String>,
    ) -> Result<NewEntry, String> {
        match self {
            NewEntryKind::Note => create_new_note(vault, path, content)
                .await
                .map(NewEntry::Note),
            NewEntryKind::Directory => create_directory(vault, path)
                .await
                .map(|_| NewEntry::Directory(path.clone())),
        }
    }
}

impl NewEntry {
    /// Report it: [`FileOp::Created`] so listings refresh, and open a note.
    /// A directory opens nothing; the caller reveals it.
    pub fn announce(self, tx: &AppTx) {
        match self {
            NewEntry::Note(outcome) => outcome.announce_and_open(tx),
            NewEntry::Directory(path) => {
                tx.send(crate::logic::message::AppMessage::FileOp(FileOp::Created(
                    path,
                )))
                .ok();
            }
        }
    }
}

/// A timestamped note holding `text` in the inbox; returns its path. The
/// caller reports [`FileOp::Created`] and opens it or not.
pub async fn quick_note(vault: &NoteVault, text: &str) -> Result<VaultPath, String> {
    vault
        .quick_note(text)
        .await
        .map(|details| details.path)
        .map_err(|e| e.to_string())
}

/// Today's journal entry, created with its date heading when missing.
pub async fn journal(vault: &NoteVault) -> Result<NoteOutcome, String> {
    vault
        .journal_entry()
        .await
        .map(|(details, _, created)| NoteOutcome {
            path: details.path,
            created,
        })
        .map_err(|e| e.to_string())
}

/// `OpenJournal`: resolve today's entry (creating it if needed), announce it
/// when fresh and open it. A failure does nothing, as in the TUI.
pub async fn open_journal(vault: &NoteVault, tx: &AppTx) {
    if let Ok(outcome) = journal(vault).await {
        outcome.announce_and_open(tx);
    }
}

/// Every directory of the vault, the root first-sorted with the rest — the
/// move dialog's destinations. Walks the disk: run it off the UI thread.
pub fn list_directories(vault: &NoteVault) -> Result<Vec<VaultPath>, String> {
    let dirs = vault
        .get_directories(&VaultPath::root(), true)
        .map_err(|e| e.to_string())?;
    let mut paths: Vec<VaultPath> = std::iter::once(VaultPath::root())
        .chain(dirs.into_iter().map(|d| d.path))
        .collect();
    paths.sort();
    Ok(paths)
}

/// How a directory is named in a chooser: the root reads as the vault root.
/// Each frontend adds its own padding.
pub fn directory_name(dir: &VaultPath) -> String {
    if dir.is_root_or_empty() {
        "/ (vault root)".to_string()
    } else {
        dir.to_string()
    }
}

#[derive(Clone)]
struct DirRow(String);

impl ListRow for DirRow {
    fn match_text(&self) -> Option<&str> {
        Some(&self.0)
    }
}

/// `dirs` fuzzy-ranked against `query` (best first, ties in list order); all
/// of them, in order, for an empty query.
pub fn filter_directories(dirs: &[VaultPath], query: &str) -> Vec<VaultPath> {
    let rows: Vec<DirRow> = dirs.iter().map(|d| DirRow(d.to_string())).collect();
    fuzzy_rank(&rows, query)
        .into_iter()
        .map(|i| dirs[i].clone())
        .collect()
}

/// Indexes into `names`, fuzzy-ranked against `query` (best first, ties in
/// list order); every index, in order, for an empty query. Uses the same row
/// type and ranking as [`filter_directories`], for plain names that are not
/// vault paths (the folder chooser's host folders).
pub fn rank_names(names: &[String], query: &str) -> Vec<usize> {
    let rows: Vec<DirRow> = names.iter().map(|n| DirRow(n.clone())).collect();
    fuzzy_rank(&rows, query)
}

#[cfg(test)]
mod tests;
