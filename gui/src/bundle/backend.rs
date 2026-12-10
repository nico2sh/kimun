//! The desktop app's update backend: the shared one (`SystemUpdates`), plus the
//! macOS bundle's own install (ADR-0056) and the desktop package install
//! (design/adr/0080).
//!
//! The shared backend knows two ways to install: swap a raw binary, or hand the
//! user to the releases page (what it says for the `Bundle` channel). This
//! wrapper keeps everything else (checks, dismissing, the releases page, the
//! package-manager words) and routes the install by channel:
//!
//! - `Bundle`, when the bundle can replace itself: a [`BundleInstaller`].
//! - `Script`, `Direct` and `Desktop`: a [`PackageInstaller`], which installs
//!   the desktop package of the confirmed version. It replaces the desktop app
//!   and the terminal app that comes with it in one step. The desktop app
//!   itself is on the `desktop` channel when the marker names its folder.
//! - Anything else: the shared backend (the package manager's words).

// `default_backend` builds none under `cfg(test)`.
#![cfg_attr(test, allow(dead_code))]

use std::sync::Arc;

use kimun_notes::logic::update::{DESKTOP_BINARY_PUBLISHED, UpdateBackend, UpdateOffer};
use kimun_notes::update::{InstallChannel, UpdateStatus};

/// Replaces the installed `Kimun.app` with the newest release's.
pub(crate) trait BundleInstaller: Send + Sync {
    /// Download, check and swap in the app of release `version` (the one the
    /// user confirmed): the version installed. Refuses when the newest release
    /// is no longer that one.
    fn install(&self, version: &str) -> Result<String, String>;
}

/// Replaces the desktop app (and the terminal app that comes with it) with
/// the desktop package of a release.
pub(crate) trait PackageInstaller: Send + Sync {
    /// Download, check and swap in the package of release `version` (the one
    /// the user confirmed): the version installed.
    fn install(&self, version: &str) -> Result<String, String>;
}

/// `inner`'s backend, with the bundle's install added when `bundle` is there
/// (the running app sits in a bundle whose folder can be written to), and the
/// package's install when `package` is there.
pub(crate) struct DesktopUpdates {
    inner: Arc<dyn UpdateBackend>,
    bundle: Option<Arc<dyn BundleInstaller>>,
    package: Option<Arc<dyn PackageInstaller>>,
}

/// Who installs an update for one status.
enum Installer<'a> {
    Bundle(&'a Arc<dyn BundleInstaller>),
    Package(&'a Arc<dyn PackageInstaller>),
    Shared,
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

    /// The installer for this status's channel.
    fn installer_for(&self, status: &UpdateStatus) -> Installer<'_> {
        match (status.channel, &self.bundle, &self.package) {
            (InstallChannel::Bundle, Some(bundle), _) => Installer::Bundle(bundle),
            (
                InstallChannel::Script | InstallChannel::Direct | InstallChannel::Desktop,
                _,
                Some(package),
            ) if DESKTOP_BINARY_PUBLISHED => Installer::Package(package),
            _ => Installer::Shared,
        }
    }
}

impl UpdateBackend for DesktopUpdates {
    fn check(&self, force: bool) -> Result<Option<UpdateStatus>, String> {
        self.inner.check(force)
    }

    fn install(&self, status: &UpdateStatus) -> Result<String, String> {
        match self.installer_for(status) {
            Installer::Bundle(bundle) => bundle.install(&status.latest),
            Installer::Package(package) => package.install(&status.latest),
            Installer::Shared => self.inner.install(status),
        }
    }

    fn dismiss(&self, version: &str) -> Result<(), String> {
        self.inner.dismiss(version)
    }

    fn releases_url(&self) -> String {
        self.inner.releases_url()
    }

    fn binary_published(&self) -> bool {
        self.inner.binary_published()
    }

    fn offer(&self, status: &UpdateStatus) -> UpdateOffer {
        match self.installer_for(status) {
            Installer::Bundle(_) | Installer::Package(_) => UpdateOffer::Install,
            Installer::Shared => self.inner.offer(status),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use kimun_notes::logic::update::ScriptedUpdates;

    use super::*;

    const NEW: &str = "999.1.0";

    #[derive(Default)]
    struct FakeBundle {
        installs: AtomicUsize,
        fails: bool,
        asked_for: std::sync::Mutex<Vec<String>>,
    }

    impl BundleInstaller for FakeBundle {
        fn install(&self, version: &str) -> Result<String, String> {
            self.installs.fetch_add(1, Ordering::SeqCst);
            self.asked_for.lock().unwrap().push(version.to_string());
            if self.fails {
                Err("signature refused".into())
            } else {
                Ok(NEW.into())
            }
        }
    }

    #[derive(Default)]
    struct FakePackage {
        asked_for: std::sync::Mutex<Vec<String>>,
    }

    impl PackageInstaller for FakePackage {
        fn install(&self, version: &str) -> Result<String, String> {
            self.asked_for.lock().unwrap().push(version.to_string());
            Ok(version.to_string())
        }
    }

    fn backend(
        channel: InstallChannel,
        bundle: Option<Arc<FakeBundle>>,
    ) -> (DesktopUpdates, Arc<ScriptedUpdates>) {
        with_package(channel, bundle, None)
    }

    fn with_package(
        channel: InstallChannel,
        bundle: Option<Arc<FakeBundle>>,
        package: Option<Arc<FakePackage>>,
    ) -> (DesktopUpdates, Arc<ScriptedUpdates>) {
        let inner = Arc::new(ScriptedUpdates::with_release(NEW).channel(channel));
        let desktop = DesktopUpdates::new(
            inner.clone(),
            bundle.map(|b| b as Arc<dyn BundleInstaller>),
            package.map(|p| p as Arc<dyn PackageInstaller>),
        );
        (desktop, inner)
    }

    /// The channel installs through the package installer, for the version
    /// the user confirmed, and never through the shared binary swap.
    fn installs_through_the_package(channel: InstallChannel) {
        let package = Arc::<FakePackage>::default();
        let (desktop, inner) = with_package(channel, None, Some(package.clone()));
        let s = status(&desktop);
        assert_eq!(desktop.offer(&s), UpdateOffer::Install, "{channel:?}");
        assert_eq!(desktop.install(&s), Ok(s.latest.clone()));
        assert_eq!(*package.asked_for.lock().unwrap(), [s.latest]);
        assert_eq!(
            inner.installs(),
            0,
            "{channel:?}: the binary swap never ran"
        );
    }

    #[test]
    fn the_desktop_channel_installs_through_the_package() {
        installs_through_the_package(InstallChannel::Desktop);
    }

    #[test]
    fn a_script_install_installs_through_the_package() {
        installs_through_the_package(InstallChannel::Script);
        installs_through_the_package(InstallChannel::Direct);
    }

    #[test]
    fn a_brew_install_never_uses_the_package() {
        for channel in [
            InstallChannel::Brew,
            InstallChannel::Cargo,
            InstallChannel::Unknown,
        ] {
            let package = Arc::<FakePackage>::default();
            let (desktop, _) = with_package(channel, None, Some(package.clone()));
            let s = status(&desktop);
            assert!(
                matches!(desktop.offer(&s), UpdateOffer::PackageManager { .. }),
                "{channel:?}"
            );
            let _ = desktop.install(&s);
            assert!(package.asked_for.lock().unwrap().is_empty(), "{channel:?}");
        }
    }

    #[test]
    fn a_bundle_still_uses_the_bundle_installer() {
        let bundle = Arc::<FakeBundle>::default();
        let package = Arc::<FakePackage>::default();
        let (desktop, _) = with_package(
            InstallChannel::Bundle,
            Some(bundle.clone()),
            Some(package.clone()),
        );
        let s = status(&desktop);
        assert_eq!(desktop.offer(&s), UpdateOffer::Install);
        desktop.install(&s).unwrap();
        assert_eq!(bundle.installs.load(Ordering::SeqCst), 1);
        assert!(package.asked_for.lock().unwrap().is_empty());
    }

    fn status(desktop: &DesktopUpdates) -> UpdateStatus {
        desktop.check(true).unwrap().expect("a status")
    }

    #[test]
    fn a_bundle_that_can_replace_itself_is_offered_the_install() {
        let (desktop, _) = backend(InstallChannel::Bundle, Some(Arc::default()));
        let s = status(&desktop);
        assert_eq!(desktop.offer(&s), UpdateOffer::Install);
    }

    #[test]
    fn a_bundle_that_cannot_stays_on_the_releases_page() {
        let (desktop, _) = backend(InstallChannel::Bundle, None);
        let s = status(&desktop);
        assert_eq!(desktop.offer(&s), UpdateOffer::Download);
    }

    #[test]
    fn other_channels_keep_the_shared_rules() {
        let bundle = Some(Arc::<FakeBundle>::default());
        let (brew, _) = backend(InstallChannel::Brew, bundle.clone());
        let s = status(&brew);
        assert!(matches!(brew.offer(&s), UpdateOffer::PackageManager { .. }));
        let (script, _) = backend(InstallChannel::Script, bundle);
        let s = status(&script);
        assert_eq!(script.offer(&s), UpdateOffer::Install);
    }

    #[test]
    fn a_bundle_install_goes_through_the_bundle_installer_only() {
        let bundle = Arc::<FakeBundle>::default();
        let (desktop, inner) = backend(InstallChannel::Bundle, Some(bundle.clone()));
        let s = status(&desktop);
        assert_eq!(desktop.install(&s), Ok(NEW.to_string()));
        assert_eq!(bundle.installs.load(Ordering::SeqCst), 1);
        assert_eq!(inner.installs(), 0, "the binary swap never ran");
    }

    #[test]
    fn a_bundle_install_is_for_the_version_the_user_confirmed() {
        let bundle = Arc::<FakeBundle>::default();
        let (desktop, _) = backend(InstallChannel::Bundle, Some(bundle.clone()));
        let s = status(&desktop);
        desktop.install(&s).unwrap();
        assert_eq!(*bundle.asked_for.lock().unwrap(), [s.latest]);
    }

    #[test]
    fn a_bundle_install_failure_is_the_installers_words() {
        let bundle = Arc::new(FakeBundle {
            fails: true,
            ..FakeBundle::default()
        });
        let (desktop, _) = backend(InstallChannel::Bundle, Some(bundle));
        let s = status(&desktop);
        assert_eq!(desktop.install(&s), Err("signature refused".to_string()));
    }

    #[test]
    fn a_binary_install_goes_through_the_shared_backend() {
        let bundle = Arc::<FakeBundle>::default();
        let (desktop, inner) = backend(InstallChannel::Script, Some(bundle.clone()));
        let s = status(&desktop);
        assert!(desktop.install(&s).is_ok());
        assert_eq!(inner.installs(), 1);
        assert_eq!(bundle.installs.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn checks_and_the_rest_pass_through() {
        let (desktop, inner) = backend(InstallChannel::Bundle, Some(Arc::default()));
        desktop.check(true).unwrap();
        desktop.dismiss(NEW).unwrap();
        assert_eq!(inner.checks(), [true]);
        assert_eq!(inner.dismissed().as_deref(), Some(NEW));
        assert_eq!(desktop.releases_url(), inner.releases_url());
        assert_eq!(desktop.binary_published(), inner.binary_published());
    }
}
