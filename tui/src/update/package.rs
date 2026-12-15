//! The desktop package of a release: the archive that holds the desktop app
//! and the terminal app of the same version (design/adr/0080).
//!
//! One download gives both binaries, so an update can never leave the two
//! apps at different versions. The package comes from
//! `super::assets::verified_asset` (the release's files, checked against its
//! `checksums-sha256.txt`) and is read in memory: a `.tar.gz` on Linux and macOS, a `.zip` on Windows. No
//! program is started and nothing is unpacked to disk.
//!
//! Blocking (ureq): call it on the blocking pool.

use std::io::Read;
use std::path::{Component, Path};

use super::UpdateError;
use super::assets::{AssetSource, MAX_DOWNLOAD_BYTES, verified_asset};
use super::platform::{self, Product};

/// The two binaries of a desktop package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Package {
    /// The desktop app, `kimun-gui[.exe]`.
    pub desktop: Vec<u8>,
    /// The terminal app, `kimun[.exe]`. `None`: the package was released
    /// before the desktop package carried it.
    pub terminal: Option<Vec<u8>>,
}

/// Download the desktop package of `version` for this platform, check it
/// against the release's `checksums-sha256.txt`, and read both binaries.
/// The address is fixed by tag, so any released version can be fetched,
/// not only the latest one. A `version` that is not a plain `X.Y.Z` is
/// [`UpdateError::NoRelease`], before anything is downloaded: it could change
/// the address of both files, and the checksum would then prove nothing.
pub(crate) fn download_package(
    source: &dyn AssetSource,
    version: &str,
) -> Result<Package, UpdateError> {
    if super::parse_version(version).is_none() {
        return Err(UpdateError::NoRelease);
    }
    let name = platform::package_asset_name(version).ok_or(UpdateError::UnsupportedPlatform)?;
    let bytes = verified_asset(source, version, &name)?;
    read_package(&bytes)
}

/// Read the two binaries from a package `archive`. Only entries at the
/// archive's root count (a leading `./` is allowed), each at most
/// `MAX_DOWNLOAD_BYTES`. No desktop app is [`UpdateError::BadPackage`].
pub(crate) fn read_package(archive: &[u8]) -> Result<Package, UpdateError> {
    let desktop_name = Product::Desktop.exe_name();
    let terminal_name = Product::Terminal.exe_name();
    let mut desktop = None;
    let mut terminal = None;
    for_each_root_file(archive, &mut |name, reader| {
        let slot = if name == desktop_name {
            &mut desktop
        } else if name == terminal_name {
            &mut terminal
        } else {
            return Ok(());
        };
        *slot = Some(read_capped(reader, name)?);
        Ok(())
    })?;
    Ok(Package {
        desktop: desktop.ok_or_else(|| bad(format!("it holds no {desktop_name}")))?,
        terminal,
    })
}

fn bad(reason: impl Into<String>) -> UpdateError {
    UpdateError::BadPackage(reason.into())
}

/// The name of a root entry (`kimun`, `./kimun`), or `None` for anything in a
/// folder.
fn root_name(path: &Path) -> Option<&str> {
    let mut parts = path
        .components()
        .filter(|c| !matches!(c, Component::CurDir));
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(name)), None) => name.to_str(),
        _ => None,
    }
}

/// The whole entry, or an error when it is larger than any download may be.
fn read_capped(reader: &mut dyn Read, name: &str) -> Result<Vec<u8>, UpdateError> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_DOWNLOAD_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| bad(format!("cannot read {name}: {e}")))?;
    if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
        return Err(bad(format!("{name} is too large")));
    }
    Ok(bytes)
}

/// Call `visit` with the name and the contents of each regular file at the
/// root of a `.tar.gz` `archive`.
#[cfg(not(windows))]
fn for_each_root_file(
    archive: &[u8],
    visit: &mut dyn FnMut(&str, &mut dyn Read) -> Result<(), UpdateError>,
) -> Result<(), UpdateError> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    let entries = tar.entries().map_err(|e| bad(e.to_string()))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| bad(e.to_string()))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().map_err(|e| bad(e.to_string()))?.into_owned();
        if let Some(name) = root_name(&path) {
            let name = name.to_string();
            visit(&name, &mut entry)?;
        }
    }
    Ok(())
}

/// Call `visit` with the name and the contents of each file at the root of a
/// `.zip` `archive`.
#[cfg(windows)]
fn for_each_root_file(
    archive: &[u8],
    visit: &mut dyn FnMut(&str, &mut dyn Read) -> Result<(), UpdateError>,
) -> Result<(), UpdateError> {
    let mut zip =
        zip::ZipArchive::new(std::io::Cursor::new(archive)).map_err(|e| bad(e.to_string()))?;
    for index in 0..zip.len() {
        let mut file = zip.by_index(index).map_err(|e| bad(e.to_string()))?;
        if !file.is_file() {
            continue;
        }
        // The stored name as a relative path. `enclosed_name` refuses an
        // absolute one or one with `..`.
        let Some(path) = file.enclosed_name() else {
            continue;
        };
        if let Some(name) = root_name(&path) {
            let name = name.to_string();
            visit(&name, &mut file)?;
        }
    }
    Ok(())
}

/// Test helpers that other modules' tests share: a package archive in the
/// release's format.
#[cfg(test)]
pub(crate) mod testing {
    /// An archive in the release's format with `entries` (path, bytes).
    #[cfg(not(windows))]
    pub(crate) fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use flate2::Compression;
        use flate2::write::GzEncoder;
        let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for (path, bytes) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append_data(&mut header, path, *bytes).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    #[cfg(windows)]
    pub(crate) fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write as _;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (path, bytes) in entries {
            zip.start_file(*path, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// The release's names: `./` first on Unix, as `tar -C dir .` writes them.
    pub(crate) fn root(name: &str) -> String {
        let name = crate::update::platform::exe_name_for(kimun_core::system::HOST, name);
        if cfg!(windows) {
            name
        } else {
            format!("./{name}")
        }
    }

    /// A release folder with the desktop package of `version` holding
    /// `kimun-gui` and `kimun` with these bytes, and its checksums file.
    /// With `bad_sum`, the checksums line is for other bytes.
    pub(crate) fn package_release(
        dir: &std::path::Path,
        version: &str,
        gui: &[u8],
        tui: &[u8],
        bad_sum: bool,
    ) {
        let name = super::platform::package_asset_name(version).unwrap();
        let bytes = archive(&[(&root("kimun-gui"), gui), (&root("kimun"), tui)]);
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(&name), &bytes).unwrap();
        let summed: &[u8] = if bad_sum { b"other" } else { &bytes };
        std::fs::write(
            dir.join(crate::update::assets::CHECKSUMS_ASSET),
            crate::update::assets::testing::checksums_line(&name, summed),
        )
        .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{archive, root};
    use super::*;

    #[test]
    fn a_package_gives_both_binaries() {
        let bytes = archive(&[
            (&root("kimun-gui"), b"desktop"),
            (&root("kimun"), b"terminal"),
            ("./share/applications/kimun.desktop", b"[Desktop Entry]"),
        ]);
        let package = read_package(&bytes).unwrap();
        assert_eq!(package.desktop, b"desktop");
        assert_eq!(package.terminal.as_deref(), Some(&b"terminal"[..]));
    }

    #[test]
    fn a_package_without_the_terminal_app_gives_none() {
        let bytes = archive(&[(&root("kimun-gui"), b"desktop")]);
        let package = read_package(&bytes).unwrap();
        assert_eq!(package.desktop, b"desktop");
        assert_eq!(package.terminal, None);
    }

    #[test]
    fn a_package_without_the_desktop_app_is_bad() {
        let bytes = archive(&[(&root("kimun"), b"terminal")]);
        let err = read_package(&bytes).map(|_| ()).unwrap_err();
        assert!(matches!(err, UpdateError::BadPackage(_)), "{err}");
        assert!(
            err.to_string()
                .starts_with("the desktop package is damaged: "),
            "{err}"
        );
        // Not an archive at all.
        let err = read_package(b"not an archive").map(|_| ()).unwrap_err();
        assert!(matches!(err, UpdateError::BadPackage(_)), "{err}");
    }

    #[test]
    fn a_version_that_is_not_plain_is_refused_before_any_download() {
        // Each of these would change the download address. None reaches the
        // network: the check comes first.
        for version in ["1.2.3/../../evil", "1.2.3?x=1", "1.2.3#x", "", "latest"] {
            let src = crate::update::assets::testing::Recorded::default();
            let err = download_package(&src, version).map(|_| ()).unwrap_err();
            assert!(matches!(err, UpdateError::NoRelease), "{version:?}: {err}");
            assert!(src.asked().is_empty(), "{version:?}");
        }
    }

    #[test]
    fn an_entry_in_a_subfolder_is_not_a_binary() {
        let name = Product::Terminal.exe_name();
        let bytes = archive(&[
            (&root("kimun-gui"), b"desktop"),
            (&format!("share/{name}"), b"not the terminal app"),
        ]);
        assert_eq!(read_package(&bytes).unwrap().terminal, None);
    }
}
