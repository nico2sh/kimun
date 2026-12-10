//! Replacing a few files together, with undo.
//!
//! The desktop app updates itself and the terminal app that comes with it in
//! one step (design/adr/0080). Either both files change or neither does, so
//! each file is staged first, then moved into place, and the old one is kept
//! aside until the caller knows that the new files work.
//!
//! Each target goes through three names in one folder, so no rename crosses
//! a volume: `<target>.new` (staged), `<target>` and `<target>.old` (the file
//! it replaced). A running Windows executable cannot be removed, but it can
//! be renamed, so the old file is renamed aside and removed later, best
//! effort. A `.old` that is still there from an earlier swap is removed first.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{make_executable, remove_file, replace_atomically, retry_while_locked, SystemError};

/// The suffix of a staged file, next to its target.
const NEW_SUFFIX: &str = ".new";
/// The suffix of the file a swap replaced, next to its target.
const OLD_SUFFIX: &str = ".old";

/// What [`swap_files`] puts at one target.
#[derive(Debug, Clone, Copy)]
pub enum SwapContent<'a> {
    /// An executable file with these bytes.
    Bytes(&'a [u8]),
    /// A symbolic link to this absolute path. Unix only: on Windows the swap
    /// fails with [`std::io::ErrorKind::Unsupported`] and changes nothing.
    Link(&'a Path),
}

/// A finished swap whose old files are still kept aside. [`FileSwap::commit`]
/// removes them, [`FileSwap::undo`] puts them back.
#[must_use = "a swap keeps the old files until it is committed or undone"]
#[derive(Debug)]
pub struct FileSwap {
    /// Each target, in swap order, and whether a file was there before.
    done: Vec<Swapped>,
}

#[derive(Debug)]
struct Swapped {
    target: PathBuf,
    existed: bool,
}

impl FileSwap {
    /// Keep the new files: remove each `<target>.old`, best effort. On
    /// Windows the `.old` of a running executable stays until the next swap
    /// removes it.
    pub fn commit(self) {
        for swapped in &self.done {
            if swapped.existed {
                let _ = remove_file(&sibling(&swapped.target, OLD_SUFFIX));
            }
        }
    }

    /// Put the old files back, in reverse order: each `<target>.old` returns
    /// to its target, and a target that did not exist before is removed.
    /// Every target is tried; the first failure is returned.
    pub fn undo(self) -> Result<(), SystemError> {
        restore(&self.done, &mut rename_waiting)
    }
}

/// Replace each target with its content, all or nothing.
///
/// First each content is staged at `<target>.new`: a failure there removes
/// the staged files and changes nothing else. Then, for each target in order,
/// the current file (or link) is renamed to `<target>.old` and the staged one
/// renamed into place. A failure there puts back every target already done.
/// On success the old files stay aside until [`FileSwap::commit`] or
/// [`FileSwap::undo`].
///
/// A target that is a symbolic link is moved as a link: the file it points
/// to is never touched.
///
/// Each target must appear once: a second entry for the same target would
/// replace the first one's `.old`, and an undo could not bring it back. A
/// crash between the two renames of a target leaves its only copy at
/// `<target>.old`, and the next swap removes that file before it starts.
pub fn swap_files(entries: &[(&Path, SwapContent<'_>)]) -> Result<FileSwap, SystemError> {
    swap_files_with(entries, rename_waiting)
}

/// A rename that waits out a short-lived lock: on Windows a virus scanner
/// opens a new executable as soon as it is written.
fn rename_waiting(from: &Path, to: &Path) -> std::io::Result<()> {
    retry_while_locked("swap", from, || std::fs::rename(from, to))
}

/// [`swap_files`] with the rename that moves files, the seam for the tests
/// that make a rename fail.
fn swap_files_with(
    entries: &[(&Path, SwapContent<'_>)],
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<FileSwap, SystemError> {
    debug_assert!(
        entries
            .iter()
            .enumerate()
            .all(|(i, (a, _))| entries[..i].iter().all(|(b, _)| a != b)),
        "each target appears once"
    );
    let mut staged = Vec::with_capacity(entries.len());
    for (target, content) in entries {
        let new = sibling(target, NEW_SUFFIX);
        let result = stage(&new, *content);
        // A failed stage may leave a partial `.new`: it goes with the rest.
        staged.push(new);
        if let Err(e) = result {
            remove_all(&staged);
            return Err(e);
        }
    }

    let mut done = Vec::with_capacity(entries.len());
    for ((target, _), new) in entries.iter().zip(&staged) {
        if let Err(e) = move_into_place(target, new, &mut rename, &mut done) {
            // The swap's own error is the one to report. A failed rollback
            // can leave a target without its file, so it goes to the log.
            if let Err(undo) = restore(&done, &mut rename) {
                log::warn!("could not put the old files back after a failed swap: {undo}");
            }
            remove_all(&staged);
            return Err(e);
        }
    }
    Ok(FileSwap { done })
}

/// Write `content` at `new`, replacing a staged file left by an earlier run.
fn stage(new: &Path, content: SwapContent<'_>) -> Result<(), SystemError> {
    match content {
        SwapContent::Bytes(bytes) => {
            replace_atomically(new, bytes)?;
            make_executable(new)
        }
        SwapContent::Link(points_to) => {
            remove_file(new)?;
            link(points_to, new)
        }
    }
}

#[cfg(unix)]
fn link(points_to: &Path, at: &Path) -> Result<(), SystemError> {
    std::os::unix::fs::symlink(points_to, at).map_err(|e| SystemError::io("link", at, e))
}

#[cfg(not(unix))]
fn link(_points_to: &Path, at: &Path) -> Result<(), SystemError> {
    Err(SystemError::io(
        "link",
        at,
        std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "symbolic links are not used on this system",
        ),
    ))
}

/// Move `target` aside to `<target>.old` (when it exists), then `new` into
/// place. Each finished target is pushed onto `done`, also when only its
/// first rename ran, so that a restore puts it back.
fn move_into_place(
    target: &Path,
    new: &Path,
    rename: &mut impl FnMut(&Path, &Path) -> std::io::Result<()>,
    done: &mut Vec<Swapped>,
) -> Result<(), SystemError> {
    let old = sibling(target, OLD_SUFFIX);
    // A `.old` from an earlier swap. It may refuse to go (on Windows, the
    // `.old` of an executable that still runs). Then the rename below may
    // still replace it, and if that fails too, the `.old` is the cause.
    let stale = remove_file(&old).err();
    let existed = exists(target)?;
    if existed {
        rename(target, &old).map_err(|e| match stale {
            Some(stale) => stale,
            None => SystemError::locked_or_io("swap", target, e),
        })?;
    }
    done.push(Swapped {
        target: target.to_path_buf(),
        existed,
    });
    rename(new, target).map_err(|e| SystemError::locked_or_io("swap", target, e))
}

/// Undo `done` in reverse order. Every target is tried; the first failure is
/// returned.
fn restore(
    done: &[Swapped],
    rename: &mut impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), SystemError> {
    let mut first = None;
    for swapped in done.iter().rev() {
        let result = if swapped.existed {
            let old = sibling(&swapped.target, OLD_SUFFIX);
            rename(&old, &swapped.target)
                .map_err(|e| SystemError::locked_or_io("restore", &swapped.target, e))
        } else {
            remove_file(&swapped.target)
        };
        if let Err(e) = result {
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(()), Err)
}

/// Whether anything (a file or a link, even a broken one) is at `path`.
fn exists(path: &Path) -> Result<bool, SystemError> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(SystemError::io("inspect", path, e)),
    }
}

/// Remove each staged file, best effort.
fn remove_all(paths: &[PathBuf]) {
    for path in paths {
        let _ = remove_file(path);
    }
}

/// `path` with `suffix` appended to its file name: `kimun.exe` becomes
/// `kimun.exe.new`, in the same folder.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::path::{Path, PathBuf};
    use tempfile::TempDir;

    fn old_of(path: &Path) -> PathBuf {
        sibling(path, OLD_SUFFIX)
    }

    fn new_of(path: &Path) -> PathBuf {
        sibling(path, NEW_SUFFIX)
    }

    #[test]
    fn a_swap_replaces_each_target_and_commit_removes_the_old_files() {
        let tmp = TempDir::new().unwrap();
        let (a, b) = (tmp.path().join("kimun-gui"), tmp.path().join("kimun"));
        std::fs::write(&a, b"old gui").unwrap();
        std::fs::write(&b, b"old tui").unwrap();
        let swap = swap_files(&[
            (a.as_path(), SwapContent::Bytes(b"new gui")),
            (b.as_path(), SwapContent::Bytes(b"new tui")),
        ])
        .unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"new gui");
        assert_eq!(std::fs::read(&b).unwrap(), b"new tui");
        assert_eq!(std::fs::read(old_of(&a)).unwrap(), b"old gui");
        assert!(!new_of(&a).exists() && !new_of(&b).exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&b).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111, "the new file is executable");
        }
        swap.commit();
        assert!(!old_of(&a).exists() && !old_of(&b).exists());
        assert_eq!(std::fs::read(&a).unwrap(), b"new gui");
    }

    #[test]
    fn a_swap_creates_a_target_that_did_not_exist() {
        let tmp = TempDir::new().unwrap();
        let a = tmp.path().join("kimun");
        swap_files(&[(a.as_path(), SwapContent::Bytes(b"new"))])
            .unwrap()
            .commit();
        assert_eq!(std::fs::read(&a).unwrap(), b"new");
        assert!(!old_of(&a).exists() && !new_of(&a).exists());
    }

    #[test]
    fn undo_restores_each_old_file_and_removes_a_new_one() {
        let tmp = TempDir::new().unwrap();
        let (a, b) = (tmp.path().join("kimun-gui"), tmp.path().join("kimun"));
        std::fs::write(&a, b"old gui").unwrap();
        let swap = swap_files(&[
            (a.as_path(), SwapContent::Bytes(b"new gui")),
            (b.as_path(), SwapContent::Bytes(b"new tui")),
        ])
        .unwrap();
        swap.undo().unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"old gui");
        assert!(!b.exists(), "a target that was not there is removed");
        assert!(!old_of(&a).exists() && !new_of(&a).exists() && !new_of(&b).exists());
    }

    #[test]
    fn a_failed_second_rename_restores_the_first_target() {
        let tmp = TempDir::new().unwrap();
        let (a, b) = (tmp.path().join("kimun-gui"), tmp.path().join("kimun"));
        std::fs::write(&a, b"old gui").unwrap();
        std::fs::write(&b, b"old tui").unwrap();
        // The second rename that moves a staged file into place fails.
        let into_place = Cell::new(0);
        let err = swap_files_with(
            &[
                (a.as_path(), SwapContent::Bytes(b"new gui")),
                (b.as_path(), SwapContent::Bytes(b"new tui")),
            ],
            |from: &Path, to: &Path| {
                if from.to_string_lossy().ends_with(NEW_SUFFIX) {
                    into_place.set(into_place.get() + 1);
                    if into_place.get() == 2 {
                        return Err(std::io::Error::other("disk gone"));
                    }
                }
                std::fs::rename(from, to)
            },
        )
        .map(|_| ())
        .unwrap_err();
        assert!(err.to_string().contains("disk gone"), "{err}");
        assert_eq!(std::fs::read(&a).unwrap(), b"old gui");
        assert_eq!(std::fs::read(&b).unwrap(), b"old tui");
        for path in [&a, &b] {
            assert!(!old_of(path).exists() && !new_of(path).exists(), "{path:?}");
        }
    }

    #[test]
    fn a_failed_stage_changes_nothing() {
        let tmp = TempDir::new().unwrap();
        let a = tmp.path().join("kimun-gui");
        std::fs::write(&a, b"old gui").unwrap();
        // The second entry's staged file cannot be written: its `.new` name is
        // a directory.
        let b = tmp.path().join("kimun");
        std::fs::create_dir(new_of(&b)).unwrap();
        std::fs::write(new_of(&b).join("inside"), b"x").unwrap();
        let swapped = swap_files(&[
            (a.as_path(), SwapContent::Bytes(b"new gui")),
            (b.as_path(), SwapContent::Bytes(b"new tui")),
        ]);
        assert!(swapped.is_err());
        assert_eq!(std::fs::read(&a).unwrap(), b"old gui");
        assert!(!new_of(&a).exists() && !old_of(&a).exists() && !b.exists());
    }

    #[test]
    fn a_stale_old_file_does_not_stop_the_swap() {
        let tmp = TempDir::new().unwrap();
        let a = tmp.path().join("kimun");
        std::fs::write(&a, b"current").unwrap();
        std::fs::write(old_of(&a), b"from an earlier swap").unwrap();
        let swap = swap_files(&[(a.as_path(), SwapContent::Bytes(b"new"))]).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"new");
        assert_eq!(std::fs::read(old_of(&a)).unwrap(), b"current");
        swap.undo().unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"current");
    }

    #[test]
    fn a_stale_old_file_that_cannot_go_is_the_one_named() {
        let tmp = TempDir::new().unwrap();
        let a = tmp.path().join("kimun");
        std::fs::write(&a, b"current").unwrap();
        // A `.old` that cannot be removed or replaced: a folder with a file
        // in it (on Windows, the `.old` of a running executable).
        std::fs::create_dir(old_of(&a)).unwrap();
        std::fs::write(old_of(&a).join("inside"), b"x").unwrap();
        let err = swap_files(&[(a.as_path(), SwapContent::Bytes(b"new"))])
            .map(|_| ())
            .unwrap_err();
        let old = old_of(&a).to_string_lossy().into_owned();
        assert!(err.to_string().contains(&old), "names {old}: {err}");
        assert_eq!(std::fs::read(&a).unwrap(), b"current");
        assert!(!new_of(&a).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_broken_link_at_the_target_comes_back_on_undo() {
        let tmp = TempDir::new().unwrap();
        let gone = tmp.path().join("Kimun.app-moved-away");
        let link = tmp.path().join("kimun");
        std::os::unix::fs::symlink(&gone, &link).unwrap();
        let swap = swap_files(&[(link.as_path(), SwapContent::Bytes(b"new"))]).unwrap();
        assert_eq!(std::fs::read(&link).unwrap(), b"new");
        swap.undo().unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read_link(&link).unwrap(), gone);
    }

    #[cfg(unix)]
    #[test]
    fn a_target_that_is_a_link_is_replaced_and_its_file_is_untouched() {
        let tmp = TempDir::new().unwrap();
        let real = tmp.path().join("real-kimun");
        std::fs::write(&real, b"the linked file").unwrap();
        let link = tmp.path().join("kimun");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let swap = swap_files(&[(link.as_path(), SwapContent::Bytes(b"new"))]).unwrap();
        assert!(!std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read(&link).unwrap(), b"new");
        assert!(std::fs::symlink_metadata(old_of(&link))
            .unwrap()
            .is_symlink());
        assert_eq!(std::fs::read(&real).unwrap(), b"the linked file");

        swap.undo().unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read_link(&link).unwrap(), real);
        assert_eq!(std::fs::read(&real).unwrap(), b"the linked file");

        // Committed, the old link goes and the file it pointed at stays.
        swap_files(&[(link.as_path(), SwapContent::Bytes(b"new"))])
            .unwrap()
            .commit();
        assert!(std::fs::symlink_metadata(old_of(&link)).is_err());
        assert_eq!(std::fs::read(&real).unwrap(), b"the linked file");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_entry_points_at_the_given_path() {
        let tmp = TempDir::new().unwrap();
        let owned = tmp.path().join("Kimun.app-kimun");
        std::fs::write(&owned, b"owned").unwrap();
        let target = tmp.path().join("kimun");
        std::fs::write(&target, b"script install").unwrap();
        swap_files(&[(target.as_path(), SwapContent::Link(&owned))])
            .unwrap()
            .commit();
        assert_eq!(std::fs::read_link(&target).unwrap(), owned);
        assert_eq!(std::fs::read(&target).unwrap(), b"owned");
        assert!(std::fs::symlink_metadata(new_of(&target)).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_link_entry_is_unsupported_on_windows() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("kimun.exe");
        std::fs::write(&target, b"old").unwrap();
        let err = swap_files(&[(target.as_path(), SwapContent::Link(tmp.path()))])
            .map(|_| ())
            .unwrap_err();
        match err {
            SystemError::Io { source, .. } => {
                assert_eq!(source.kind(), std::io::ErrorKind::Unsupported)
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
    }
}
