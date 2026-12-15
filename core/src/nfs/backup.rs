use crate::system::SystemPath;
use std::path::Path;

use super::{resolve_path_on_disk_blocking, VaultPath};
use crate::blocking_work::{run_blocking, run_io};
use crate::error::FSError;

/// Where one backup went: the note it holds the old text of, and the backup
/// file itself (the dated, possibly suffixed copy). Handed back by
/// `backup_note` so a later restore finds that exact copy, not "the latest".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupRef {
    pub note: VaultPath,
    pub file: SystemPath,
}

/// Collects the reference of every backup written through the vault handles
/// that carry it (see `NoteVault::apply_action_recorded`), so a group of Ask
/// actions knows the pre-image of each note it changed, including the notes a
/// rename rewrote, and each action's effect lists those notes. Clones share
/// one list.
#[derive(Debug, Clone, Default)]
pub(crate) struct BackupLog(std::sync::Arc<std::sync::Mutex<Vec<BackupRef>>>);

impl BackupLog {
    /// Adds `backup` to the list; `None` (nothing was backed up) adds nothing.
    pub(crate) fn push(&self, backup: Option<&BackupRef>) {
        if let Some(backup) = backup {
            self.0
                .lock()
                .expect("backup log poisoned")
                .push(backup.clone());
        }
    }

    /// The notes backed up so far, oldest first, leaving the list as it is.
    pub(crate) fn notes(&self) -> Vec<VaultPath> {
        self.0
            .lock()
            .expect("backup log poisoned")
            .iter()
            .map(|b| b.note.clone())
            .collect()
    }

    /// The backups written so far, oldest first, leaving the list as it is.
    pub(crate) fn refs(&self) -> Vec<BackupRef> {
        self.0.lock().expect("backup log poisoned").clone()
    }

    /// Empties the list and gives what it held, oldest first.
    pub(crate) fn take(&self) -> Vec<BackupRef> {
        std::mem::take(&mut *self.0.lock().expect("backup log poisoned"))
    }
}

/// How long automated-edit backups are retained before the lazy purge reclaims
/// them. Counted in whole days against the UTC backup date. The stored record
/// of the last Ask group follows the same rule.
pub(crate) const BACKUP_RETENTION_DAYS: i64 = 30;

/// The last `(backups_root, date)` purged in this process. The sweep is
/// de-duplicated against this so it runs at most once per vault per UTC day
/// rather than on every backup write — a single hub-note rename can back up
/// thousands of victims in a row, and each would otherwise re-scan the root.
static LAST_PURGE: std::sync::LazyLock<
    std::sync::Mutex<Option<(std::path::PathBuf, chrono::NaiveDate)>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(None));

/// Best-effort sweep of the backups root: removes every `<YYYY-MM-DD>` directory
/// whose date is older than [`BACKUP_RETENTION_DAYS`]. Runs at most once per
/// backups root per UTC day per process (see [`LAST_PURGE`]). Never fails the
/// caller — backups are housekeeping, and a purge error must not block (and
/// thereby abort) the edit that triggered it.
async fn purge_old_backups(backups_root: &Path) {
    let today = chrono::Utc::now().date_naive();
    // Skip if we already swept this root today (in this process). The marker is
    // only stamped AFTER a successful sweep below, so a transient failure (e.g.
    // the dir not existing yet, or a read error) is retried on the next backup.
    if LAST_PURGE
        .lock()
        .expect("last purge lock poisoned")
        .as_ref()
        .is_some_and(|(root, day)| root == backups_root && *day == today)
    {
        return;
    }
    let cutoff = today - chrono::Duration::days(BACKUP_RETENTION_DAYS);
    let root = backups_root.to_path_buf();
    let swept = run_blocking("backup purge", move || {
        let Ok(entries) = std::fs::read_dir(&root) else {
            return false;
        };
        for entry in entries {
            let Ok(entry) = entry else { break };
            let name = entry.file_name();
            if let Some(date) = crate::dates::parse_iso_date(&name.to_string_lossy()) {
                if date < cutoff {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
        true
    })
    .await;
    if !matches!(swept, Ok(true)) {
        return;
    }
    *LAST_PURGE.lock().expect("last purge lock poisoned") =
        Some((backups_root.to_path_buf(), today));
}

/// Atomically reserves a free backup destination: tries the mirrored name first,
/// then time-and-counter-suffixed variants, each via `create_new` so two writers
/// racing on the same note get distinct files and no pre-image is ever clobbered.
/// Returns the reserved (now-empty) path for the caller to copy into.
fn reserve_backup_dest(base: &Path) -> Result<std::path::PathBuf, FSError> {
    let mut candidate = base.to_path_buf();
    let mut attempt: u32 = 0;
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let ts = chrono::Utc::now().format("%H%M%S%6f");
                let mut name = base.file_name().unwrap_or_default().to_os_string();
                name.push(format!(".{ts}.{attempt}"));
                candidate = base.with_file_name(name);
                attempt = attempt.wrapping_add(1);
            }
            Err(e) => return Err(FSError::ReadFileError(e)),
        }
    }
}

/// Copies the current on-disk content of the note at `path` into a hidden, dated
/// backup directory inside the vault, before the note is overwritten or deleted.
/// The backup lives at `<workspace>/.kimun/backups/<YYYY-MM-DD>/<note>` — the
/// note's on-disk path mirrored under the (UTC) date. The destination is claimed
/// atomically (see [`reserve_backup_dest`]); a repeat edit on the same day gets a
/// time-suffixed sibling, and concurrent writers never overwrite each other's
/// pre-image. Returns the reference to the copy it wrote, or `Ok(None)` without
/// writing when the source note does not exist (nothing to back up). `.kimun` is hidden, so the indexer's walker skips
/// it and backups never appear in search.
pub(crate) async fn backup_note(
    workspace_path: &SystemPath,
    path: &VaultPath,
) -> Result<Option<BackupRef>, FSError> {
    let (workspace, note) = (workspace_path.clone(), path.clone());
    let src = run_io("backup source check", move || {
        let src = resolve_path_on_disk_blocking(&workspace, &note);
        // Fail closed: only skip the backup when the source is genuinely absent.
        // A probe error (FS unhealthy) must abort the edit, not silently proceed
        // without a pre-image.
        match std::fs::exists(&src) {
            Ok(true) => Ok(Some(src)),
            Ok(false) => Ok(None),
            Err(e) => Err(FSError::ReadFileError(e)),
        }
    })
    .await?;
    let Some(src) = src else {
        return Ok(None);
    };

    let rel = src
        .strip_prefix(workspace_path)
        .map_err(|_| FSError::InvalidPath {
            path: src.to_string_lossy().into_owned(),
            message: "note path escapes the workspace".to_string(),
        })?;
    let backups_root = workspace_path.as_path().join(".kimun").join("backups");
    purge_old_backups(&backups_root).await;
    let date = crate::dates::format_iso_date(chrono::Utc::now().date_naive());
    let base = backups_root.join(date).join(rel);
    let copy_src = src.clone();
    let dest = run_io("backup copy", move || {
        if let Some(parent) = base.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Reserve a unique name, then stream the source into it — no full read into
        // memory, and the reserved name can't be clobbered by a concurrent backup.
        let dest = reserve_backup_dest(&base)?;
        std::fs::copy(&copy_src, &dest)?;
        Ok::<_, FSError>(dest)
    })
    .await?;
    Ok(Some(BackupRef {
        note: path.clone(),
        file: SystemPath::try_absolute(&dest).map_err(|e| FSError::InvalidPath {
            path: dest.to_string_lossy().into_owned(),
            message: e.to_string(),
        })?,
    }))
}
