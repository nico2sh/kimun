//! Self-update: download the raw binary of release `V` through
//! `super::assets::verified_asset` (checked against that release's
//! `checksums-sha256.txt`), and swap the running executable in place. Blocking (ureq) — call on `spawn_blocking`.
//! The release ships a raw, uncompressed binary asset precisely so this step
//! never has to decompress anything.
//!
//! A desktop app outside a macOS bundle updates from its package instead
//! ([`apply_package`], design/adr/0080): one download holds both apps, so the
//! terminal app that comes with it changes in the same step.

use std::path::{Path, PathBuf};

use super::UpdateError;
use super::assets::{AssetSource, verified_asset};
use super::channel::{InstallChannel, MarkerInfo, read_marker};
use super::package::Package;
use super::platform::{self, Product};

/// Download the raw binary of release `version`, verify it against that
/// release's `checksums-sha256.txt` ([`binary_bytes`]), and replace the
/// currently running executable.
///
/// `product` names whose binary to fetch: an app only ever replaces itself with
/// its own asset (the terminal app's asset swapped into the desktop app would
/// turn it into the other app).
///
/// The caller must ensure that the install route is
/// [`super::InstallRoute::ReplaceBinary`]: the gate lives there, not here.
pub fn self_update(version: &str, product: Product) -> Result<(), UpdateError> {
    // The name comes back from the check: it names the staging file, so it
    // must never be built from an unchecked `version`.
    let (asset_name, bytes) = binary_bytes(&super::assets(), version, product)?;

    // Stage the verified binary next to the target so the swap is same-volume,
    // then let self-replace perform the cross-platform live-exe replacement.
    let exe = std::env::current_exe()?;
    let dir = exe.parent().unwrap_or_else(|| std::path::Path::new("."));
    let staged = dir.join(format!(".{asset_name}.new"));
    kimun_core::system::replace_atomically(&staged, &bytes)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    kimun_core::system::make_executable(&staged)
        .map_err(|e| std::io::Error::other(e.to_string()))?;

    let result = self_replace::self_replace(&staged).map_err(UpdateError::Replace);
    // Clean up the staging file regardless of outcome.
    let _ = kimun_core::system::remove_file(&staged);
    result
}

/// Update the desktop app at `desktop_exe` to the release `version` from its
/// desktop package, and the terminal app that comes with it in the same swap
/// (`package_entries`). `config_dir` holds the install marker. Both files
/// change or neither does. The running executable is renamed aside, which
/// every platform allows, and the new one runs from the next start.
pub fn apply_package(
    version: &str,
    desktop_exe: &Path,
    config_dir: &Path,
) -> Result<(), UpdateError> {
    apply_package_with(&super::assets(), version, desktop_exe, config_dir)
}

/// [`apply_package`], with the release files from `source`.
pub(crate) fn apply_package_with(
    source: &dyn AssetSource,
    version: &str,
    desktop_exe: &Path,
    config_dir: &Path,
) -> Result<(), UpdateError> {
    let package = super::download_package(source, version)?;
    // Replace the real file, not a link to it.
    let exe = kimun_core::SystemPath::canonical(desktop_exe)
        .map(kimun_core::SystemPath::into_path_buf)
        .map_err(|e| UpdateError::Replace(std::io::Error::other(e)))?;
    let entries = package_entries(&package, &exe, read_marker(config_dir).as_ref());
    let swap_entries: Vec<_> = entries
        .iter()
        .map(|(path, bytes)| {
            (
                path.as_path(),
                kimun_core::system::SwapContent::Bytes(bytes),
            )
        })
        .collect();
    kimun_core::system::swap_files(&swap_entries)
        .map_err(|e| UpdateError::Replace(std::io::Error::other(e)))?
        .commit();
    Ok(())
}

/// What a package update replaces: always the desktop app, and the terminal
/// app next to it only when it comes with the desktop app. That needs a
/// `desktop` marker whose folder is the desktop app's, a `kimun` there, and a
/// package that carries one. Anything else (a `script` terminal app in the
/// same folder, a marker for another folder) is left alone.
pub(crate) fn package_entries(
    package: &Package,
    desktop_exe: &Path,
    marker: Option<&MarkerInfo>,
) -> Vec<(PathBuf, Vec<u8>)> {
    let mut entries = vec![(desktop_exe.to_path_buf(), package.desktop.clone())];
    let dir = desktop_exe.parent();
    let owned_here = marker.is_some_and(|m| {
        m.channel == Some(InstallChannel::Desktop)
            && m.install_dir
                .as_deref()
                .zip(dir)
                .is_some_and(|(marked, dir)| kimun_core::system::same_place(marked, dir))
    });
    if let (true, Some(dir), Some(terminal)) = (owned_here, dir, &package.terminal) {
        let kimun = dir.join(Product::Terminal.exe_name());
        if kimun.is_file() {
            entries.push((kimun, terminal.clone()));
        }
    }
    entries
}

/// The checked raw binary of `product` of release `version`, from `source`
/// ([`verified_asset`]), with its asset name. A `version` that is not a plain
/// `X.Y.Z` is [`UpdateError::NoRelease`] before the name is built, because
/// the caller names a file with it.
pub(crate) fn binary_bytes(
    source: &dyn AssetSource,
    version: &str,
    product: Product,
) -> Result<(String, Vec<u8>), UpdateError> {
    if super::parse_version(version).is_none() {
        return Err(UpdateError::NoRelease);
    }
    let name =
        platform::binary_asset_name(product, version).ok_or(UpdateError::UnsupportedPlatform)?;
    let bytes = verified_asset(source, version, &name)?;
    Ok((name, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- The desktop package (`package_entries`) ----------------------------

    use crate::update::InstallChannel;
    use crate::update::channel::MarkerInfo;
    use crate::update::package::Package;
    use std::path::{Path, PathBuf};

    fn exe(stem: &str) -> String {
        kimun_core::system::exe_name_for(kimun_core::system::HOST, stem)
    }

    /// A folder holding the desktop app and, when `with_kimun`, a terminal app.
    fn install_dir(with_kimun: bool) -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let gui = tmp.path().join(exe("kimun-gui"));
        std::fs::write(&gui, b"old gui").unwrap();
        if with_kimun {
            std::fs::write(tmp.path().join(exe("kimun")), b"old tui").unwrap();
        }
        (tmp, gui)
    }

    fn package(terminal: bool) -> Package {
        Package {
            desktop: b"new gui".to_vec(),
            terminal: terminal.then(|| b"new tui".to_vec()),
        }
    }

    fn marker(channel: InstallChannel, dir: &Path) -> MarkerInfo {
        MarkerInfo {
            channel: Some(channel),
            install_dir: Some(dir.to_path_buf()),
        }
    }

    fn only_desktop(gui: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        vec![(gui.to_path_buf(), b"new gui".to_vec())]
    }

    #[test]
    fn only_the_desktop_app_is_replaced_without_a_desktop_marker() {
        let (tmp, gui) = install_dir(true);
        assert_eq!(
            package_entries(&package(true), &gui, None),
            only_desktop(&gui)
        );
        let script = marker(InstallChannel::Script, tmp.path());
        assert_eq!(
            package_entries(&package(true), &gui, Some(&script)),
            only_desktop(&gui)
        );
    }

    #[test]
    fn both_apps_are_replaced_with_a_desktop_marker_for_this_dir() {
        let (tmp, gui) = install_dir(true);
        let desktop = marker(InstallChannel::Desktop, tmp.path());
        assert_eq!(
            package_entries(&package(true), &gui, Some(&desktop)),
            vec![
                (gui.clone(), b"new gui".to_vec()),
                (tmp.path().join(exe("kimun")), b"new tui".to_vec()),
            ]
        );
    }

    #[test]
    fn a_desktop_marker_for_another_dir_replaces_only_the_desktop_app() {
        let (_tmp, gui) = install_dir(true);
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join(exe("kimun")), b"elsewhere").unwrap();
        let desktop = marker(InstallChannel::Desktop, other.path());
        assert_eq!(
            package_entries(&package(true), &gui, Some(&desktop)),
            only_desktop(&gui)
        );
    }

    #[test]
    fn a_desktop_marker_without_kimun_in_the_dir_replaces_only_the_desktop_app() {
        let (tmp, gui) = install_dir(false);
        let desktop = marker(InstallChannel::Desktop, tmp.path());
        assert_eq!(
            package_entries(&package(true), &gui, Some(&desktop)),
            only_desktop(&gui)
        );
    }

    #[test]
    fn a_package_without_the_terminal_app_replaces_only_the_desktop_app() {
        let (tmp, gui) = install_dir(true);
        let desktop = marker(InstallChannel::Desktop, tmp.path());
        assert_eq!(
            package_entries(&package(false), &gui, Some(&desktop)),
            only_desktop(&gui)
        );
    }

    // ---- The package update (`apply_package_with`) --------------------------

    use crate::update::assets::FolderAssets;
    use crate::update::package::testing::package_release;

    /// `tmp/release` with the package of 1.2.3, `tmp/bin` with the old apps,
    /// and a `desktop` marker in `tmp/config` that names `tmp/bin`.
    fn package_update(bad_sum: bool) -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        package_release(
            &tmp.path().join("release"),
            "1.2.3",
            b"gui-2",
            b"tui-2",
            bad_sum,
        );
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let gui = bin.join(exe("kimun-gui"));
        let tui = bin.join(exe("kimun"));
        std::fs::write(&gui, b"gui-1").unwrap();
        std::fs::write(&tui, b"tui-1").unwrap();
        let config = tmp.path().join("config");
        std::fs::create_dir_all(&config).unwrap();
        crate::update::channel::write_desktop_marker(&config, &bin, "1.2.2").unwrap();
        (tmp, gui, tui, config)
    }

    fn source(tmp: &tempfile::TempDir) -> FolderAssets {
        FolderAssets {
            dir: tmp.path().join("release"),
        }
    }

    #[test]
    fn a_package_update_replaces_the_desktop_app_and_the_owned_terminal_app() {
        let (tmp, gui, tui, config) = package_update(false);
        apply_package_with(&source(&tmp), "1.2.3", &gui, &config).unwrap();
        assert_eq!(std::fs::read(&gui).unwrap(), b"gui-2");
        assert_eq!(std::fs::read(&tui).unwrap(), b"tui-2");
    }

    #[test]
    fn a_package_with_a_bad_checksum_changes_nothing() {
        let (tmp, gui, tui, config) = package_update(true);
        let err = apply_package_with(&source(&tmp), "1.2.3", &gui, &config).unwrap_err();
        assert!(matches!(err, UpdateError::ChecksumMismatch { .. }), "{err}");
        assert_eq!(std::fs::read(&gui).unwrap(), b"gui-1");
        assert_eq!(std::fs::read(&tui).unwrap(), b"tui-1");
    }

    #[cfg(unix)]
    #[test]
    fn a_package_update_that_cannot_write_keeps_both_old_files() {
        use std::os::unix::fs::PermissionsExt as _;
        let (tmp, gui, tui, config) = package_update(false);
        let bin = gui.parent().unwrap().to_path_buf();
        let mut perms = std::fs::metadata(&bin).unwrap().permissions();
        perms.set_mode(0o555);
        std::fs::set_permissions(&bin, perms.clone()).unwrap();
        let result = apply_package_with(&source(&tmp), "1.2.3", &gui, &config);
        perms.set_mode(0o755);
        std::fs::set_permissions(&bin, perms).unwrap();
        let root = std::process::Command::new("id")
            .arg("-u")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0");
        // Running as root writes anywhere: only assert when the mode held.
        if !root {
            assert!(result.is_err());
            assert_eq!(std::fs::read(&gui).unwrap(), b"gui-1");
            assert_eq!(std::fs::read(&tui).unwrap(), b"tui-1");
        }
    }

    // ---- The raw binary (`binary_bytes`) ------------------------------------

    #[test]
    fn the_raw_binary_is_the_one_of_the_version_asked_for() {
        let tmp = tempfile::tempdir().unwrap();
        let Some(name) = platform::binary_asset_name(Product::Terminal, "1.2.3") else {
            return; // no release build for this platform
        };
        std::fs::write(tmp.path().join(&name), b"kimun-1.2.3").unwrap();
        std::fs::write(
            tmp.path().join(crate::update::assets::CHECKSUMS_ASSET),
            crate::update::assets::testing::checksums_line(&name, b"kimun-1.2.3"),
        )
        .unwrap();
        let src = FolderAssets {
            dir: tmp.path().to_path_buf(),
        };
        assert_eq!(
            binary_bytes(&src, "1.2.3", Product::Terminal).unwrap(),
            (name, b"kimun-1.2.3".to_vec())
        );
        // A newer version names another file, which this release's checksums
        // file does not list. The folder source ignores the version: the
        // address test in `github.rs` pins the version for GitHub.
        assert!(matches!(
            binary_bytes(&src, "1.2.4", Product::Terminal),
            Err(UpdateError::NoChecksum(_))
        ));
    }

    /// The staging file is named after the asset: a `version` with `../` must
    /// stop before any name is built or any file is fetched.
    #[test]
    fn a_version_that_is_not_plain_gives_no_binary_name() {
        let src = crate::update::assets::testing::Recorded::default();
        for v in ["1.2.3/../../x", "../1.2.3", "1.2.3-beta.1"] {
            assert!(
                matches!(
                    binary_bytes(&src, v, Product::Terminal),
                    Err(UpdateError::NoRelease)
                ),
                "{v}"
            );
        }
        assert!(src.asked().is_empty());
    }
}
