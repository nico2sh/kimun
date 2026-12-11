//! The desktop app's update backend: the shared one (`SystemUpdates`), plus the
//! macOS bundle's own install (ADR-0056) and the desktop package install
//! (design/adr/0080).
//!
//! The status's install route (`kimun_notes::update::InstallRoute`) decides
//! who installs. This wrapper keeps everything else (checks, dismissing, the
//! releases page, the offer) from the shared backend, and routes the install:
//!
//! - `Bundle { app }`: a [`BundleInstaller`] swaps the `Kimun.app` at `app`.
//! - `Package { exe }`: a [`PackageInstaller`] installs the desktop package of
//!   the confirmed version over `exe`. It replaces the desktop app and the
//!   terminal app that comes with it in one step.
//! - `ReplaceBinary`, and a route without its installer: the shared backend,
//!   which replaces the binary or refuses.

// `default_backend` builds none under `cfg(test)`.
#![cfg_attr(test, allow(dead_code))]

use std::path::Path;
use std::sync::Arc;

use kimun_notes::logic::update::UpdateBackend;
use kimun_notes::update::{InstallRoute, UpdateStatus};

/// Replaces an installed `Kimun.app` with the one of a given release.
pub(crate) trait BundleInstaller: Send + Sync {
    /// Download, check and swap in, at `app`, the app of release `version`
    /// (the one the user confirmed): the version installed. A newer release
    /// that came out since the check does not change it.
    fn install(&self, app: &Path, version: &str) -> Result<String, String>;
}

/// Replaces the desktop app (and the terminal app that comes with it) with
/// the desktop package of a release.
pub(crate) trait PackageInstaller: Send + Sync {
    /// Download, check and swap in, over the desktop app at `exe`, the package
    /// of release `version` (the one the user confirmed): the version
    /// installed.
    fn install(&self, exe: &Path, version: &str) -> Result<String, String>;
}

/// `inner`'s backend, with the bundle's install when `bundle` is there (macOS)
/// and the package's install when `package` is there.
pub(crate) struct DesktopUpdates {
    inner: Arc<dyn UpdateBackend>,
    bundle: Option<Arc<dyn BundleInstaller>>,
    package: Option<Arc<dyn PackageInstaller>>,
}

impl DesktopUpdates {
    pub(crate) fn new(
        inner: Arc<dyn UpdateBackend>,
        bundle: Option<Arc<dyn BundleInstaller>>,
        package: Option<Arc<dyn PackageInstaller>>,
    ) -> Self {
        Self {
            inner,
            bundle,
            package,
        }
    }
}

impl UpdateBackend for DesktopUpdates {
    fn check(&self, force: bool) -> Result<Option<UpdateStatus>, String> {
        self.inner.check(force)
    }

    fn install(&self, status: &UpdateStatus) -> Result<String, String> {
        match (&status.route, &self.bundle, &self.package) {
            (InstallRoute::Bundle { app }, Some(bundle), _) => bundle.install(app, &status.latest),
            (InstallRoute::Package { exe }, _, Some(package)) => {
                package.install(exe, &status.latest)
            }
            _ => self.inner.install(status),
        }
    }

    fn dismiss(&self, version: &str) -> Result<(), String> {
        self.inner.dismiss(version)
    }

    fn releases_url(&self) -> String {
        self.inner.releases_url()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use kimun_notes::logic::update::{self as rules, REFUSED_INSTALL_TEXT, ScriptedUpdates};

    use super::*;

    const NEW: &str = "999.1.0";

    #[derive(Default)]
    struct FakeBundle {
        fails: bool,
        asked_for: Mutex<Vec<(PathBuf, String)>>,
    }

    impl BundleInstaller for FakeBundle {
        fn install(&self, app: &Path, version: &str) -> Result<String, String> {
            self.asked_for
                .lock()
                .unwrap()
                .push((app.to_path_buf(), version.to_string()));
            if self.fails {
                Err("signature refused".into())
            } else {
                Ok(version.into())
            }
        }
    }

    #[derive(Default)]
    struct FakePackage {
        fails: bool,
        asked_for: Mutex<Vec<(PathBuf, String)>>,
    }

    impl PackageInstaller for FakePackage {
        fn install(&self, exe: &Path, version: &str) -> Result<String, String> {
            self.asked_for
                .lock()
                .unwrap()
                .push((exe.to_path_buf(), version.to_string()));
            if self.fails {
                Err("checksum mismatch".into())
            } else {
                Ok(version.into())
            }
        }
    }

    struct Setup {
        desktop: DesktopUpdates,
        inner: Arc<ScriptedUpdates>,
        bundle: Arc<FakeBundle>,
        package: Arc<FakePackage>,
    }

    impl Setup {
        fn status(&self) -> UpdateStatus {
            self.desktop.check(true).unwrap().expect("a status")
        }

        fn bundle_calls(&self) -> Vec<(PathBuf, String)> {
            self.bundle.asked_for.lock().unwrap().clone()
        }

        fn package_calls(&self) -> Vec<(PathBuf, String)> {
            self.package.asked_for.lock().unwrap().clone()
        }
    }

    fn setup(route: InstallRoute) -> Setup {
        with(route, FakeBundle::default(), FakePackage::default(), true)
    }

    fn with(
        route: InstallRoute,
        bundle: FakeBundle,
        package: FakePackage,
        installers: bool,
    ) -> Setup {
        let inner = Arc::new(ScriptedUpdates::with_release(NEW).route(route));
        let bundle = Arc::new(bundle);
        let package = Arc::new(package);
        let desktop = DesktopUpdates::new(
            inner.clone(),
            installers.then(|| bundle.clone() as Arc<dyn BundleInstaller>),
            installers.then(|| package.clone() as Arc<dyn PackageInstaller>),
        );
        Setup {
            desktop,
            inner,
            bundle,
            package,
        }
    }

    fn bundle_route() -> InstallRoute {
        InstallRoute::Bundle {
            app: PathBuf::from("/A/Kimun.app"),
        }
    }

    fn package_route() -> InstallRoute {
        InstallRoute::Package {
            exe: PathBuf::from("/x/kimun-gui"),
        }
    }

    #[test]
    fn a_bundle_route_installs_through_the_bundle_with_its_path() {
        let s = setup(bundle_route());
        let status = s.status();
        assert_eq!(s.desktop.install(&status), Ok(NEW.to_string()));
        assert_eq!(
            s.bundle_calls(),
            [(PathBuf::from("/A/Kimun.app"), NEW.to_string())]
        );
        assert!(s.package_calls().is_empty());
        assert_eq!(s.inner.installs(), 0, "the shared backend never ran");
    }

    #[test]
    fn a_package_route_installs_through_the_package_with_its_exe() {
        let s = setup(package_route());
        let status = s.status();
        assert_eq!(s.desktop.install(&status), Ok(NEW.to_string()));
        assert_eq!(
            s.package_calls(),
            [(PathBuf::from("/x/kimun-gui"), NEW.to_string())]
        );
        assert!(s.bundle_calls().is_empty());
        assert_eq!(s.inner.installs(), 0, "the shared backend never ran");
    }

    #[test]
    fn a_binary_replacement_goes_to_the_shared_backend() {
        let s = setup(InstallRoute::ReplaceBinary);
        let status = s.status();
        assert_eq!(s.desktop.install(&status), Ok(NEW.to_string()));
        assert_eq!(s.inner.installs(), 1);
        assert!(s.bundle_calls().is_empty());
        assert!(s.package_calls().is_empty());
    }

    #[test]
    fn the_offer_is_the_routes() {
        for route in [
            InstallRoute::ReplaceBinary,
            package_route(),
            bundle_route(),
            InstallRoute::PackageManager {
                command: Some("brew upgrade kimun"),
            },
            InstallRoute::PackageManager { command: None },
            InstallRoute::WithDesktopApp,
            InstallRoute::Download,
        ] {
            let s = setup(route.clone());
            let status = s.status();
            assert_eq!(
                s.desktop.offer(&status),
                rules::offer(&status.route),
                "{route:?}"
            );
        }
    }

    #[test]
    fn a_route_without_its_installer_falls_back_to_the_shared_refusal() {
        for route in [bundle_route(), package_route()] {
            let s = with(
                route.clone(),
                FakeBundle::default(),
                FakePackage::default(),
                false,
            );
            let status = s.status();
            assert_eq!(
                s.desktop.install(&status),
                Err(REFUSED_INSTALL_TEXT.to_string()),
                "{route:?}"
            );
            assert_eq!(s.inner.installs(), 0, "{route:?}");
        }
    }

    #[test]
    fn other_routes_never_reach_an_installer() {
        for route in [
            InstallRoute::PackageManager {
                command: Some("brew upgrade kimun"),
            },
            InstallRoute::WithDesktopApp,
            InstallRoute::Download,
        ] {
            let s = setup(route.clone());
            let status = s.status();
            assert_eq!(
                s.desktop.install(&status),
                Err(REFUSED_INSTALL_TEXT.to_string()),
                "{route:?}"
            );
            assert!(s.bundle_calls().is_empty(), "{route:?}");
            assert!(s.package_calls().is_empty(), "{route:?}");
        }
    }

    #[test]
    fn an_install_is_for_the_version_the_user_confirmed() {
        for route in [bundle_route(), package_route()] {
            let s = setup(route.clone());
            let status = s.status();
            s.desktop.install(&status).unwrap();
            let asked: Vec<String> = s
                .bundle_calls()
                .into_iter()
                .chain(s.package_calls())
                .map(|(_, v)| v)
                .collect();
            assert_eq!(asked, std::slice::from_ref(&status.latest), "{route:?}");
        }
    }

    #[test]
    fn an_install_failure_is_the_installers_words() {
        let s = with(
            bundle_route(),
            FakeBundle {
                fails: true,
                ..FakeBundle::default()
            },
            FakePackage::default(),
            true,
        );
        let status = s.status();
        assert_eq!(
            s.desktop.install(&status),
            Err("signature refused".to_string())
        );
        let s = with(
            package_route(),
            FakeBundle::default(),
            FakePackage {
                fails: true,
                ..FakePackage::default()
            },
            true,
        );
        let status = s.status();
        assert_eq!(
            s.desktop.install(&status),
            Err("checksum mismatch".to_string())
        );
    }

    #[test]
    fn checks_and_the_rest_pass_through() {
        let s = setup(bundle_route());
        s.desktop.check(true).unwrap();
        s.desktop.dismiss(NEW).unwrap();
        assert_eq!(s.inner.checks(), [true]);
        assert_eq!(s.inner.dismissed().as_deref(), Some(NEW));
        assert_eq!(s.desktop.releases_url(), s.inner.releases_url());
    }
}
