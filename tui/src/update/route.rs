//! How one kimün binary updates: its install route.
//!
//! [`install_route`] takes the product, the executable's path, the config
//! directory and the operating system, and returns one [`InstallRoute`]. The
//! update offer, the desktop app's update backend and the terminal app row all
//! read that answer, so they cannot disagree. The rules are those of
//! design/adr/0013 (the install channel), design/adr/0056 (the macOS bundle)
//! and design/adr/0080 (the desktop package and the terminal app that comes
//! with it). The channel itself comes from [`super::channel`].

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::channel::{self, InstallChannel, dir_is_writable, installed_bundle};
use super::platform::Product;

/// Whether a release ships the desktop app's builds: the raw binary
/// `kimun-gui-<version>-<platform>` and the desktop package (the archive with
/// both apps, design/adr/0080). `build.yml` uploads both beside the terminal
/// app's assets. The binary swap in [`crate::update::apply`] takes the asset
/// of the app that is running ([`Product`]): the desktop app only ever
/// replaces itself with its own. A kill switch: set `false` to make the
/// desktop app offer the releases page instead of installing (a release train
/// without desktop assets). It turns off both the binary swap and the package
/// install. The macOS bundle swap (design/adr/0056) stays on.
pub const DESKTOP_BINARY_PUBLISHED: bool = true;

/// The operating system the rules apply to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Windows,
    /// Linux, and every other Unix.
    Linux,
}

impl Os {
    /// The operating system this binary runs on.
    pub const RUNNING: Os = if cfg!(target_os = "macos") {
        Os::MacOs
    } else if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    };
}

/// How one binary updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallRoute {
    /// Replace the binary with the product's raw release asset.
    ReplaceBinary,
    /// Install the desktop package over the desktop app at `exe` (links
    /// resolved), with the terminal app that comes with it.
    Package { exe: PathBuf },
    /// Swap the macOS app bundle at `app`.
    Bundle { app: PathBuf },
    /// The package manager updates it, with `command` when one is known.
    PackageManager { command: Option<&'static str> },
    /// The terminal app that comes with the desktop app: the desktop app
    /// updates it.
    WithDesktopApp,
    /// Nothing can update it in place: download from the releases page.
    Download,
}

impl InstallRoute {
    /// Whether a desktop app on this route can own a terminal app: its update
    /// also refreshes one. Only the package and the bundle do.
    pub fn owns_terminal_app(&self) -> bool {
        matches!(self, Self::Package { .. } | Self::Bundle { .. })
    }
}

/// The route of `product` installed at `exe`. `config_dir` holds the install
/// marker. A path that cannot be resolved is judged as given.
///
/// Blocking: it resolves the path, reads the marker and may write a probe
/// file in the bundle's folder.
pub fn install_route(product: Product, exe: &Path, config_dir: &Path, os: Os) -> InstallRoute {
    let resolved = kimun_core::SystemPath::canonical(exe)
        .map(|p| p.into_path_buf())
        .unwrap_or_else(|_| exe.to_path_buf());
    let channel = channel::classify_path(config_dir, exe);
    route_for(
        product,
        channel,
        &resolved,
        os,
        DESKTOP_BINARY_PUBLISHED,
        &dir_is_writable,
    )
}

/// The route of the running binary, which is `product`. Without a known
/// executable it is the answer for an unknown channel.
///
/// Blocking, like [`install_route`]. The bundle folder probe runs once per
/// process, and its memo ignores the folder after the first call. That holds
/// because this is the only caller and it always asks about the folder of the
/// running bundle, which does not change. A folder that was not writable stays
/// so until the app restarts, as before the route.
pub fn running_route(product: Product, config_dir: &Path) -> InstallRoute {
    static BUNDLE_WRITABLE: OnceLock<bool> = OnceLock::new();
    let Some(exe) = channel::running_exe() else {
        return InstallRoute::PackageManager { command: None };
    };
    route_for(
        product,
        channel::detect(config_dir),
        exe,
        Os::RUNNING,
        DESKTOP_BINARY_PUBLISHED,
        &|dir| *BUNDLE_WRITABLE.get_or_init(|| dir_is_writable(dir)),
    )
}

/// The route of a terminal app on `channel`. It needs no path and no
/// operating system: the terminal app's half of the rule table, and what the
/// desktop app reads for a terminal app it found.
pub fn terminal_route(channel: InstallChannel) -> InstallRoute {
    use InstallChannel as C;
    match channel {
        C::Brew | C::Cargo | C::Unknown => InstallRoute::PackageManager {
            command: channel.upgrade_hint(),
        },
        C::Desktop => InstallRoute::WithDesktopApp,
        C::Bundle => InstallRoute::Download,
        C::Script | C::Direct => InstallRoute::ReplaceBinary,
    }
}

/// The rule table. `exe` is resolved when resolving worked. `published` is
/// [`DESKTOP_BINARY_PUBLISHED`] in real calls. `writable` probes a folder.
fn route_for(
    product: Product,
    channel: InstallChannel,
    exe: &Path,
    os: Os,
    published: bool,
    writable: &dyn Fn(&Path) -> bool,
) -> InstallRoute {
    use InstallChannel as C;
    match (product, channel) {
        (Product::Terminal, _) => terminal_route(channel),
        (Product::Desktop, C::Brew | C::Cargo | C::Unknown) => InstallRoute::PackageManager {
            command: channel.upgrade_hint(),
        },
        (Product::Desktop, C::Bundle) => match os {
            Os::MacOs => installed_bundle(exe)
                .filter(|app| app.parent().is_some_and(writable))
                .map_or(InstallRoute::Download, |app| InstallRoute::Bundle { app }),
            Os::Windows | Os::Linux => InstallRoute::Download,
        },
        (Product::Desktop, C::Script | C::Direct | C::Desktop) => match (published, os) {
            (false, _) => InstallRoute::Download,
            // A raw desktop app outside `Kimun.app` replaces only its own
            // binary, and owns no terminal app.
            (true, Os::MacOs) => InstallRoute::ReplaceBinary,
            (true, Os::Windows | Os::Linux) => InstallRoute::Package {
                exe: exe.to_path_buf(),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_OS: [Os; 3] = [Os::MacOs, Os::Windows, Os::Linux];
    fn yes(_: &Path) -> bool {
        true
    }
    fn no(_: &Path) -> bool {
        false
    }

    /// The terminal app's route depends on its channel only: the rule that
    /// the desktop app's terminal app row reads is the one `route_for` uses.
    #[test]
    fn the_terminal_route_is_the_route_of_a_terminal_app() {
        use InstallChannel as C;
        for os in ALL_OS {
            for channel in [
                C::Script,
                C::Direct,
                C::Brew,
                C::Cargo,
                C::Bundle,
                C::Desktop,
                C::Unknown,
            ] {
                for writable in [yes as fn(&Path) -> bool, no] {
                    assert_eq!(
                        terminal_route(channel),
                        route_for(
                            Product::Terminal,
                            channel,
                            Path::new("/x/kimun"),
                            os,
                            true,
                            &writable
                        ),
                        "{channel:?} {os:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn package_managers_keep_their_command() {
        for os in ALL_OS {
            for product in [Product::Terminal, Product::Desktop] {
                let r = |c| route_for(product, c, Path::new("/x/kimun"), os, true, &yes);
                assert_eq!(
                    r(InstallChannel::Brew),
                    InstallRoute::PackageManager {
                        command: Some("brew upgrade kimun")
                    }
                );
                assert_eq!(
                    r(InstallChannel::Cargo),
                    InstallRoute::PackageManager {
                        command: Some("cargo install kimun-notes")
                    }
                );
                assert_eq!(
                    r(InstallChannel::Unknown),
                    InstallRoute::PackageManager { command: None }
                );
            }
        }
    }

    #[test]
    fn the_terminal_app_routes() {
        for os in ALL_OS {
            let t = |c| route_for(Product::Terminal, c, Path::new("/x/kimun"), os, true, &yes);
            assert_eq!(t(InstallChannel::Desktop), InstallRoute::WithDesktopApp);
            assert_eq!(t(InstallChannel::Bundle), InstallRoute::Download);
            assert_eq!(t(InstallChannel::Script), InstallRoute::ReplaceBinary);
            assert_eq!(t(InstallChannel::Direct), InstallRoute::ReplaceBinary);
        }
    }

    /// The kill switch is about the desktop app's builds: the terminal app
    /// and the package managers route the same with it off.
    #[test]
    fn the_kill_switch_leaves_the_terminal_app_alone() {
        for os in ALL_OS {
            for channel in [
                InstallChannel::Script,
                InstallChannel::Direct,
                InstallChannel::Desktop,
                InstallChannel::Bundle,
                InstallChannel::Brew,
                InstallChannel::Cargo,
                InstallChannel::Unknown,
            ] {
                let r = |published| {
                    route_for(
                        Product::Terminal,
                        channel,
                        Path::new("/x/kimun"),
                        os,
                        published,
                        &yes,
                    )
                };
                assert_eq!(r(false), r(true), "{channel:?} {os:?}");
            }
            for channel in [
                InstallChannel::Brew,
                InstallChannel::Cargo,
                InstallChannel::Unknown,
            ] {
                let r = |published| {
                    route_for(
                        Product::Desktop,
                        channel,
                        Path::new("/x/kimun-gui"),
                        os,
                        published,
                        &yes,
                    )
                };
                assert_eq!(r(false), r(true), "{channel:?} {os:?}");
            }
        }
    }

    #[test]
    fn a_desktop_app_outside_macos_installs_the_package() {
        for os in [Os::Windows, Os::Linux] {
            for c in [
                InstallChannel::Script,
                InstallChannel::Direct,
                InstallChannel::Desktop,
            ] {
                let exe = Path::new("/x/kimun-gui");
                assert_eq!(
                    route_for(Product::Desktop, c, exe, os, true, &yes),
                    InstallRoute::Package {
                        exe: PathBuf::from("/x/kimun-gui")
                    }
                );
                // V2: with the kill switch off, the releases page.
                assert_eq!(
                    route_for(Product::Desktop, c, exe, os, false, &yes),
                    InstallRoute::Download
                );
            }
        }
    }

    #[test]
    fn a_raw_desktop_app_on_macos_replaces_its_binary_and_owns_nothing() {
        for c in [
            InstallChannel::Script,
            InstallChannel::Direct,
            InstallChannel::Desktop,
        ] {
            let exe = Path::new("/Users/me/.local/bin/kimun-gui");
            let r = route_for(Product::Desktop, c, exe, Os::MacOs, true, &yes);
            // V1
            assert_eq!(r, InstallRoute::ReplaceBinary);
            assert!(!r.owns_terminal_app());
            assert_eq!(
                route_for(Product::Desktop, c, exe, Os::MacOs, false, &yes),
                InstallRoute::Download
            );
        }
    }

    #[test]
    fn a_bundle_swaps_only_from_a_writable_folder() {
        let exe = Path::new("/Applications/Kimun.app/Contents/MacOS/kimun-gui");
        let bundle = |os, published, writable: &dyn Fn(&Path) -> bool| {
            route_for(
                Product::Desktop,
                InstallChannel::Bundle,
                exe,
                os,
                published,
                writable,
            )
        };
        let r = bundle(Os::MacOs, true, &yes);
        assert_eq!(
            r,
            InstallRoute::Bundle {
                app: PathBuf::from("/Applications/Kimun.app")
            }
        );
        assert!(r.owns_terminal_app());
        // The kill switch does not turn the bundle off.
        assert_eq!(bundle(Os::MacOs, false, &yes), r);
        assert_eq!(bundle(Os::MacOs, true, &no), InstallRoute::Download);
        assert_eq!(bundle(Os::Linux, true, &yes), InstallRoute::Download);
        assert_eq!(bundle(Os::Windows, true, &yes), InstallRoute::Download);
    }

    #[test]
    fn the_bundle_probe_asks_about_the_folder_that_holds_the_bundle() {
        let exe = Path::new("/Applications/Kimun.app/Contents/MacOS/kimun-gui");
        let asked = std::cell::RefCell::new(Vec::new());
        let probe = |dir: &Path| {
            asked.borrow_mut().push(dir.to_path_buf());
            true
        };
        route_for(
            Product::Desktop,
            InstallChannel::Bundle,
            exe,
            Os::MacOs,
            true,
            &probe,
        );
        assert_eq!(*asked.borrow(), vec![PathBuf::from("/Applications")]);
    }

    #[test]
    fn only_package_and_bundle_own_a_terminal_app() {
        assert!(
            InstallRoute::Package {
                exe: PathBuf::from("/x")
            }
            .owns_terminal_app()
        );
        for r in [
            InstallRoute::ReplaceBinary,
            InstallRoute::WithDesktopApp,
            InstallRoute::Download,
            InstallRoute::PackageManager { command: None },
        ] {
            assert!(!r.owns_terminal_app(), "{r:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_into_the_bundle_is_the_owned_terminal_app() {
        let tmp = tempfile::tempdir().unwrap();
        let macos = tmp.path().join("Kimun.app").join("Contents").join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let inner = macos.join("kimun");
        std::fs::write(&inner, b"kimun").unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let link = bin.join("kimun");
        std::os::unix::fs::symlink(&inner, &link).unwrap();
        assert_eq!(
            install_route(Product::Terminal, &link, tmp.path(), Os::MacOs),
            InstallRoute::WithDesktopApp
        );
    }

    /// A desktop app started through a link into `Kimun.app` is the bundle:
    /// the route reads the link's target, as the channel does. Before the
    /// route, the GUI read the link itself and offered the releases page.
    #[cfg(unix)]
    #[test]
    fn a_link_into_the_bundle_is_the_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("apps").join("Kimun.app");
        let macos = app.join("Contents").join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let inner = macos.join("kimun-gui");
        std::fs::write(&inner, b"gui").unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let link = bin.join("kimun-gui");
        std::os::unix::fs::symlink(&inner, &link).unwrap();
        let app = kimun_core::SystemPath::canonical(&app)
            .unwrap()
            .into_path_buf();
        let route = install_route(Product::Desktop, &link, tmp.path(), Os::MacOs);
        assert_eq!(route, InstallRoute::Bundle { app });
        assert!(route.owns_terminal_app());
    }

    #[cfg(unix)]
    #[test]
    fn a_bundle_in_a_read_only_folder_downloads() {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let apps = tmp.path().join("apps");
        let macos = apps.join("Kimun.app").join("Contents").join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let exe = macos.join("kimun-gui");
        std::fs::write(&exe, b"gui").unwrap();
        let writable_route = install_route(Product::Desktop, &exe, tmp.path(), Os::MacOs);
        assert!(
            matches!(writable_route, InstallRoute::Bundle { .. }),
            "{writable_route:?}"
        );

        let mut perms = std::fs::metadata(&apps).unwrap().permissions();
        perms.set_mode(0o555);
        std::fs::set_permissions(&apps, perms.clone()).unwrap();
        let route = install_route(Product::Desktop, &exe, tmp.path(), Os::MacOs);
        perms.set_mode(0o755);
        std::fs::set_permissions(&apps, perms).unwrap();
        // Running as root writes anywhere: only assert when the mode held.
        if !is_root() {
            assert_eq!(route, InstallRoute::Download);
        }
    }

    #[test]
    fn the_writability_probe_leaves_no_file() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(dir_is_writable(tmp.path()));
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
        assert!(!dir_is_writable(&tmp.path().join("nope")));
    }

    #[cfg(unix)]
    fn is_root() -> bool {
        std::process::Command::new("id")
            .arg("-u")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0")
    }
}
