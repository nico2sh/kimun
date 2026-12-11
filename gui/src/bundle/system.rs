//! The real bundle installer (ADR-0056): installs the version that the user
//! saw over the bundle that the install route names. The image comes from
//! `kimun_notes::update::download_asset`, checked against that release's
//! checksums file.
//!
//! Compiled under `cfg(test)` on every platform so its glue is type-checked
//! off macOS; only macOS builds call it ([`installer`]).

// Only the macOS installer calls this; the unit tests build it without the app.
#![cfg_attr(test, allow(dead_code))]

use std::path::Path;
use std::sync::Arc;

use kimun_notes::update;

use super::backend::BundleInstaller;
use super::signature::SystemRunner;
use super::swap::BundleSwap;

/// The real bundle installer. The route (`kimun_notes::update::InstallRoute`)
/// says which bundle, and whether its folder can be written to.
pub(crate) fn installer() -> Arc<dyn BundleInstaller> {
    Arc::new(SystemBundleInstaller)
}

struct SystemBundleInstaller;

impl BundleInstaller for SystemBundleInstaller {
    fn install(&self, app: &Path, version: &str) -> Result<String, String> {
        // The version the user saw: a release that came out since the check
        // does not change the install.
        let name = update::bundle_asset_name(version)
            .ok_or("this system has no desktop app to update to")?;
        let image = update::download_asset(version, &name).map_err(|e| image_error(&name, &e))?;
        BundleSwap::new(&SystemRunner, app.to_path_buf())
            .install_image(&image, &std::env::temp_dir())
            .map_err(|e| e.to_string())?;
        Ok(version.to_string())
    }
}

/// A download error of the image `name`, in words. A release cut without
/// Apple signing has no `.dmg`: say what to do rather than a bare
/// missing-asset error.
fn image_error(name: &str, error: &update::UpdateError) -> String {
    match error {
        update::UpdateError::MissingAsset(missing) | update::UpdateError::NoChecksum(missing)
            if missing == name =>
        {
            format!("this release has no macOS app image ({name}); see the releases page")
        }
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_without_the_image_says_so() {
        let name = "kimun-gui-1.2.3-macos-arm64.dmg";
        for error in [
            update::UpdateError::MissingAsset(name.into()),
            update::UpdateError::NoChecksum(name.into()),
        ] {
            assert_eq!(
                image_error(name, &error),
                format!("this release has no macOS app image ({name}); see the releases page")
            );
        }
        // The checksums file itself missing is another problem.
        let other = update::UpdateError::MissingAsset("checksums-sha256.txt".into());
        assert_eq!(image_error(name, &other), other.to_string());
    }
}
