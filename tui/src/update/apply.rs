//! Self-update: download the raw binary, verify its checksum, and swap the
//! running executable in place. Blocking (ureq) — call on `spawn_blocking`.
//! The release ships a raw, uncompressed binary asset precisely so this step
//! never has to decompress anything.

use std::io::Read;

use sha2::{Digest, Sha256};

use super::UpdateError;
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
