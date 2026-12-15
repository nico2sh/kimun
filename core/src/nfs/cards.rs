//! Card files: one JSON file per note at `.kimun/cards/<note path>.json`.
//!
//! The folder mirrors the vault, so `projects/a.md` has its card at
//! `.kimun/cards/projects/a.md.json`. A sync tool can leave a conflict copy
//! next to a card (Syncthing's `.sync-conflict-`, Dropbox's
//! `conflicted copy`); [`scan_cards`] keeps one card per note and removes the
//! other copies. All filesystem access lives here per the project rule that
//! fs ops belong in `nfs`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use log::warn;

use crate::blocking_work::{run_blocking, run_io};
use crate::card::{format_source_hash, source_hash_matches, Card, CardFile};
use crate::error::FSError;
use crate::nfs::{hash_text, VaultPath};
use crate::system::SystemPath;

/// The extension a card file adds to its note's file name.
const CARD_EXTENSION: &str = ".json";
/// Syncthing names a conflict copy `<stem>.sync-conflict-<date>-<id><ext>`.
const SYNCTHING_MARKER: &str = ".sync-conflict-";
/// Dropbox names a conflict copy `<stem> (<who>'s conflicted copy <date>)<ext>`.
const DROPBOX_MARKER: &str = "conflicted copy";

/// `.kimun/cards`, relative to the workspace root.
fn cards_root() -> VaultPath {
    VaultPath::new(".kimun").append(&VaultPath::new("cards"))
}

/// `path` as a relative vault path, so it can be appended to another one.
fn relative(path: &VaultPath) -> VaultPath {
    let mut path = path.flatten();
    path.to_relative();
    path
}

/// The card file of the note at `note`, relative to the workspace root:
/// `.kimun/cards/<note path>.json`.
pub(crate) fn card_file_path(note: &VaultPath) -> VaultPath {
    let (parent, name) = relative(note).get_parent_path();
    cards_root()
        .append(&parent)
        .append(&VaultPath::new(format!("{name}{CARD_EXTENSION}")))
}

/// The file name a conflict copy stands in for, or `None` when `name` is not
/// a conflict copy of a card file.
pub(crate) fn conflict_base(name: &str) -> Option<String> {
    let stem = name.strip_suffix(CARD_EXTENSION)?;
    let cut = match stem.find(SYNCTHING_MARKER) {
        Some(at) => at,
        None => {
            let at = stem.find(DROPBOX_MARKER)?;
            stem[..at].rfind(" (")?
        }
    };
    Some(format!("{}{CARD_EXTENSION}", &stem[..cut]))
}

/// The note a card file at `file` describes, from its place under the cards
/// folder `cards_dir`. `None` when the file is not a card of a note.
fn note_path_of(cards_dir: &Path, file: &Path) -> Option<VaultPath> {
    let path = VaultPath::from_path(cards_dir, file).ok()?;
    let (parent, name) = path.get_parent_path();
    let note = parent.append(&VaultPath::new(name.strip_suffix(CARD_EXTENSION)?));
    note.is_note().then_some(note)
}

fn parse(text: &str, file: &Path) -> Result<CardFile, FSError> {
    serde_json::from_str(text)
        .map_err(|e| FSError::SerializationError(format!("{}: {e}", file.display())))
}

/// Reads the card of the note at `note`: the parsed file and its text.
/// `None` when the note has no card file.
pub(crate) async fn read_card_file(
    workspace_path: &SystemPath,
    note: &VaultPath,
) -> Result<Option<(CardFile, String)>, FSError> {
    let (workspace, note) = (workspace_path.clone(), note.clone());
    run_io("card read", move || {
        read_card_file_blocking(&workspace, &note)
    })
    .await
}

fn read_card_file_blocking(
    workspace_path: &SystemPath,
    note: &VaultPath,
) -> Result<Option<(CardFile, String)>, FSError> {
    let file = card_file_path(note).to_pathbuf(workspace_path.as_path());
    match std::fs::read_to_string(&file) {
        Ok(text) => Ok(Some((parse(&text, &file)?, text))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(FSError::ReadFileError(e)),
    }
}

/// Writes `card` as the card file of its note, pretty-printed, creating the
/// folders it needs. Returns the text written.
pub(crate) async fn write_card_file(
    workspace_path: &SystemPath,
    card: &CardFile,
) -> Result<String, FSError> {
    let (workspace, card) = (workspace_path.clone(), card.clone());
    run_io("card write", move || {
        write_card_file_blocking(&workspace, &card)
    })
    .await
}

fn write_card_file_blocking(
    workspace_path: &SystemPath,
    card: &CardFile,
) -> Result<String, FSError> {
    let file = card_file_path(&card.source_path).to_pathbuf(workspace_path.as_path());
    let mut text = serde_json::to_string_pretty(card)
        .map_err(|e| FSError::SerializationError(e.to_string()))?;
    text.push('\n');
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&file, &text)?;
    Ok(text)
}

/// Moves the card of `from` to the card path of `to`: `source_path` becomes
/// `to`, `source_hash` stays. The new file replaces an orphan card there
/// (decision 7). Returns the text written, or `None` when `from` has no card.
pub(crate) async fn move_card(
    workspace_path: &SystemPath,
    from: &VaultPath,
    to: &VaultPath,
) -> Result<Option<String>, FSError> {
    let (workspace, from, to) = (workspace_path.clone(), from.clone(), to.clone());
    run_io("card move", move || {
        move_card_blocking(&workspace, &from, &to)
    })
    .await
}

fn move_card_blocking(
    workspace_path: &SystemPath,
    from: &VaultPath,
    to: &VaultPath,
) -> Result<Option<String>, FSError> {
    let Some((mut card, _)) = read_card_file_blocking(workspace_path, from)? else {
        return Ok(None);
    };
    card.source_path = to.canonical();
    let text = write_card_file_blocking(workspace_path, &card)?;
    let old = card_file_path(from).to_pathbuf(workspace_path.as_path());
    if old != card_file_path(to).to_pathbuf(workspace_path.as_path()) {
        std::fs::remove_file(&old)?;
    }
    Ok(Some(text))
}

/// A note was renamed or moved: its card follows it (decision 4). Best-effort
/// (decision 8): a failure is logged and never fails the rename.
pub(crate) async fn on_note_renamed(workspace_path: &SystemPath, from: &VaultPath, to: &VaultPath) {
    if let Err(e) = move_card(workspace_path, from, to).await {
        warn!("Could not move the card of {from} to {to}: {e}");
    }
}

/// A directory was renamed or moved: every card below it follows its note
/// (decision 5). Conflict copies stay where they are (decision 9).
/// Best-effort (decision 8).
pub(crate) async fn on_directory_renamed(
    workspace_path: &SystemPath,
    from: &VaultPath,
    to: &VaultPath,
) {
    let (workspace, from, to) = (workspace_path.clone(), from.clone(), to.clone());
    if let Err(e) = run_blocking("card folder move", move || {
        move_directory_cards_blocking(&workspace, &from, &to)
    })
    .await
    {
        warn!("Could not move the cards below a renamed folder: {e}");
    }
}

fn move_directory_cards_blocking(workspace_path: &SystemPath, from: &VaultPath, to: &VaultPath) {
    let cards_dir = cards_root().to_pathbuf(workspace_path.as_path());
    let start = cards_root()
        .append(&relative(from))
        .to_pathbuf(workspace_path.as_path());
    let mut notes = Vec::new();
    let mut folders = Vec::new();
    let mut pending = vec![start];
    while let Some(dir) = pending.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    warn!("Could not read card folder {}: {e}", dir.display());
                }
                continue;
            }
        };
        folders.push(dir.clone());
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => {
                    warn!("Could not read card folder {}: {e}", dir.display());
                    break;
                }
            };
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => pending.push(path),
                Ok(t) if t.is_file() => {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if conflict_base(&name).is_none() {
                        notes.extend(note_path_of(&cards_dir, &path));
                    }
                }
                _ => {}
            }
        }
    }
    for note in notes {
        let Some(target) = note.relocated(from, to) else {
            continue;
        };
        if let Err(e) = move_card_blocking(workspace_path, &note, &target) {
            warn!("Could not move the card of {note} to {target}: {e}");
        }
    }
    // Deepest first. A folder that still holds a file (a conflict copy)
    // refuses to go, which is what we want.
    folders.sort_by_key(|f| std::cmp::Reverse(f.components().count()));
    for folder in folders {
        let _ = std::fs::remove_dir(&folder);
    }
}

/// A note was deleted: its card file goes with its conflict copies
/// (decision 6). Best-effort (decision 8).
pub(crate) async fn on_note_deleted(workspace_path: &SystemPath, path: &VaultPath) {
    if let Err(e) = remove_orphan_card(workspace_path, path).await {
        warn!("Could not remove the card of {path}: {e}");
    }
}

/// A directory was deleted: the card folder below it goes (decision 6).
/// Best-effort (decision 8).
pub(crate) async fn on_directory_deleted(workspace_path: &SystemPath, dir: &VaultPath) {
    let folder = cards_root()
        .append(&relative(dir))
        .to_pathbuf(workspace_path.as_path());
    let removed = run_io("card folder removal", move || {
        std::fs::remove_dir_all(&folder)?;
        Ok::<_, std::io::Error>(())
    })
    .await;
    match removed {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => warn!("Could not remove the cards of {dir}: {e}"),
    }
}

/// How long an orphan card that cannot be reattached stays, counted from
/// when its file arrived on this machine (decision 13).
pub(crate) const ORPHAN_GRACE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// True when a card file that arrived at `arrived` is more than `grace` old
/// at `now`. An unknown arrival, or one in the future, is never expired.
pub(crate) fn orphan_expired(
    arrived: Option<SystemTime>,
    grace: Duration,
    now: SystemTime,
) -> bool {
    arrived
        .and_then(|arrived| now.duration_since(arrived).ok())
        .is_some_and(|age| age > grace)
}

/// Removes the card file of `note` and every conflict copy of it. A file
/// that is already gone is fine.
pub(crate) async fn remove_orphan_card(
    workspace_path: &SystemPath,
    note: &VaultPath,
) -> Result<(), FSError> {
    let (workspace, note) = (workspace_path.clone(), note.clone());
    run_io("card removal", move || {
        remove_orphan_card_blocking(&workspace, &note)
    })
    .await
}

fn remove_orphan_card_blocking(
    workspace_path: &SystemPath,
    note: &VaultPath,
) -> Result<(), FSError> {
    let file = card_file_path(note).to_pathbuf(workspace_path.as_path());
    let mut files = vec![file.clone()];
    if let (Some(dir), Some(name)) = (file.parent(), file.file_name()) {
        let name = name.to_string_lossy();
        match std::fs::read_dir(dir) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    let entry_name = entry.file_name().to_string_lossy().to_string();
                    if conflict_base(&entry_name).as_deref() == Some(name.as_ref()) {
                        files.push(entry.path());
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(FSError::ReadFileError(e)),
        }
    }
    for file in files {
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// A card found by [`scan_cards`].
#[derive(Debug, Clone)]
pub(crate) struct ScannedCard {
    pub(crate) card: Card,
    /// The hash of the card file's text, to see a change without the note.
    pub(crate) file_hash: u64,
    /// The card's `source_hash`, to reattach an orphan to its moved note.
    pub(crate) source_hash: String,
    /// When the card's own file arrived on this disk: its creation time,
    /// else its modified time (decision 13).
    pub(crate) arrived: Option<SystemTime>,
}

/// Every card file under `.kimun/cards/<subtree>` (only the folder itself
/// when `recursive` is false), keyed by the canonical path of its note.
///
/// `note_hashes` maps the notes in scope to their content hash. Conflict
/// copies are resolved only for those notes: the copy whose `source_hash`
/// matches the note wins, else the later `generated_at`. The winner is
/// written to the card's own name and the other copies are removed. A file
/// that does not parse is skipped with a warning. A folder that cannot be
/// read is an error, so the caller can leave the indexed cards as they are.
pub(crate) async fn scan_cards(
    workspace_path: &SystemPath,
    subtree: &VaultPath,
    recursive: bool,
    note_hashes: &HashMap<VaultPath, u64>,
) -> Result<HashMap<VaultPath, ScannedCard>, FSError> {
    let (workspace, subtree, note_hashes) =
        (workspace_path.clone(), subtree.clone(), note_hashes.clone());
    run_io("card scan", move || {
        scan_cards_blocking(&workspace, &subtree, recursive, &note_hashes)
    })
    .await
}

fn scan_cards_blocking(
    workspace_path: &SystemPath,
    subtree: &VaultPath,
    recursive: bool,
    note_hashes: &HashMap<VaultPath, u64>,
) -> Result<HashMap<VaultPath, ScannedCard>, FSError> {
    let cards_dir = cards_root().to_pathbuf(workspace_path.as_path());
    let start = cards_root()
        .append(&relative(subtree))
        .to_pathbuf(workspace_path.as_path());

    // Each card's own file, with the conflict copies that stand in for it.
    let mut groups: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    let mut dirs = vec![start];
    while let Some(dir) = dirs.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(FSError::ReadFileError(e)),
        };
        for entry in entries {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let path = entry.path();
            if file_type.is_dir() {
                if recursive {
                    dirs.push(path);
                }
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !file_type.is_file() || !name.ends_with(CARD_EXTENSION) {
                continue;
            }
            let base = match conflict_base(&name) {
                Some(base) => dir.join(base),
                None => path.clone(),
            };
            groups.entry(base).or_default().push(path);
        }
    }

    let mut cards = HashMap::with_capacity(groups.len());
    for (base, files) in groups {
        let Some(note) = note_path_of(&cards_dir, &base) else {
            continue;
        };
        let note_hash = note_hashes.get(&note).copied();
        let resolved = if files.len() == 1 && files[0] == base {
            read_one(&base)
        } else if let Some(note_hash) = note_hash {
            resolve_conflict(&base, files, note_hash)
        } else {
            // A conflict for a note out of scope or gone: leave every file
            // as it is, and use the card's own file if there is one.
            read_one(&base)
        };
        if let Some((card, text)) = resolved {
            let arrived = std::fs::metadata(&base)
                .ok()
                .and_then(|m| crate::system::arrival_time(&m));
            cards.insert(
                note,
                ScannedCard {
                    card: card.card,
                    file_hash: hash_text(&text),
                    source_hash: card.source_hash,
                    arrived,
                },
            );
        }
    }
    Ok(cards)
}

/// Reads and parses one card file, warning and giving `None` on failure.
fn read_one(file: &Path) -> Option<(CardFile, String)> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                warn!("Could not read card {}: {e}", file.display());
            }
            return None;
        }
    };
    match parse(&text, file) {
        Ok(card) => Some((card, text)),
        Err(e) => {
            warn!("Skipping card: {e}");
            None
        }
    }
}

/// Keeps one of a card's copies: the one whose `source_hash` matches the
/// note (`note_hash`), else the one with the later `generated_at`. The
/// winner's text goes to `base`, and the other copies are removed. A copy
/// that does not parse is left alone.
fn resolve_conflict(
    base: &Path,
    files: Vec<PathBuf>,
    note_hash: u64,
) -> Option<(CardFile, String)> {
    let current = format_source_hash(note_hash);
    let mut parsed = Vec::with_capacity(files.len());
    for file in files {
        if let Some((card, text)) = read_one(&file) {
            parsed.push((file, card, text));
        }
    }
    let winner = parsed
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| {
            let a_matches = source_hash_matches(&a.1.source_hash, &current);
            let b_matches = source_hash_matches(&b.1.source_hash, &current);
            a_matches
                .cmp(&b_matches)
                .then(a.1.generated_at.cmp(&b.1.generated_at))
        })
        .map(|(i, _)| i)?;
    let (winner_file, card, text) = parsed.swap_remove(winner);
    if winner_file != base {
        if let Err(e) = std::fs::write(base, &text) {
            warn!("Could not keep card {}: {e}", base.display());
            return Some((card, text));
        }
    }
    for (file, _, _) in parsed {
        if file != base {
            if let Err(e) = std::fs::remove_file(&file) {
                warn!("Could not remove card copy {}: {e}", file.display());
            }
        }
    }
    if winner_file != base {
        if let Err(e) = std::fs::remove_file(&winner_file) {
            warn!("Could not remove card copy {}: {e}", winner_file.display());
        }
    }
    Some((card, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_file_mirrors_the_note_path() {
        assert_eq!(
            card_file_path(&VaultPath::new("/projects/a.md")),
            VaultPath::new(".kimun/cards/projects/a.md.json")
        );
        assert_eq!(
            card_file_path(&VaultPath::new("a.md")),
            VaultPath::new(".kimun/cards/a.md.json")
        );
    }

    #[test]
    fn conflict_copies_name_their_card() {
        assert_eq!(
            conflict_base("a.md.sync-conflict-20261201-120000-ABCDEFG.json").as_deref(),
            Some("a.md.json")
        );
        assert_eq!(
            conflict_base("a.md (Nico's conflicted copy 2026-12-01).json").as_deref(),
            Some("a.md.json")
        );
        assert_eq!(
            conflict_base("a.md (conflicted copy 2026-12-01).json").as_deref(),
            Some("a.md.json")
        );
        assert_eq!(conflict_base("a.md.json"), None);
        assert_eq!(conflict_base("a.md.sync-conflict-1.txt"), None);
    }

    #[test]
    fn orphan_expired_counts_from_arrival() {
        let now = SystemTime::now();
        let day = Duration::from_secs(24 * 60 * 60);
        let grace = 7 * day;
        assert!(!orphan_expired(None, grace, now));
        assert!(orphan_expired(Some(now - 8 * day), grace, now));
        assert!(!orphan_expired(Some(now - 6 * day), grace, now));
        assert!(!orphan_expired(
            Some(now + Duration::from_secs(60 * 60)),
            grace,
            now
        ));
    }

    #[test]
    fn card_file_maps_back_to_its_note() {
        let dir = Path::new("/ws/.kimun/cards");
        assert_eq!(
            note_path_of(dir, &dir.join("projects").join("a.md.json")),
            Some(VaultPath::new("/projects/a.md"))
        );
        assert_eq!(note_path_of(dir, &dir.join("a.txt.json")), None);
    }
}
