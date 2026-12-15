//! Installing the terminal app that comes with the desktop app, or taking an
//! existing one over (design/adr/0080).
//!
//! The copy comes from the desktop app's own release: on macOS the `kimun`
//! inside the running `Kimun.app`, elsewhere the desktop package of the
//! desktop app's version ([`terminal_source`]). [`install_owned`] puts it in
//! place with one file swap, writes the `desktop` install marker, and runs
//! the result: only a `kimun` that reports the desktop app's version stays.
//! Any failure puts the old file and the old marker back.
//!
//! Every function here is **blocking** (downloads, files, a process): a
//! frontend runs it on tokio's blocking pool.

use std::path::{Path, PathBuf};

use kimun_core::system::{self, SystemPath};

use super::file_swap::{self, SwapContent};

use super::channel::{marker_path, read_marker, write_desktop_marker};
use super::terminal_app::{ProcessProbe, VersionProbe, parse_version_output};

/// How long the new `kimun --version` may run. Longer than the lookup's
/// probe: this is the first start of a new executable, and on Windows a
/// virus scanner holds that start while it scans the file.
const INSTALL_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Install a terminal app where none was found, or take over the one found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnedMode {
    /// No `kimun` was found.
    Install,
    /// Replace the `kimun` at `found` (a `script` or `direct` install).
    Takeover { found: PathBuf },
}

/// Where the owned copy comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalSource {
    /// macOS: the `kimun` inside the running `Kimun.app`. `link_dir` is where
    /// a fresh install puts its link (`~/.local/bin`).
    Bundle { inner: PathBuf, link_dir: PathBuf },
    /// Linux and Windows: the binary from the package, placed in
    /// `install_dir` (the desktop app's own directory).
    Bytes {
        bytes: Vec<u8>,
        install_dir: PathBuf,
    },
}

/// A finished install or takeover: the path the user runs, and its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedDone {
    pub path: PathBuf,
    pub version: String,
}

/// Put the terminal app of `desktop_version` from `source` in place, as
/// `mode` says, write the `desktop` marker in `config_dir`, and check that
/// the result reports `desktop_version`. On any failure the old file and
/// the old marker come back, and the error is a reason for the user.
pub fn install_owned(
    mode: &OwnedMode,
    source: &TerminalSource,
    config_dir: &Path,
    desktop_version: &str,
) -> Result<OwnedDone, String> {
    install_owned_with(mode, source, config_dir, desktop_version, &ProcessProbe)
}

/// What one swap entry puts at its target.
enum Content<'a> {
    Bytes(&'a [u8]),
    Link(PathBuf),
}

/// [`install_owned`] with the probe that runs the result, the seam for tests.
pub(crate) fn install_owned_with(
    mode: &OwnedMode,
    source: &TerminalSource,
    config_dir: &Path,
    desktop_version: &str,
    probe: &dyn VersionProbe,
) -> Result<OwnedDone, String> {
    let name = super::Product::Terminal.exe_name();
    // The swap entries, the folder the marker names, and the path to run.
    let (entries, marker_dir, checked): (Vec<(PathBuf, Content<'_>)>, PathBuf, PathBuf) =
        match (source, mode) {
            (TerminalSource::Bytes { bytes, install_dir }, OwnedMode::Install) => {
                let target = install_dir.join(&name);
                (
                    vec![(target.clone(), Content::Bytes(bytes))],
                    install_dir.clone(),
                    target,
                )
            }
            (TerminalSource::Bytes { bytes, install_dir }, OwnedMode::Takeover { found })
                if found
                    .parent()
                    .is_some_and(|dir| system::same_place(dir, install_dir)) =>
            {
                (
                    vec![(found.clone(), Content::Bytes(bytes))],
                    install_dir.clone(),
                    found.clone(),
                )
            }
            // Found elsewhere (Unix only, by the offer rules): the owned copy
            // goes next to the desktop app, and the old path becomes a link
            // to it, so the user's `PATH` needs no change.
            (TerminalSource::Bytes { bytes, install_dir }, OwnedMode::Takeover { found }) => {
                let owned = install_dir.join(&name);
                (
                    vec![
                        (owned.clone(), Content::Bytes(bytes)),
                        (found.clone(), Content::Link(owned)),
                    ],
                    install_dir.clone(),
                    found.clone(),
                )
            }
            (TerminalSource::Bundle { inner, link_dir }, OwnedMode::Install) => {
                // On a new Mac `~/.local/bin` may not exist yet.
                system::create_dir(link_dir)
                    .map_err(|e| format!("cannot create {}: {e}", link_dir.display()))?;
                let link = link_dir.join(&name);
                (
                    vec![(link.clone(), Content::Link(inner.clone()))],
                    link_dir.clone(),
                    link,
                )
            }
            (TerminalSource::Bundle { inner, .. }, OwnedMode::Takeover { found }) => {
                let dir = found
                    .parent()
                    .ok_or_else(|| format!("{} has no folder", found.display()))?;
                (
                    vec![(found.clone(), Content::Link(inner.clone()))],
                    dir.to_path_buf(),
                    found.clone(),
                )
            }
        };

    // The marker as it is now, to put back on a failure.
    let marker = SystemPath::try_absolute(marker_path(config_dir)).map_err(|e| e.to_string())?;
    let old_marker = system::read_file(&marker).map_err(|e| e.to_string())?;

    let swap_entries: Vec<(&Path, SwapContent<'_>)> = entries
        .iter()
        .map(|(target, content)| {
            let content = match content {
                Content::Bytes(bytes) => SwapContent::Bytes(bytes),
                Content::Link(points_to) => SwapContent::Link(points_to),
            };
            (target.as_path(), content)
        })
        .collect();
    let swap = file_swap::swap_files(&swap_entries).map_err(|e| e.to_string())?;

    if let Err(e) = write_desktop_marker(config_dir, &marker_dir, desktop_version) {
        // The marker write is atomic: the old marker is still there.
        let files = swap.undo().err().map(|e| format!("the old files: {e}"));
        return Err(with_undo(e.to_string(), files));
    }

    let reported = probe
        .version_output(&checked, INSTALL_PROBE_TIMEOUT)
        .as_deref()
        .and_then(parse_version_output);
    if reported.as_deref() != Some(desktop_version) {
        let reason = match reported {
            Some(v) => format!(
                "{} reports version {v}, not {desktop_version}",
                checked.display()
            ),
            None => format!("{} does not report its version", checked.display()),
        };
        let files = swap.undo().err().map(|e| format!("the old files: {e}"));
        let marker_back = restore_marker(&marker, old_marker.as_deref())
            .err()
            .map(|e| format!("the old install marker: {e}"));
        let undo: Vec<String> = files.into_iter().chain(marker_back).collect();
        return Err(with_undo(
            reason,
            (!undo.is_empty()).then(|| undo.join("; ")),
        ));
    }

    swap.commit();
    Ok(OwnedDone {
        path: checked,
        version: desktop_version.to_string(),
    })
}

/// Put the marker back as it was: the old bytes, or no marker at all.
fn restore_marker(marker: &SystemPath, old: Option<&[u8]>) -> Result<(), String> {
    match old {
        Some(bytes) => system::replace_atomically(marker.as_path(), bytes),
        None => system::remove_file(marker.as_path()),
    }
    .map_err(|e| e.to_string())
}

/// `reason`, and what could not be put back when the undo failed too.
fn with_undo(reason: String, undo: Option<String>) -> String {
    match undo {
        Some(failed) => format!("{reason} (and this could not be put back: {failed})"),
        None => reason,
    }
}

/// The real source for the running desktop app at `desktop_exe`: on macOS
/// the bundle's inner `kimun`, elsewhere the terminal app in the desktop
/// package of `desktop_version`, downloaded and checked. `config_dir` holds
/// the marker, whose folder a macOS install links into.
pub fn terminal_source(
    desktop_exe: &Path,
    desktop_version: &str,
    config_dir: &Path,
) -> Result<TerminalSource, String> {
    terminal_source_with(&super::assets(), desktop_exe, desktop_version, config_dir)
}

/// [`terminal_source`], with the release files from `source`.
pub(crate) fn terminal_source_with(
    source: &dyn super::assets::AssetSource,
    desktop_exe: &Path,
    desktop_version: &str,
    config_dir: &Path,
) -> Result<TerminalSource, String> {
    if cfg!(target_os = "macos") {
        let home = system::home().map_err(|e| e.to_string())?;
        return bundle_source(desktop_exe, config_dir, home.as_path());
    }
    let exe = SystemPath::canonical(desktop_exe).map_err(|e| e.to_string())?;
    let resolved_dir = exe
        .parent()
        .ok_or_else(|| format!("{} has no folder", exe.as_path().display()))?;
    let home = system::home().ok();
    let install_dir = written_install_dir(
        resolved_dir.as_path(),
        config_dir,
        home.as_ref().map(SystemPath::as_path),
    );
    let bytes = super::download_package(source, desktop_version)
        .map_err(|e| e.to_string())?
        .terminal
        .ok_or("this release has no terminal app in the desktop package")?;
    Ok(TerminalSource::Bytes { bytes, install_dir })
}

/// The form of the desktop app's folder `dir` (links resolved) that the
/// install goes to and the marker names. `install.sh` and `install.ps1`
/// compare the marker's folder with their own as text, so the folder is
/// named as they write it: the marker's folder or `~/.local/bin` under
/// `home`, when either is the same place as `dir`. Otherwise `dir` without
/// the Windows verbatim prefix (`\\?\`), which no script writes and no
/// person expects to read.
fn written_install_dir(dir: &Path, config_dir: &Path, home: Option<&Path>) -> PathBuf {
    read_marker(config_dir)
        .and_then(|m| m.install_dir)
        .into_iter()
        .chain(home.map(super::platform::user_bin_dir))
        .find(|written| written.is_absolute() && system::same_place(written, dir))
        .unwrap_or_else(|| system::plain_path(dir))
}

/// The macOS source: `kimun` next to the resolved desktop binary in the
/// bundle (a link to the desktop app must not point the link elsewhere),
/// linked from the marker's folder, else from `~/.local/bin` under `home`.
fn bundle_source(
    desktop_exe: &Path,
    config_dir: &Path,
    home: &Path,
) -> Result<TerminalSource, String> {
    let exe = SystemPath::canonical(desktop_exe).map_err(|e| e.to_string())?;
    let inner = exe
        .parent()
        .ok_or_else(|| format!("{} has no folder", exe.as_path().display()))?
        .join(super::Product::Terminal.exe_name())
        .into_path_buf();
    let link_dir = read_marker(config_dir)
        .and_then(|m| m.install_dir)
        .unwrap_or_else(|| super::platform::user_bin_dir(home));
    Ok(TerminalSource::Bundle { inner, link_dir })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::channel::read_marker;
    use crate::update::terminal_app::VersionProbe;
    use std::cell::RefCell;
    use std::fs;
    use std::time::Duration;

    const VERSION: &str = "1.2.3";

    /// A probe that prints `kimun <version>` and records what it ran.
    struct FakeProbe {
        version: &'static str,
        asked: RefCell<Vec<PathBuf>>,
    }

    impl FakeProbe {
        fn printing(version: &'static str) -> Self {
            Self {
                version,
                asked: RefCell::default(),
            }
        }
    }

    impl VersionProbe for FakeProbe {
        fn version_output(&self, path: &Path, _timeout: Duration) -> Option<String> {
            self.asked.borrow_mut().push(path.to_path_buf());
            Some(format!("kimun {}\n", self.version))
        }
    }

    fn kimun() -> String {
        crate::update::platform::exe_name_for(kimun_core::system::HOST, "kimun")
    }

    /// A temp root with `install/` (the desktop app's folder) and `config/`.
    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let install = tmp.path().join("install");
        let config = tmp.path().join("config");
        fs::create_dir_all(&install).unwrap();
        fs::create_dir_all(&config).unwrap();
        (tmp, install, config)
    }

    fn bytes_source(install: &Path) -> TerminalSource {
        TerminalSource::Bytes {
            bytes: b"owned kimun".to_vec(),
            install_dir: install.to_path_buf(),
        }
    }

    fn marker_says(config: &Path, install_dir: &Path) {
        let marker = read_marker(config).expect("a marker");
        assert_eq!(marker.channel, Some(crate::update::InstallChannel::Desktop));
        assert_eq!(marker.install_dir.as_deref(), Some(install_dir));
    }

    #[test]
    fn a_fresh_install_puts_kimun_in_the_install_dir_and_writes_the_marker() {
        let (_tmp, install, config) = setup();
        let probe = FakeProbe::printing(VERSION);
        let done = install_owned_with(
            &OwnedMode::Install,
            &bytes_source(&install),
            &config,
            VERSION,
            &probe,
        )
        .unwrap();
        let path = install.join(kimun());
        assert_eq!(
            done,
            OwnedDone {
                path: path.clone(),
                version: VERSION.into()
            }
        );
        assert_eq!(fs::read(&path).unwrap(), b"owned kimun");
        marker_says(&config, &install);
        assert_eq!(*probe.asked.borrow(), [path]);
    }

    #[test]
    fn a_takeover_in_the_install_dir_replaces_the_file() {
        let (_tmp, install, config) = setup();
        let found = install.join(kimun());
        fs::write(&found, b"script kimun").unwrap();
        let probe = FakeProbe::printing(VERSION);
        let done = install_owned_with(
            &OwnedMode::Takeover {
                found: found.clone(),
            },
            &bytes_source(&install),
            &config,
            VERSION,
            &probe,
        )
        .unwrap();
        assert_eq!(done.path, found);
        assert_eq!(fs::read(&found).unwrap(), b"owned kimun");
        let leftovers: Vec<_> = fs::read_dir(&install)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(leftovers.len(), 1, "no .old or .new left: {leftovers:?}");
        marker_says(&config, &install);
        assert_eq!(*probe.asked.borrow(), [found]);
    }

    #[cfg(unix)]
    #[test]
    fn a_takeover_elsewhere_links_the_old_path_to_the_owned_copy() {
        let (tmp, install, config) = setup();
        let other = tmp.path().join("other");
        fs::create_dir_all(&other).unwrap();
        let found = other.join(kimun());
        fs::write(&found, b"script kimun").unwrap();
        let probe = FakeProbe::printing(VERSION);
        let done = install_owned_with(
            &OwnedMode::Takeover {
                found: found.clone(),
            },
            &bytes_source(&install),
            &config,
            VERSION,
            &probe,
        )
        .unwrap();
        let owned = install.join(kimun());
        assert_eq!(done.path, found);
        assert_eq!(fs::read(&owned).unwrap(), b"owned kimun");
        assert_eq!(fs::read_link(&found).unwrap(), owned);
        marker_says(&config, &install);
        assert_eq!(*probe.asked.borrow(), [found]);
    }

    /// A fake `Kimun.app` in `root` with its inner `kimun`.
    #[cfg(unix)]
    fn bundle(root: &Path) -> PathBuf {
        let macos = root.join("Kimun.app").join("Contents").join("MacOS");
        fs::create_dir_all(&macos).unwrap();
        let inner = macos.join("kimun");
        fs::write(&inner, b"bundle kimun").unwrap();
        inner
    }

    #[cfg(unix)]
    #[test]
    fn a_bundle_install_links_into_the_app() {
        let (tmp, _install, config) = setup();
        let inner = bundle(tmp.path());
        // On a new Mac the link folder may not exist yet.
        let link_dir = tmp.path().join("home").join(".local").join("bin");
        let source = TerminalSource::Bundle {
            inner: inner.clone(),
            link_dir: link_dir.clone(),
        };
        let probe = FakeProbe::printing(VERSION);
        let done =
            install_owned_with(&OwnedMode::Install, &source, &config, VERSION, &probe).unwrap();
        let link = link_dir.join("kimun");
        assert_eq!(done.path, link);
        assert_eq!(fs::read_link(&link).unwrap(), inner);
        marker_says(&config, &link_dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_bundle_takeover_links_the_found_path_into_the_app() {
        let (tmp, _install, config) = setup();
        let inner = bundle(tmp.path());
        let bin = tmp.path().join("usr-local-bin");
        fs::create_dir_all(&bin).unwrap();
        let found = bin.join("kimun");
        fs::write(&found, b"script kimun").unwrap();
        let source = TerminalSource::Bundle {
            inner: inner.clone(),
            link_dir: tmp.path().join("unused"),
        };
        let probe = FakeProbe::printing(VERSION);
        install_owned_with(
            &OwnedMode::Takeover {
                found: found.clone(),
            },
            &source,
            &config,
            VERSION,
            &probe,
        )
        .unwrap();
        assert_eq!(fs::read_link(&found).unwrap(), inner);
        marker_says(&config, &bin);
        assert!(!tmp.path().join("unused").exists());
    }

    /// A fake desktop binary inside a fake `Kimun.app` in `root`, and the
    /// resolved path of the `kimun` next to it.
    fn desktop_in_bundle(root: &Path) -> (PathBuf, PathBuf) {
        let macos = root.join("Kimun.app").join("Contents").join("MacOS");
        fs::create_dir_all(&macos).unwrap();
        let exe = macos.join("kimun-gui");
        fs::write(&exe, b"desktop").unwrap();
        let inner = SystemPath::canonical(&macos)
            .unwrap()
            .into_path_buf()
            .join(kimun());
        (exe, inner)
    }

    #[cfg(unix)]
    #[test]
    fn a_desktop_app_started_through_a_link_finds_the_kimun_in_its_bundle() {
        let (tmp, _install, config) = setup();
        let (exe, inner) = desktop_in_bundle(tmp.path());
        let link = tmp.path().join("kimun-gui-link");
        std::os::unix::fs::symlink(&exe, &link).unwrap();
        let TerminalSource::Bundle { inner: got, .. } =
            bundle_source(&link, &config, &tmp.path().join("home")).unwrap()
        else {
            panic!("a bundle source");
        };
        assert_eq!(got, inner);
    }

    #[test]
    fn the_bundle_source_links_from_the_marker_folder_or_local_bin() {
        let (tmp, install, config) = setup();
        let (exe, inner) = desktop_in_bundle(tmp.path());
        let home = tmp.path().join("home");
        assert_eq!(
            bundle_source(&exe, &config, &home).unwrap(),
            TerminalSource::Bundle {
                inner: inner.clone(),
                link_dir: home.join(".local").join("bin"),
            }
        );
        super::write_desktop_marker(&config, &install, VERSION).unwrap();
        assert_eq!(
            bundle_source(&exe, &config, &home).unwrap(),
            TerminalSource::Bundle {
                inner,
                link_dir: install,
            }
        );
    }

    #[test]
    fn a_wrong_version_after_the_swap_restores_the_file_and_the_marker() {
        let (_tmp, install, config) = setup();
        let found = install.join(kimun());
        fs::write(&found, b"script kimun").unwrap();
        let old_marker = b"channel = \"script\"\n".to_vec();
        fs::write(config.join("install.toml"), &old_marker).unwrap();
        let err = install_owned_with(
            &OwnedMode::Takeover {
                found: found.clone(),
            },
            &bytes_source(&install),
            &config,
            VERSION,
            &FakeProbe::printing("0.0.1"),
        )
        .unwrap_err();
        assert!(err.contains("0.0.1"), "{err}");
        assert_eq!(fs::read(&found).unwrap(), b"script kimun");
        assert_eq!(fs::read(config.join("install.toml")).unwrap(), old_marker);
        let leftovers: Vec<_> = fs::read_dir(&install)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(leftovers.len(), 1, "no .old or .new left: {leftovers:?}");
    }

    #[test]
    fn a_wrong_version_on_a_fresh_install_removes_the_new_file_and_the_new_marker() {
        let (_tmp, install, config) = setup();
        let err = install_owned_with(
            &OwnedMode::Install,
            &bytes_source(&install),
            &config,
            VERSION,
            &FakeProbe::printing("0.0.1"),
        )
        .unwrap_err();
        assert!(err.contains("0.0.1"), "{err}");
        assert!(!install.join(kimun()).exists());
        assert!(!config.join("install.toml").exists());
        assert_eq!(fs::read_dir(&install).unwrap().count(), 0);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_owned_terminal_app_comes_from_the_package_of_this_version() {
        let tmp = tempfile::tempdir().unwrap();
        let release = tmp.path().join("release");
        crate::update::package::testing::package_release(
            &release, "1.2.3", b"gui-2", b"tui-2", false,
        );
        let bin = tmp.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        let gui = bin.join(crate::update::Product::Desktop.exe_name());
        fs::write(&gui, b"gui-1").unwrap();
        let src = crate::update::assets::FolderAssets { dir: release };
        let got = terminal_source_with(&src, &gui, "1.2.3", tmp.path()).unwrap();
        assert_eq!(
            got,
            TerminalSource::Bytes {
                bytes: b"tui-2".to_vec(),
                install_dir: system::plain_path(SystemPath::canonical(&bin).unwrap().as_path()),
            }
        );
    }

    /// The marker names the folder in the form the install scripts write,
    /// which they compare as text: through the link to home, not resolved.
    #[cfg(unix)]
    #[test]
    fn the_marker_folder_is_local_bin_as_written_when_home_is_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        let bin = real.join(".local").join("bin");
        fs::create_dir_all(&bin).unwrap();
        let home = tmp.path().join("home");
        std::os::unix::fs::symlink(&real, &home).unwrap();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        let resolved = SystemPath::canonical(&bin).unwrap().into_path_buf();
        assert_eq!(
            written_install_dir(&resolved, &config, Some(&home)),
            home.join(".local").join("bin")
        );
    }

    /// A folder the marker already names keeps the marker's spelling.
    #[cfg(unix)]
    #[test]
    fn the_marker_folder_keeps_the_spelling_of_the_old_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        fs::create_dir_all(&real).unwrap();
        let link = tmp.path().join("apps");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let config = tmp.path().join("config");
        fs::create_dir_all(&config).unwrap();
        crate::update::channel::write_desktop_marker(&config, &link, "1.0.0").unwrap();
        let resolved = SystemPath::canonical(&real).unwrap().into_path_buf();
        assert_eq!(
            written_install_dir(&resolved, &config, Some(&tmp.path().join("nohome"))),
            link
        );
    }

    /// Elsewhere the folder is the resolved one, without a verbatim prefix.
    #[test]
    fn the_marker_folder_has_no_verbatim_prefix() {
        let config = tempfile::tempdir().unwrap();
        assert_eq!(
            written_install_dir(
                Path::new(r"\\?\C:\Users\me\AppData\Local\Programs\kimun"),
                config.path(),
                None
            ),
            PathBuf::from(r"C:\Users\me\AppData\Local\Programs\kimun")
        );
    }
}
