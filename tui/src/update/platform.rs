//! Compile-time release-platform identity, matching the asset names produced by
//! `build.yml`. Returns `None` on a target kimün does not
//! publish binaries for, which forces notify-only with no self-update path.

use std::path::Path;

use kimun_core::system::{Host, SystemError, path_to_string};

/// The release platform string for this build (`linux-x64`, `linux-arm64`,
/// `macos-x64`, `macos-arm64`, `windows-x64`), or `None` if kimün publishes no binary for
/// this target.
pub fn platform() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x64")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("linux-arm64")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("macos-x64")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("macos-arm64")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("windows-x64")
    } else {
        None
    }
}

/// The name an executable goes by on `host` — `kimun` against `kimun.exe`.
pub fn exe_name_for(host: Host, stem: &str) -> String {
    match host {
        Host::Unix => stem.to_string(),
        Host::Windows => format!("{stem}.exe"),
    }
}

/// Marks a file executable.
///
/// A unix permission bit and nothing at all on Windows, where executability
/// comes from the extension. The updater replaces its own binaries, which is
/// host work with no vault content, so it lives here and not in core
/// (design/adr/0093).
pub fn make_executable(path: &Path) -> Result<(), SystemError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path)
            .map_err(|e| io_error("read permissions of", path, e))?
            .permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms)
            .map_err(|e| io_error("set permissions on", path, e))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// A [`SystemError::Io`] for a failed filesystem call on `path`.
pub(super) fn io_error(action: &'static str, path: &Path, source: std::io::Error) -> SystemError {
    SystemError::Io {
        action,
        path: path_to_string(path),
        source,
    }
}

/// Which of kimün's two apps is updating itself. Each has its own raw-binary
/// asset on every release, and must only ever replace itself with its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    /// The terminal app, `kimun`.
    Terminal,
    /// The desktop app, `kimun-gui`.
    Desktop,
}

impl Product {
    /// The binary's (and the asset's) name stem.
    pub fn stem(self) -> &'static str {
        match self {
            Self::Terminal => "kimun",
            Self::Desktop => "kimun-gui",
        }
    }

    /// The executable's file name on this host: the stem, with `.exe` on
    /// Windows.
    pub fn exe_name(self) -> String {
        exe_name_for(kimun_core::system::HOST, self.stem())
    }
}

/// The folder the install script puts the apps in on macOS and Linux, under
/// `home`: `~/.local/bin`.
pub(crate) fn user_bin_dir(home: &std::path::Path) -> std::path::PathBuf {
    home.join(".local").join("bin")
}

/// Name of the raw binary release asset of `product` for `version` on this
/// platform, e.g. `kimun-0.18.0-linux-x64` or `kimun-gui-0.18.0-linux-x64` (or
/// `…-windows-x64.exe`). `None` on unsupported platforms. Must match what
/// `build.yml` uploads (and `verify-release-assets.sh` checks).
pub fn binary_asset_name(product: Product, version: &str) -> Option<String> {
    let platform = platform()?;
    let ext = if cfg!(target_os = "windows") {
        ".exe"
    } else {
        ""
    };
    Some(format!("{}-{version}-{platform}{ext}", product.stem()))
}

/// Name of the desktop app's signed macOS `.dmg` release asset for `version`
/// on this platform, e.g. `kimun-gui-0.18.0-macos-arm64.dmg`. `None` on
/// unsupported platforms. Must match what `build.yml` uploads (and
/// `verify-release-assets.sh` checks).
pub fn bundle_asset_name(version: &str) -> Option<String> {
    let platform = platform()?;
    Some(format!(
        "{}-{version}-{platform}.dmg",
        Product::Desktop.stem()
    ))
}

/// Name of the desktop package release asset for `version` on this platform:
/// `kimun-gui-<version>-<platform>.tar.gz`, or `.zip` on Windows. It holds
/// both apps (design/adr/0080). `None` on unsupported platforms. Must match
/// what `release-dist.sh` packages (and `verify-release-assets.sh` checks).
pub(crate) fn package_asset_name(version: &str) -> Option<String> {
    let platform = platform()?;
    let ext = if cfg!(target_os = "windows") {
        "zip"
    } else {
        "tar.gz"
    };
    Some(format!(
        "{}-{version}-{platform}.{ext}",
        Product::Desktop.stem()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_name_follows_the_host() {
        assert_eq!(exe_name_for(Host::Unix, "nvim"), "nvim");
        assert_eq!(exe_name_for(Host::Windows, "nvim"), "nvim.exe");
    }

    #[test]
    fn make_executable_is_ok_on_every_host() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("kimun");
        std::fs::write(&file, b"#!/bin/sh\n").unwrap();

        make_executable(&file).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755, "got {:o}", mode & 0o777);
        }
    }

    #[test]
    fn the_package_asset_is_the_desktop_archive() {
        let Some(platform) = platform() else {
            assert_eq!(package_asset_name("1.2.3"), None);
            return;
        };
        let ext = if cfg!(target_os = "windows") {
            "zip"
        } else {
            "tar.gz"
        };
        assert_eq!(
            package_asset_name("1.2.3").as_deref(),
            Some(format!("kimun-gui-1.2.3-{platform}.{ext}").as_str())
        );
    }

    #[test]
    fn each_app_has_its_own_asset_name() {
        let Some(platform) = platform() else { return };
        let ext = if cfg!(target_os = "windows") {
            ".exe"
        } else {
            ""
        };
        assert_eq!(
            binary_asset_name(Product::Terminal, "1.2.3").as_deref(),
            Some(format!("kimun-1.2.3-{platform}{ext}").as_str())
        );
        assert_eq!(
            binary_asset_name(Product::Desktop, "1.2.3").as_deref(),
            Some(format!("kimun-gui-1.2.3-{platform}{ext}").as_str())
        );
    }

    #[test]
    fn the_bundle_asset_is_the_desktop_dmg() {
        let Some(platform) = platform() else { return };
        assert_eq!(
            bundle_asset_name("1.2.3").as_deref(),
            Some(format!("kimun-gui-1.2.3-{platform}.dmg").as_str())
        );
    }

    #[test]
    fn the_desktop_name_is_never_the_terminals() {
        // The terminal app's asset name is a prefix of the desktop's glob
        // (`kimun-*`), never equal to it: an exact-name lookup cannot mix them up.
        assert_ne!(
            binary_asset_name(Product::Terminal, "9.9.9"),
            binary_asset_name(Product::Desktop, "9.9.9")
        );
    }
}
