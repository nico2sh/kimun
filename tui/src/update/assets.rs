//! The files of one release version, checked.
//!
//! Every installer gets the bytes of a named file of release `V` from
//! [`verified_asset`]: it reads the digest from that release's
//! `checksums-sha256.txt`, fetches the file and returns it only when the two
//! match. Where the files come from is the fetch seam [`AssetSource`]:
//! [`GitHubAssets`] (the release's fixed address) in the apps, and
//! `FolderAssets` (a folder) in tests. The release lookup, which finds `V`,
//! is [`super::provider`]'s and is not here.

use std::io::Read;

use sha2::{Digest, Sha256};

use super::UpdateError;

/// The name of the release's checksums file, in `sha256sum` format.
pub(crate) const CHECKSUMS_ASSET: &str = "checksums-sha256.txt";

/// Upper bound on any single download, guarding against an unbounded read from
/// a rogue redirect or misconfigured asset. A truncated body simply fails the
/// later checksum comparison and is rejected.
pub(crate) const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;

/// Where the files of a release come from. Blocking. It returns unchecked
/// bytes, at most [`MAX_DOWNLOAD_BYTES`]. A file that the release does not
/// have is [`UpdateError::MissingAsset`] with its name.
pub(crate) trait AssetSource: Send + Sync {
    fn fetch(&self, version: &str, asset: &str) -> Result<Vec<u8>, UpdateError>;
}

/// The release's fixed GitHub address ([`super::github::download_url`]).
pub(crate) struct GitHubAssets;

impl AssetSource for GitHubAssets {
    fn fetch(&self, version: &str, asset: &str) -> Result<Vec<u8>, UpdateError> {
        let response = match super::http_get(&super::github::download_url(version, asset)) {
            Ok(response) => response,
            Err(UpdateError::Http(e)) if matches!(*e, ureq::Error::Status(404, _)) => {
                return Err(UpdateError::MissingAsset(asset.to_string()));
            }
            Err(e) => return Err(e),
        };
        let mut buf = Vec::new();
        response
            .into_reader()
            .take(MAX_DOWNLOAD_BYTES)
            .read_to_end(&mut buf)?;
        Ok(buf)
    }
}

/// A folder that holds the files of one release, by their names (the layout
/// of the release build's artifacts folder). It ignores `version`. Tests only.
#[cfg(test)]
pub(crate) struct FolderAssets {
    pub dir: std::path::PathBuf,
}

#[cfg(test)]
impl AssetSource for FolderAssets {
    fn fetch(&self, _version: &str, asset: &str) -> Result<Vec<u8>, UpdateError> {
        let file = match std::fs::File::open(self.dir.join(asset)) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(UpdateError::MissingAsset(asset.to_string()));
            }
            Err(e) => return Err(UpdateError::Io(e)),
        };
        let mut buf = Vec::new();
        file.take(MAX_DOWNLOAD_BYTES).read_to_end(&mut buf)?;
        Ok(buf)
    }
}

/// The bytes of `asset` of release `version`, only when they match the line
/// for `asset` in that release's checksums file. The checksums file comes
/// first, so a file that the release lists no digest for is never fetched.
/// A `version` that is not a plain `X.Y.Z` is [`UpdateError::NoRelease`],
/// before any fetch: it could change the address of both files, and the
/// checksum would then prove nothing. A release without a checksums file is
/// [`UpdateError::ReleaseGone`].
pub(crate) fn verified_asset(
    source: &dyn AssetSource,
    version: &str,
    asset: &str,
) -> Result<Vec<u8>, UpdateError> {
    if super::parse_version(version).is_none() {
        return Err(UpdateError::NoRelease);
    }
    // Every release has a checksums file: without one, release `version` was
    // removed after the check.
    let checksums = match source.fetch(version, CHECKSUMS_ASSET) {
        Err(UpdateError::MissingAsset(name)) if name == CHECKSUMS_ASSET => {
            return Err(UpdateError::ReleaseGone(version.to_string()));
        }
        other => other?,
    };
    let expected = checksum_for(&String::from_utf8_lossy(&checksums), asset)
        .ok_or_else(|| UpdateError::NoChecksum(asset.to_string()))?;
    let bytes = source.fetch(version, asset)?;
    let actual = hex_sha256(&bytes);
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(UpdateError::ChecksumMismatch { expected, actual });
    }
    Ok(bytes)
}

/// Look up the digest for `asset_name` in a `sha256sum`-format file
/// (`<hex>  <filename>` per line).
pub(crate) fn checksum_for(checksums: &str, asset_name: &str) -> Option<String> {
    checksums.lines().find_map(|line| {
        let (digest, name) = line.split_once(char::is_whitespace)?;
        (name.trim() == asset_name).then(|| digest.trim().to_string())
    })
}

/// The lowercase hex SHA-256 of `bytes`.
pub(crate) fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Test helpers that other modules' tests share.
#[cfg(test)]
pub(crate) mod testing {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;

    /// A source that records each fetch and serves `files` by name.
    #[derive(Default)]
    pub(crate) struct Recorded {
        pub files: HashMap<String, Vec<u8>>,
        pub asked: Mutex<Vec<String>>,
    }

    impl Recorded {
        /// The names fetched, in order.
        pub fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl AssetSource for Recorded {
        fn fetch(&self, _version: &str, asset: &str) -> Result<Vec<u8>, UpdateError> {
            self.asked.lock().unwrap().push(asset.to_string());
            self.files
                .get(asset)
                .cloned()
                .ok_or_else(|| UpdateError::MissingAsset(asset.to_string()))
        }
    }

    /// A checksums file with one line for `name` and `bytes`.
    pub(crate) fn checksums_line(name: &str, bytes: &[u8]) -> Vec<u8> {
        format!("{}  {name}\n", hex_sha256(bytes)).into_bytes()
    }

    /// A release with the file `name` and a checksums file with its line.
    pub(crate) fn release_with(name: &str, bytes: &[u8]) -> Recorded {
        let mut files = HashMap::new();
        files.insert(name.to_string(), bytes.to_vec());
        files.insert(CHECKSUMS_ASSET.to_string(), checksums_line(name, bytes));
        Recorded {
            files,
            ..Recorded::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    const NAME: &str = "kimun-1.2.3-linux-x64";

    #[test]
    fn a_file_that_matches_its_checksum_is_returned() {
        let src = release_with(NAME, b"bin");
        assert_eq!(verified_asset(&src, "1.2.3", NAME).unwrap(), b"bin");
        assert_eq!(src.asked(), [CHECKSUMS_ASSET, NAME]);
    }

    #[test]
    fn other_bytes_are_a_checksum_mismatch() {
        let mut src = release_with(NAME, b"bin");
        src.files.insert(NAME.to_string(), b"evil".to_vec());
        assert!(matches!(
            verified_asset(&src, "1.2.3", NAME),
            Err(UpdateError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn no_checksum_line_stops_before_the_file_is_fetched() {
        let mut src = release_with(NAME, b"bin");
        src.files.insert(
            CHECKSUMS_ASSET.to_string(),
            checksums_line("something-else", b"x"),
        );
        assert!(matches!(
            verified_asset(&src, "1.2.3", NAME),
            Err(UpdateError::NoChecksum(name)) if name == NAME
        ));
        assert_eq!(src.asked(), [CHECKSUMS_ASSET]);
    }

    #[test]
    fn a_version_that_is_not_plain_is_refused_before_any_fetch() {
        for v in ["1.2.3/../x", "1.2.3-beta.1", "latest", ""] {
            let src = release_with(NAME, b"bin");
            assert!(
                matches!(verified_asset(&src, v, NAME), Err(UpdateError::NoRelease)),
                "{v}"
            );
            assert!(src.asked().is_empty(), "{v}");
        }
    }

    /// A release removed after the check has no checksums file: say that the
    /// version is gone and what to do, not which file is missing.
    #[test]
    fn a_release_without_a_checksums_file_is_gone() {
        let mut src = release_with(NAME, b"bin");
        src.files.remove(CHECKSUMS_ASSET);
        let err = verified_asset(&src, "1.2.3", NAME).unwrap_err();
        assert!(
            matches!(&err, UpdateError::ReleaseGone(v) if v == "1.2.3"),
            "{err}"
        );
        assert_eq!(
            err.to_string(),
            "release 1.2.3 is no longer available; check for updates again"
        );
        assert_eq!(src.asked(), [CHECKSUMS_ASSET]);
    }

    #[test]
    fn the_folder_source_reads_files_by_name_and_reports_a_missing_one() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.txt"), b"hello").unwrap();
        let src = FolderAssets {
            dir: tmp.path().to_path_buf(),
        };
        assert_eq!(src.fetch("1.2.3", "a.txt").unwrap(), b"hello");
        assert!(matches!(
            src.fetch("1.2.3", "nope"),
            Err(UpdateError::MissingAsset(name)) if name == "nope"
        ));
    }

    #[test]
    fn a_checksum_line_is_found_by_its_exact_name() {
        let sums = "aa  kimun-1.2.3-linux-x64\nbb  kimun-1.2.3-linux-x64.tar.gz\n";
        assert_eq!(
            checksum_for(sums, "kimun-1.2.3-linux-x64").as_deref(),
            Some("aa")
        );
        assert_eq!(
            checksum_for(sums, "kimun-1.2.3-linux-x64.tar.gz").as_deref(),
            Some("bb")
        );
        assert_eq!(checksum_for(sums, "kimun"), None);
    }

    #[test]
    fn the_digest_is_lowercase_hex_sha256() {
        assert_eq!(
            hex_sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
