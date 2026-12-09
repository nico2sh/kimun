//! One parent folder for the temp folders of every test, swept of old ones.
//!
//! Some test helpers keep their folder on purpose: the caller holds a vault,
//! not a `TempDir`, and a background index can still write into the folder
//! when a `TempDir` drops. `/tmp` does not clear itself on every system, so
//! those folders piled up until the quota stopped every test run.
//!
//! Callers make their folder with `tempfile::Builder::tempdir_in(root())`.
//! This file needs only `std`, so the `test-support` feature adds no
//! dependency. Each test process sweeps the parent once, at its first call:
//! entries older than [`SWEEP_AGE`] go. A run in another process stays, because its folders
//! are younger than that.
//!
//! The terminal crate compiles this file in its unit tests, and the desktop
//! crate reaches it through the `test-support` feature. The terminal crate's
//! integration tests include the same file by path, because they build the
//! library without that feature.

#![cfg(any(test, feature = "test-support"))]

use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, SystemTime};

/// Test folders older than this are swept. Long enough that no test of a
/// run still in progress loses its folder.
pub const SWEEP_AGE: Duration = Duration::from_secs(6 * 60 * 60);

/// The parent of every test temp folder: `kimun-tests` in the system temp
/// folder. The first call in a process creates it and sweeps it.
pub fn root() -> PathBuf {
    static SWEEP: Once = Once::new();
    let root = std::env::temp_dir().join("kimun-tests");
    SWEEP.call_once(|| {
        let _ = std::fs::create_dir_all(&root);
        sweep(&root, SystemTime::now(), SWEEP_AGE);
    });
    root
}

/// Delete the entries of `root` last changed more than `max_age` before
/// `now`. Errors are ignored: another test process can sweep the same entry
/// at the same time, and a folder that stays is swept by the next run.
fn sweep(root: &Path, now: SystemTime, max_age: Duration) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > max_age);
        if !old {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            let _ = std::fs::remove_dir_all(&path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sweep_keeps_a_fresh_entry_and_removes_an_old_one() {
        let parent = tempfile::tempdir().unwrap();
        let folder = parent.path().join("kimun_a_test_x");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("kimun.sqlite"), "").unwrap();
        let file = parent.path().join("stray");
        std::fs::write(&file, "").unwrap();

        sweep(parent.path(), SystemTime::now(), SWEEP_AGE);
        assert!(folder.exists() && file.exists(), "a fresh entry stays");

        let later = SystemTime::now() + SWEEP_AGE + Duration::from_secs(60);
        sweep(parent.path(), later, SWEEP_AGE);
        assert!(!folder.exists(), "an old folder goes, with its files");
        assert!(!file.exists(), "an old file goes");
    }

    #[test]
    fn a_missing_root_is_not_an_error() {
        let parent = tempfile::tempdir().unwrap();
        sweep(&parent.path().join("absent"), SystemTime::now(), SWEEP_AGE);
    }

    #[test]
    fn the_root_exists_after_the_first_call() {
        assert!(root().is_dir());
    }
}
