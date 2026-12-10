//! The real bundle installer (ADR-0056): installs the newest release over the
//! bundle that the install route names.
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

/// The release to install is the one the user confirmed. A newer one may have
/// come out since the check: installing it unasked would also leave the
/// offered, skipped and dismissed records pointing at another version.
fn confirm_version(confirmed: &str, newest: &str) -> Result<(), String> {
    if confirmed == newest {
        Ok(())
    } else {
        Err(format!(
            "version {confirmed} was announced, but {newest} is the newest now; check for updates again"
        ))
    }
}

struct SystemBundleInstaller;

impl BundleInstaller for SystemBundleInstaller {
    fn install(&self, app: &Path, version: &str) -> Result<String, String> {
        let latest = update::fetch_latest().map_err(|e| e.to_string())?;
        confirm_version(version, &latest.version)?;
        let name = update::bundle_asset_name(&latest.version)
            .ok_or("this system has no desktop app to update to")?;
        // A release cut without Apple signing has no `.dmg`: say what to do
        // rather than a bare missing-asset error.
        if latest.asset(&name).is_none() {
            return Err(format!(
                "this release has no macOS app image ({name}); see the releases page"
            ));
        }
        let image = update::download_asset(&latest, &name).map_err(|e| e.to_string())?;
        BundleSwap::new(&SystemRunner, app.to_path_buf())
            .install_image(&image, &std::env::temp_dir())
            .map_err(|e| e.to_string())?;
        Ok(latest.version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_confirmed_version_is_installed() {
        assert_eq!(confirm_version("1.2.0", "1.2.0"), Ok(()));
        let err = confirm_version("1.2.0", "1.3.0").unwrap_err();
        assert!(err.contains("1.2.0") && err.contains("1.3.0"), "{err}");
        assert!(err.contains("check for updates"), "{err}");
    }
}
