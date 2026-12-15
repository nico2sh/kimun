//! Restoring a note from the backup copy that [`super::backup_note`] wrote,
//! and the file that keeps the record of the last confirmed Ask group.

use crate::blocking_work::run_io;
use crate::error::FSError;
use crate::system::{self, path_to_string, SystemPath};

use super::{resolve_path_on_disk, BackupRef};

/// Puts the text held by `backup` back into its note, replacing what is there.
/// The write is atomic (`system::replace_atomically`), so a crash leaves the
/// current text or the restored text, never a half file. Restoring does not
/// make a backup of its own: the backup file stays where it is, so the same
/// reference can be restored again. A missing folder on the note's path is
/// made again. A backup file that is gone (the 30-day purge took it) gives
/// [`FSError::NoFileOrDirectoryFound`] naming that file.
#[cfg(test)]
pub(crate) async fn restore_backup(
    workspace: &SystemPath,
    backup: &BackupRef,
) -> Result<(), FSError> {
    restore(workspace, backup, false).await
}

/// The text `backup` holds, read as UTF-8 with lossy replacement. A
/// backup file that is gone gives [`FSError::NoFileOrDirectoryFound`].
pub(crate) async fn read_backup_text(backup: &BackupRef) -> Result<String, FSError> {
    let file = backup.file.clone();
    run_io("backup read", move || match std::fs::read(file.as_path()) {
        Ok(body) => Ok(String::from_utf8_lossy(&body).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(FSError::NoFileOrDirectoryFound {
                path: path_to_string(file.as_path()),
            })
        }
        Err(e) => Err(FSError::ReadFileError(e)),
    })
    .await
}

/// [`restore_backup`] that first backs up the text the note holds now, when
/// it exists, so the restore itself can be reversed by hand. The backup file
/// is read before that new backup is written: a purged file's name is free,
/// and the new backup could take it.
pub(crate) async fn restore_backup_saving_current(
    workspace: &SystemPath,
    backup: &BackupRef,
) -> Result<(), FSError> {
    restore(workspace, backup, true).await
}

async fn restore(
    workspace: &SystemPath,
    backup: &BackupRef,
    save_current: bool,
) -> Result<(), FSError> {
    let file = backup.file.clone();
    let body = run_io("backup read", move || match std::fs::read(file.as_path()) {
        Ok(body) => Ok(body),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(FSError::NoFileOrDirectoryFound {
                path: path_to_string(file.as_path()),
            })
        }
        Err(e) => Err(FSError::ReadFileError(e)),
    })
    .await?;
    if save_current {
        super::backup_note(workspace, &backup.note).await?;
    }
    let target = resolve_path_on_disk(workspace, &backup.note).await;
    run_io("note restore", move || {
        system::replace_atomically(&target, &body)?;
        Ok(())
    })
    .await
}

/// Where the record of the last confirmed Ask group is kept: one file per
/// vault, in the hidden folder the backups use.
fn group_record_path(workspace: &SystemPath) -> std::path::PathBuf {
    workspace.as_path().join(".kimun").join("last-group.json")
}

/// The stored text of the last group record, `None` when there is none.
pub(crate) async fn read_group_record(workspace: &SystemPath) -> Result<Option<String>, FSError> {
    let path = group_record_path(workspace);
    run_io("group record read", move || {
        match std::fs::read_to_string(path) {
            Ok(body) => Ok(Some(body)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(FSError::ReadFileError(e)),
        }
    })
    .await
}

/// Replaces the stored group record with `body`, atomically, making
/// `.kimun/` when needed.
pub(crate) async fn write_group_record(
    workspace: &SystemPath,
    body: String,
) -> Result<(), FSError> {
    let path = group_record_path(workspace);
    run_io("group record write", move || {
        system::replace_atomically(&path, body.as_bytes())?;
        Ok(())
    })
    .await
}

/// Removes the stored group record. No record is not an error.
pub(crate) async fn remove_group_record(workspace: &SystemPath) -> Result<(), FSError> {
    let path = group_record_path(workspace);
    run_io("group record removal", move || {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(FSError::ReadFileError(e)),
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nfs::{backup_note, VaultPath};

    fn setup() -> (tempfile::TempDir, SystemPath, VaultPath, std::path::PathBuf) {
        let dir = tempfile::TempDir::new().unwrap();
        let ws = SystemPath::try_absolute(dir.path()).unwrap();
        let note = VaultPath::note_path_from("a");
        let file = note.to_pathbuf(&ws);
        (dir, ws, note, file)
    }

    #[tokio::test]
    async fn backup_note_returns_the_file_it_wrote() {
        let (_d, ws, note, file) = setup();
        std::fs::write(&file, "old").unwrap();
        let r = backup_note(&ws, &note).await.unwrap().unwrap();
        assert_eq!(r.note, note);
        assert_eq!(std::fs::read_to_string(r.file.as_path()).unwrap(), "old");
        assert!(r.file.as_path().starts_with(ws.as_path().join(".kimun")));
    }

    #[tokio::test]
    async fn backup_of_a_missing_note_gives_no_reference() {
        let (_d, ws, note, _f) = setup();
        assert!(backup_note(&ws, &note).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn restore_backup_puts_the_old_text_back() {
        let (_d, ws, note, file) = setup();
        std::fs::write(&file, "old").unwrap();
        let r = backup_note(&ws, &note).await.unwrap().unwrap();
        std::fs::write(&file, "new").unwrap();
        restore_backup(&ws, &r).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old");
        // No new backup was made by the restore.
        let day = r.file.as_path().parent().unwrap();
        assert_eq!(std::fs::read_dir(day).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn restore_survives_a_same_day_second_backup() {
        let (_d, ws, note, file) = setup();
        std::fs::write(&file, "one").unwrap();
        let first = backup_note(&ws, &note).await.unwrap().unwrap();
        std::fs::write(&file, "two").unwrap();
        let second = backup_note(&ws, &note).await.unwrap().unwrap();
        std::fs::write(&file, "three").unwrap();
        assert_ne!(first.file, second.file);
        restore_backup(&ws, &first).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one");
        restore_backup(&ws, &second).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
    }

    #[tokio::test]
    async fn restore_makes_the_missing_folder_again() {
        let dir = tempfile::TempDir::new().unwrap();
        let ws = SystemPath::try_absolute(dir.path()).unwrap();
        let note = VaultPath::note_path_from("f/a");
        let file = note.to_pathbuf(&ws);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "old").unwrap();
        let r = backup_note(&ws, &note).await.unwrap().unwrap();
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
        restore_backup(&ws, &r).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old");
    }

    #[tokio::test]
    async fn restore_of_a_purged_backup_names_the_backup_file() {
        let (_d, ws, note, file) = setup();
        std::fs::write(&file, "old").unwrap();
        let r = backup_note(&ws, &note).await.unwrap().unwrap();
        std::fs::remove_file(r.file.as_path()).unwrap();
        let err = restore_backup(&ws, &r).await.unwrap_err();
        let named = path_to_string(r.file.as_path());
        assert!(
            matches!(&err, FSError::NoFileOrDirectoryFound { path } if *path == named),
            "{err}"
        );
    }
}
