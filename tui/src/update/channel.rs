//! Install-channel detection. Decides whether this binary may self-update or
//! must defer to a package manager. Detection that is ambiguous or fails is
//! treated as notify-only: the conservative default never risks corrupting a
//! managed install.
//!
//! The same rules classify the running executable ([`detect`]) and any other
//! path ([`classify_path`]: the desktop app asks about the `kimun` it found).
//!
//! Order of precedence:
//!   1. A binary inside a macOS app bundle (`Foo.app/Contents/MacOS/`), as
//!      given or with links resolved: the terminal app there (`kimun`) is
//!      [`InstallChannel::Desktop`], the one that comes with the desktop app
//!      (design/adr/0080). Anything else there is [`InstallChannel::Bundle`].
//!      The marker does not count: replacing an executable inside a signed
//!      bundle breaks its seal, and the config dir (and its marker) is shared
//!      with a terminal install elsewhere.
//!   2. The install marker (`install.toml`), written by `install.sh` and the
//!      desktop app, when its `install_dir` is the binary's resolved folder.
//!   3. A heuristic on the resolved path.
//!
//! Anything that cannot be classified fails safe to notify-only.

use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MARKER_FILE: &str = "install.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallChannel {
    /// Installed via the official `install.sh`.
    Script,
    /// A manually downloaded release archive.
    Direct,
    /// Homebrew tap — package-manager owned, notify-only.
    Brew,
    /// `cargo install` — package-manager owned, notify-only.
    Cargo,
    /// The desktop app run from inside its macOS `.app` bundle: replaced as a
    /// whole by a new download (or a cask), never executable-by-executable.
    Bundle,
    /// The terminal app that comes with the desktop app (design/adr/0080):
    /// the desktop app installed it from its own package, or took it over,
    /// and updates it with itself. It never updates itself.
    Desktop,
    /// Could not determine; treated as notify-only.
    Unknown,
}

impl InstallChannel {
    /// Whether kimün may replace its own binary on this channel.
    pub fn self_update_eligible(self) -> bool {
        matches!(self, Self::Script | Self::Direct)
    }

    /// The command a user should run to upgrade on a package-manager channel,
    /// or `None` where self-update applies (or the channel is unknown).
    pub fn upgrade_hint(self) -> Option<&'static str> {
        match self {
            Self::Brew => Some("brew upgrade kimun"),
            Self::Cargo => Some("cargo install kimun-notes"),
            _ => None,
        }
    }
}

#[derive(serde::Deserialize)]
struct InstallMarker {
    channel: String,
    /// Directory `install.sh` put the binary in. The marker file is shared by
    /// every kimün app (and outlives the install), so it only describes a
    /// binary that actually lives there.
    install_dir: Option<String>,
}

/// The running executable, as invoked and with symlinks resolved. Invariant
/// for the process, so resolved once.
struct ExePaths {
    raw: PathBuf,
    canonical: Option<PathBuf>,
}

/// The running executable, links resolved when that worked.
pub(crate) fn running_exe() -> Option<&'static Path> {
    exe_paths().map(|exe| exe.canonical.as_deref().unwrap_or(&exe.raw))
}

fn exe_paths() -> Option<&'static ExePaths> {
    static EXE: OnceLock<Option<ExePaths>> = OnceLock::new();
    EXE.get_or_init(|| {
        let raw = env::current_exe().ok()?;
        let canonical = kimun_core::SystemPath::canonical(&raw)
            .map(|p| p.into_path_buf())
            .ok();
        Some(ExePaths { raw, canonical })
    })
    .as_ref()
}

/// Detect how the running binary was installed. `config_dir` is kimün's config
/// directory (where `install.sh` writes the marker).
///
/// The marker (cheap file read, depends on `config_dir`) is consulted first.
/// The fallback path heuristic — `current_exe` canonicalisation plus a
/// filesystem writability probe — is the expensive part and is invariant for
/// the process, so only *it* is cached. Caching keyed on the result of an
/// argument would let the first caller's `config_dir` win forever.
pub fn detect(config_dir: &Path) -> InstallChannel {
    static EXE_CHANNEL: OnceLock<InstallChannel> = OnceLock::new();
    // No idea where we live: do not risk touching a managed binary.
    let Some(exe) = exe_paths() else {
        return InstallChannel::Unknown;
    };
    let canonical = exe.canonical.as_deref();
    classify(config_dir, &exe.raw, canonical, || {
        *EXE_CHANNEL.get_or_init(|| canonical.map_or(InstallChannel::Unknown, channel_from_path))
    })
}

/// The install channel of the binary at `path`, by the rules that `detect`
/// uses for the running executable (the module doc). `config_dir` holds the install marker. A path that
/// cannot be resolved is judged as given.
pub(crate) fn classify_path(config_dir: &Path, path: &Path) -> InstallChannel {
    let canonical = kimun_core::SystemPath::canonical(path)
        .map(|p| p.into_path_buf())
        .ok();
    let resolved = canonical.as_deref().unwrap_or(path);
    classify(config_dir, path, canonical.as_deref(), || {
        channel_from_path(resolved)
    })
}

/// The rules of the module doc, for the binary at `raw` (as given) and
/// `canonical` (links resolved, when that worked). `heuristic` is rule 3,
/// apart because [`detect`] caches it.
fn classify(
    config_dir: &Path,
    raw: &Path,
    canonical: Option<&Path>,
    heuristic: impl FnOnce() -> InstallChannel,
) -> InstallChannel {
    let resolved = canonical.unwrap_or(raw);
    // Check the path as given *and* resolved: a link pointing into a bundle
    // still counts as the bundle.
    if installed_bundle(raw).is_some() || installed_bundle(resolved).is_some() {
        let terminal = super::Product::Terminal.exe_name();
        return if resolved.file_name() == Some(std::ffi::OsStr::new(&terminal)) {
            InstallChannel::Desktop
        } else {
            InstallChannel::Bundle
        };
    }
    if let Some(channel) = channel_from_marker(config_dir, resolved.parent()) {
        return channel;
    }
    heuristic()
}

/// The macOS app bundle that the executable at `exe` lives in: the first
/// ancestor ending in `.app`, when the path goes through its `Contents/MacOS`.
/// `None` for anything else (a raw binary).
pub fn installed_bundle(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|dir| dir.extension() == Some(std::ffi::OsStr::new("app")))
        .filter(|app| exe.starts_with(app.join("Contents").join("MacOS")))
        .map(Path::to_path_buf)
}

/// The channel the marker declares, if it exists and describes the binary
/// running from `exe_dir`. A marker naming a different `install_dir` belongs to
/// another install (e.g. `install.sh --gui` after a brew-installed `kimun`),
/// so it is ignored rather than trusted.
fn channel_from_marker(config_dir: &Path, exe_dir: Option<&Path>) -> Option<InstallChannel> {
    let marker = read_marker(config_dir)?;
    if let Some(dir) = &marker.install_dir {
        let marked = kimun_core::SystemPath::canonical(dir)
            .map(|p| p.into_path_buf())
            .unwrap_or_else(|_| dir.clone());
        if exe_dir != Some(marked.as_path()) {
            return None;
        }
    }
    marker.channel
}

/// The install marker's file in `config_dir`.
pub(super) fn marker_path(config_dir: &Path) -> PathBuf {
    config_dir.join(MARKER_FILE)
}

/// What the install marker says, when it exists and parses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MarkerInfo {
    /// The channel it names. `None`: a name this version does not know.
    pub channel: Option<InstallChannel>,
    /// The folder it names, when it names one.
    pub install_dir: Option<PathBuf>,
}

/// Read the install marker in `config_dir`. `None` when there is none or it
/// does not parse. The marker outlives the install, so a caller must still
/// look for the binary in its folder.
pub(crate) fn read_marker(config_dir: &Path) -> Option<MarkerInfo> {
    let raw = std::fs::read_to_string(config_dir.join(MARKER_FILE)).ok()?;
    let marker: InstallMarker = toml::from_str(&raw).ok()?;
    let channel = match marker.channel.as_str() {
        "script" => Some(InstallChannel::Script),
        "direct" => Some(InstallChannel::Direct),
        "brew" => Some(InstallChannel::Brew),
        "cargo" => Some(InstallChannel::Cargo),
        "bundle" => Some(InstallChannel::Bundle),
        "desktop" => Some(InstallChannel::Desktop),
        _ => None,
    };
    Some(MarkerInfo {
        channel,
        install_dir: marker
            .install_dir
            .filter(|d| !d.is_empty())
            .map(PathBuf::from),
    })
}

/// The directory the install marker says `install.sh` put the terminal app in,
/// when a marker exists and names one. The marker outlives the install, so the
/// caller must still look for the file there.
pub(super) fn marker_install_dir(config_dir: &Path) -> Option<PathBuf> {
    read_marker(config_dir)?.install_dir
}

/// Write the install marker of the desktop channel: the terminal app in
/// `install_dir` comes with the desktop app at `version` (design/adr/0080).
/// It replaces any marker there, atomically.
pub(crate) fn write_desktop_marker(
    config_dir: &Path,
    install_dir: &Path,
    version: &str,
) -> Result<(), super::UpdateError> {
    // TOML strings, escaped: a Windows path holds backslashes.
    let quoted = |s: &str| toml::Value::String(s.to_string()).to_string();
    let text = format!(
        "# Kimün install marker, written by the desktop app. Safe to delete: the apps\n\
         # then work out the install channel from the binary path.\n\
         channel = \"desktop\"\n\
         install_dir = {}\n\
         version = {}\n",
        quoted(&kimun_core::system::path_to_string(install_dir)),
        quoted(version),
    );
    kimun_core::system::replace_atomically(&config_dir.join(MARKER_FILE), text.as_bytes())
        .map_err(|e| super::UpdateError::Io(std::io::Error::other(e)))
}

/// The path heuristic (rule 3) for the resolved binary path `exe`.
fn channel_from_path(exe: &Path) -> InstallChannel {
    let path = exe.to_string_lossy();

    // Homebrew: an explicit prefix env var, or the Cellar layout the formula
    // installs into (current_exe is canonicalised, so brew's bin symlink is
    // already resolved into the Cellar path).
    if let Ok(prefix) = env::var("HOMEBREW_PREFIX")
        && !prefix.is_empty()
        && path.starts_with(prefix.as_str())
    {
        return InstallChannel::Brew;
    }
    if path.contains("/Cellar/") || path.contains("/homebrew/") {
        return InstallChannel::Brew;
    }

    // cargo install: under CARGO_HOME/bin or ~/.cargo/bin.
    if let Ok(cargo_home) = env::var("CARGO_HOME")
        && !cargo_home.is_empty()
        && exe.starts_with(&cargo_home)
    {
        return InstallChannel::Cargo;
    }
    if let Ok(home) = kimun_core::system::home()
        && exe.starts_with(home.join(".cargo").join("bin"))
    {
        return InstallChannel::Cargo;
    }

    // Otherwise the user placed this binary themselves. Only call it
    // self-update eligible if its directory is actually writable: a binary in a
    // root-owned/system location (e.g. /usr/bin, a distro package, the Nix
    // store) must stay notify-only and never be overwritten in place, even
    // though it is neither brew nor cargo.
    match exe.parent() {
        Some(dir) if dir_is_writable(dir) => InstallChannel::Direct,
        _ => InstallChannel::Unknown,
    }
}

/// Whether a probe file can be created in `dir` (i.e. the current user may
/// write there): the only honest test, since permission bits do not say (ACLs,
/// read-only volumes). Cleans up the probe. On any error it returns false
/// (fail safe). The one probe for the channel heuristic and the bundle route.
pub(crate) fn dir_is_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".kimun-write-probe-{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = kimun_core::system::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_executable_inside_an_app_bundle_is_the_bundle_channel() {
        let bundled = |p: &str| installed_bundle(Path::new(p)).is_some();
        assert!(bundled("/Applications/Kimün.app/Contents/MacOS/kimun-gui"));
        assert!(bundled("/Users/me/Apps/Kimun.app/Contents/MacOS/kimun-gui"));
        assert!(!bundled("/Users/me/.local/bin/kimun-gui"));
        assert!(!bundled("/opt/Kimun.app/bin/kimun"));
    }

    #[test]
    fn the_bundle_is_found_from_the_executable_path() {
        assert_eq!(
            installed_bundle(Path::new(
                "/Users/me/Applications/Kimun.app/Contents/MacOS/kimun-gui"
            )),
            Some(PathBuf::from("/Users/me/Applications/Kimun.app"))
        );
        assert_eq!(
            installed_bundle(Path::new("/Users/me/.local/bin/kimun-gui")),
            None
        );
        // `.app` in a parent folder name is not the bundle for a raw binary.
        assert_eq!(
            installed_bundle(Path::new("/Users/me/x.app/bin/kimun-gui")),
            None
        );
    }

    #[test]
    fn a_missing_folder_is_not_writable() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!dir_is_writable(&dir.path().join("nope")));
    }

    #[test]
    fn a_writable_folder_is_writable_and_the_probe_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(dir_is_writable(dir.path()));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_folder_is_not_writable() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let mut perms = std::fs::metadata(dir.path()).unwrap().permissions();
        perms.set_mode(0o555);
        std::fs::set_permissions(dir.path(), perms.clone()).unwrap();
        let writable = dir_is_writable(dir.path());
        perms.set_mode(0o755);
        std::fs::set_permissions(dir.path(), perms).unwrap();
        // Running as root writes anywhere: only assert when the mode held.
        let root = std::process::Command::new("id")
            .arg("-u")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0");
        if !root {
            assert!(!writable);
        }
    }

    #[test]
    fn a_bundle_is_never_self_update_eligible() {
        assert!(!InstallChannel::Bundle.self_update_eligible());
        assert_eq!(InstallChannel::Bundle.upgrade_hint(), None);
    }

    #[test]
    fn the_marker_may_name_the_bundle_channel() {
        let dir = std::env::temp_dir().join(format!("kimun-channel-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MARKER_FILE), "channel = \"bundle\"\n").unwrap();
        assert_eq!(
            channel_from_marker(&dir, None),
            Some(InstallChannel::Bundle)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_marker_may_name_the_desktop_channel() {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join(MARKER_FILE), "channel = \"desktop\"\n").unwrap();
        assert_eq!(
            channel_from_marker(tmp.path(), None),
            Some(InstallChannel::Desktop)
        );
    }

    #[test]
    fn a_terminal_binary_inside_an_app_bundle_is_the_desktop_channel() {
        let config = tempfile::TempDir::new().unwrap();
        assert_eq!(
            classify_path(
                config.path(),
                Path::new("/x/Kimun.app/Contents/MacOS/kimun")
            ),
            InstallChannel::Desktop
        );
        assert_eq!(
            classify_path(
                config.path(),
                Path::new("/x/Kimun.app/Contents/MacOS/kimun-gui")
            ),
            InstallChannel::Bundle
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_into_an_app_bundle_is_the_desktop_channel() {
        let tmp = tempfile::TempDir::new().unwrap();
        let macos = tmp.path().join("Kimun.app").join("Contents").join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::write(macos.join("kimun"), b"owned").unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(macos.join("kimun"), bin.join("kimun")).unwrap();
        assert_eq!(
            classify_path(tmp.path(), &bin.join("kimun")),
            InstallChannel::Desktop
        );
    }

    /// A marker for the desktop app's install directory, in `tmp`.
    fn desktop_marker_for(tmp: &Path, install_dir: &Path) {
        write_desktop_marker(tmp, install_dir, "1.2.3").unwrap();
    }

    #[test]
    fn a_path_in_the_marker_directory_takes_the_marker_channel() {
        let tmp = tempfile::TempDir::new().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let kimun = bin.join(kimun_core::system::exe_name_for(
            kimun_core::system::HOST,
            "kimun",
        ));
        std::fs::write(&kimun, b"bin").unwrap();
        desktop_marker_for(tmp.path(), &bin);
        assert_eq!(classify_path(tmp.path(), &kimun), InstallChannel::Desktop);
    }

    #[test]
    fn the_desktop_app_in_the_marker_directory_is_on_the_desktop_channel_too() {
        // The marker names the folder of both apps: the desktop app there
        // updates both, through the desktop package.
        let tmp = tempfile::TempDir::new().unwrap();
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let gui = bin.join(kimun_core::system::exe_name_for(
            kimun_core::system::HOST,
            "kimun-gui",
        ));
        std::fs::write(&gui, b"bin").unwrap();
        desktop_marker_for(tmp.path(), &bin);
        assert_eq!(classify_path(tmp.path(), &gui), InstallChannel::Desktop);
    }

    #[test]
    fn a_path_in_another_directory_ignores_the_marker() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (bin, other) = (tmp.path().join("bin"), tmp.path().join("other"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let kimun = other.join(kimun_core::system::exe_name_for(
            kimun_core::system::HOST,
            "kimun",
        ));
        std::fs::write(&kimun, b"bin").unwrap();
        desktop_marker_for(tmp.path(), &bin);
        // A writable folder the user chose: the path heuristic's answer.
        assert_eq!(classify_path(tmp.path(), &kimun), InstallChannel::Direct);
    }

    #[test]
    fn the_desktop_channel_never_updates_itself() {
        assert!(!InstallChannel::Desktop.self_update_eligible());
        assert_eq!(InstallChannel::Desktop.upgrade_hint(), None);
    }

    #[test]
    fn a_written_marker_reads_back_with_a_backslash_path() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = r"C:\Users\me\AppData\Local\Programs\kimun";
        write_desktop_marker(tmp.path(), Path::new(dir), "1.2.3").unwrap();
        let marker = read_marker(tmp.path()).expect("the marker parses");
        assert_eq!(marker.channel, Some(InstallChannel::Desktop));
        assert_eq!(marker.install_dir.as_deref(), Some(Path::new(dir)));
    }

    #[test]
    fn a_marker_for_another_install_dir_is_ignored() {
        let dir = std::env::temp_dir().join(format!("kimun-channel-dir-{}", std::process::id()));
        let here = dir.join("here");
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&here).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(
            dir.join(MARKER_FILE),
            // `{:?}` escapes the backslashes of a Windows path: unescaped they
            // are TOML escape sequences, and the marker would not parse.
            format!(
                "channel = \"script\"\ninstall_dir = {:?}\n",
                here.display().to_string()
            ),
        )
        .unwrap();
        let here_canon = kimun_core::SystemPath::canonical(&here)
            .unwrap()
            .into_path_buf();
        let else_canon = kimun_core::SystemPath::canonical(&elsewhere)
            .unwrap()
            .into_path_buf();
        assert_eq!(
            channel_from_marker(&dir, Some(&here_canon)),
            Some(InstallChannel::Script)
        );
        assert_eq!(channel_from_marker(&dir, Some(&else_canon)), None);
        assert_eq!(channel_from_marker(&dir, None), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
