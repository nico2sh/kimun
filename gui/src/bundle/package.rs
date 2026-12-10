//! The real package installer (design/adr/0080): updates the desktop app at
//! the route's executable, and the terminal app that comes with it, from the
//! desktop package of the confirmed release. The work is
//! `kimun_notes::update::apply_package`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::backend::PackageInstaller;

/// The installer, with the config folder that holds the install marker.
/// `None` when that folder is unknown.
pub(crate) fn installer() -> Option<Arc<dyn PackageInstaller>> {
    let config_dir = kimun_notes::settings::config_dir().ok()?;
    Some(Arc::new(SystemPackageInstaller { config_dir }))
}

struct SystemPackageInstaller {
    config_dir: PathBuf,
}

impl PackageInstaller for SystemPackageInstaller {
    fn install(&self, exe: &Path, version: &str) -> Result<String, String> {
        kimun_notes::update::apply_package(version, exe, &self.config_dir).map_err(|e| {
            kimun_notes::logic::update::install_error(
                kimun_notes::logic::update::Frontend::Desktop,
                &e,
            )
        })?;
        Ok(version.to_string())
    }
}
