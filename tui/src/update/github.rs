//! GitHub releases [`ReleaseProvider`]. Blocking (ureq) — call on the blocking
//! pool. Maps GitHub's JSON onto the provider-agnostic [`LatestRelease`].

use serde::Deserialize;

use super::UpdateError;
use super::provider::{Asset, LatestRelease, ReleaseProvider};

const RELEASES_API: &str = "https://api.github.com/repos/nico2sh/kimun/releases?per_page=100";
const RELEASES_PAGE: &str = "https://github.com/nico2sh/kimun/releases";
const TAG_PREFIX: &str = "kimun-notes-v";

/// The fixed download address of the asset `asset` of the release `version`:
/// any released version, not only the latest. The caller makes sure that
/// `version` is a plain `X.Y.Z`, so it cannot change the path.
pub(super) fn download_url(version: &str, asset: &str) -> String {
    format!("{RELEASES_PAGE}/download/{TAG_PREFIX}{version}/{asset}")
}

/// GitHub-side JSON shapes (private — never leak past this module).
#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

/// Resolves releases from the GitHub REST API.
#[derive(Debug, Default, Clone, Copy)]
pub struct GitHubProvider;

impl ReleaseProvider for GitHubProvider {
    /// Fetch the newest stable app release.
    ///
    /// `/releases/latest` is deliberately **not** used: this repo interleaves
    /// `kimun_core-v*` library releases with `kimun-notes-v*` app releases, and
    /// "latest" is the newest of either — frequently a core release with no
    /// binaries. Instead the releases list (newest-first) is
    /// scanned for the first `kimun-notes-v*` tag with no pre-release suffix.
    ///
    /// Pre-release status is determined by the **tag hyphen** (e.g.
    /// `…-v0.18.0-beta.1`), not GitHub's `prerelease` boolean: that flag is
    /// unreliable here — release-plz marks some plain stable releases (0.17.0,
    /// 0.18.0) as prerelease — and the tag convention is the project's actual
    /// policy, shared with `install.sh`.
    fn latest_stable(&self) -> Result<LatestRelease, UpdateError> {
        let body = super::http_get(RELEASES_API)?.into_string()?;
        let releases: Vec<GhRelease> = serde_json::from_str(&body)?;

        releases
            .into_iter()
            .find_map(|release| {
                let version = release.tag_name.strip_prefix(TAG_PREFIX)?;
                // Skip pre-releases: a hyphenated semver suffix on the tag.
                if version.contains('-') {
                    return None;
                }
                Some(LatestRelease {
                    version: version.to_string(),
                    assets: release
                        .assets
                        .into_iter()
                        .map(|a| Asset {
                            name: a.name,
                            url: a.browser_download_url,
                            sha256: None,
                        })
                        .collect(),
                })
            })
            .ok_or(UpdateError::NoRelease)
    }

    fn releases_url(&self) -> &'static str {
        RELEASES_PAGE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The address names the version's tag, so `GitHubAssets` fetches the
    /// files of the version asked for, never the newest release's.
    #[test]
    fn the_download_address_names_the_version_tag_and_the_asset() {
        assert_eq!(
            download_url("1.2.3", "kimun-1.2.3-linux-x64"),
            "https://github.com/nico2sh/kimun/releases/download/kimun-notes-v1.2.3/kimun-1.2.3-linux-x64"
        );
        assert_eq!(
            download_url("1.2.3", "checksums-sha256.txt"),
            "https://github.com/nico2sh/kimun/releases/download/kimun-notes-v1.2.3/checksums-sha256.txt"
        );
    }
}
