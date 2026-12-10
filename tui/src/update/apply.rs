//! Self-update: download the raw binary, verify its checksum, and swap the
//! running executable in place. Blocking (ureq) — call on `spawn_blocking`.
//! The release ships a raw, uncompressed binary asset precisely so this step
//! never has to decompress anything.
//!
//! A desktop app outside a macOS bundle updates from its package instead
//! ([`apply_package`], design/adr/0080): one download holds both apps, so the
//! terminal app that comes with it changes in the same step.

use std::io::Read;

use sha2::{Digest, Sha256};

use std::path::{Path, PathBuf};

use super::UpdateError;
use super::channel::{InstallChannel, MarkerInfo, read_marker};
use super::package::Package;
use super::platform::{self, Product};
use super::provider::{Asset, LatestRelease};

pub(super) const CHECKSUMS_ASSET: &str = "checksums-sha256.txt";

/// Download the raw binary for `latest`, verify it against
/// `checksums-sha256.txt`, and replace the currently running executable.
///
/// `product` names whose binary to fetch: an app only ever replaces itself with
/// its own asset (the terminal app's asset swapped into the desktop app would
/// turn it into the other app).
///
/// The caller must ensure self-update is permitted for the install channel; the
/// channel gate lives in [`super::InstallChannel`], not here.
pub fn self_update(latest: &LatestRelease, product: Product) -> Result<(), UpdateError> {
    let asset_name = platform::binary_asset_name(product, &latest.version)
        .ok_or(UpdateError::UnsupportedPlatform)?;
    let bytes = download_verified(latest, &asset_name)?;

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
    let package = super::download_package(version)?;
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
        let kimun = dir.join(kimun_core::system::exe_name_for(
            kimun_core::system::HOST,
            Product::Terminal.stem(),
        ));
        if kimun.is_file() {
            entries.push((kimun, terminal.clone()));
        }
    }
    entries
}

/// Download the asset `asset_name` of `latest` and check it against its
/// digest (the manifest's, else `checksums-sha256.txt`). The bytes are only
/// returned when they match: nothing unverified leaves this function.
pub fn download_verified(latest: &LatestRelease, asset_name: &str) -> Result<Vec<u8>, UpdateError> {
    let asset = latest
        .asset(asset_name)
        .ok_or_else(|| UpdateError::MissingAsset(asset_name.to_string()))?;

    // Resolve the expected digest before downloading the (larger) file.
    let expected = expected_digest(latest, asset, download_bytes)?;

    let bytes = download_bytes(&asset.url)?;
    let actual = hex_sha256(&bytes);
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(UpdateError::ChecksumMismatch { expected, actual });
    }
    Ok(bytes)
}

/// The digest `binary_asset` must have: the one the provider already knows (the release
/// manifest lists it), else the one in the release's `checksums-sha256.txt`, which is
/// fetched with `download`.
fn expected_digest(
    latest: &LatestRelease,
    binary_asset: &Asset,
    download: impl FnOnce(&str) -> Result<Vec<u8>, UpdateError>,
) -> Result<String, UpdateError> {
    if let Some(digest) = &binary_asset.sha256 {
        return Ok(digest.clone());
    }
    let checksums_asset = latest
        .asset(CHECKSUMS_ASSET)
        .ok_or_else(|| UpdateError::MissingAsset(CHECKSUMS_ASSET.to_string()))?;
    let checksums_bytes = download(&checksums_asset.url)?;
    let checksums = String::from_utf8_lossy(&checksums_bytes);
    checksum_for(&checksums, &binary_asset.name)
        .ok_or_else(|| UpdateError::NoChecksum(binary_asset.name.clone()))
}

/// Upper bound on any single download, guarding against an unbounded read from
/// a rogue redirect or misconfigured asset. A truncated body simply fails the
/// later checksum comparison and is rejected.
pub(super) const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;

pub(super) fn download_bytes(url: &str) -> Result<Vec<u8>, UpdateError> {
    let mut buf = Vec::new();
    super::http_get(url)?
        .into_reader()
        .take(MAX_DOWNLOAD_BYTES)
        .read_to_end(&mut buf)?;
    Ok(buf)
}

/// Look up the digest for `asset_name` in a `sha256sum`-format file
/// (`<hex>  <filename>` per line).
pub(super) fn checksum_for(checksums: &str, asset_name: &str) -> Option<String> {
    checksums.lines().find_map(|line| {
        let (digest, name) = line.split_once(char::is_whitespace)?;
        (name.trim() == asset_name).then(|| digest.trim().to_string())
    })
}

pub(super) fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12";

    fn asset(name: &str, sha256: Option<&str>) -> Asset {
        Asset {
            name: name.to_string(),
            url: format!("https://dl.example/{name}"),
            sha256: sha256.map(str::to_string),
        }
    }

    fn release(assets: Vec<Asset>) -> LatestRelease {
        LatestRelease {
            version: "1.2.3".to_string(),
            assets,
        }
    }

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

    #[test]
    fn a_digest_the_provider_knows_is_used_without_any_download() {
        let bin = asset("kimun-1.2.3-linux-x64", Some(HASH));
        let latest = release(vec![bin.clone()]);
        let got = expected_digest(&latest, &bin, |_| panic!("nothing should be downloaded"));
        assert_eq!(got.unwrap(), HASH);
    }

    #[test]
    fn without_one_it_reads_the_checksums_file() {
        let bin = asset("kimun-1.2.3-linux-x64", None);
        let sums = asset(CHECKSUMS_ASSET, None);
        let latest = release(vec![bin.clone(), sums]);
        let got = expected_digest(&latest, &bin, |url| {
            assert_eq!(url, "https://dl.example/checksums-sha256.txt");
            Ok(format!("{HASH}  kimun-1.2.3-linux-x64\nffff  other\n").into_bytes())
        });
        assert_eq!(got.unwrap(), HASH);
    }

    #[test]
    fn no_known_digest_and_no_checksums_file_is_a_missing_asset() {
        let bin = asset("kimun-1.2.3-linux-x64", None);
        let latest = release(vec![bin.clone()]);
        let got = expected_digest(&latest, &bin, |_| panic!("no checksums asset to download"));
        assert!(matches!(got, Err(UpdateError::MissingAsset(n)) if n == CHECKSUMS_ASSET));
    }

    #[test]
    fn a_checksums_file_without_the_binary_is_no_checksum() {
        let bin = asset("kimun-1.2.3-linux-x64", None);
        let latest = release(vec![bin.clone(), asset(CHECKSUMS_ASSET, None)]);
        let got = expected_digest(&latest, &bin, |_| Ok(b"ffff  something-else\n".to_vec()));
        assert!(matches!(got, Err(UpdateError::NoChecksum(n)) if n == "kimun-1.2.3-linux-x64"));
    }
}
