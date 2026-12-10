//! The real package installer (design/adr/0080): updates the running desktop
//! app, and the terminal app that comes with it, from the desktop package of
//! the confirmed release. The work is `kimun_notes::update::apply_package`.

use std::path::PathBuf;
use std::sync::Arc;

use super::backend::PackageInstaller;

/// The installer for the running desktop app: its executable and the config
/// folder that holds the install marker. `None` when either is unknown.
pub(crate) fn detect() -> Option<Arc<dyn PackageInstaller>> {
    let exe = std::env::current_exe().ok()?;
    let config_dir = kimun_notes::settings::config_dir().ok()?;
    Some(Arc::new(SystemPackageInstaller { exe, config_dir }))
}

struct SystemPackageInstaller {
    exe: PathBuf,
    config_dir: PathBuf,
}

impl PackageInstaller for SystemPackageInstaller {
    fn install(&self, version: &str) -> Result<String, String> {
        kimun_notes::update::apply_package(version, &self.exe, &self.config_dir).map_err(|e| {
            kimun_notes::logic::update::install_error(
                kimun_notes::logic::update::Frontend::Desktop,
                &e,
            )
        })?;
        Ok(version.to_string())
    }
}
