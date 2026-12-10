# The desktop app carries and updates the terminal app: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: the desktop release package carries the terminal app (`kimun`) of the same version. When the user asks, the desktop app installs it or takes it over. One desktop update then updates both apps.

Architecture: the release scripts put `kimun` into each desktop package. The shared crate is `kimun-notes` (lib `kimun_notes`). It gets the install channel `Desktop` and a function that classifies any path. It also gets the offer rules, the package download, and the install and takeover steps. Host file operations go through two new functions in `kimun_core::system`: a file swap with undo, and a link. The desktop app adds a package installer to its update backend. It also adds buttons to the Preferences row, a dialog that asks before a takeover, and a second button on the launch warning. With no option, the installers install the desktop package with an owned terminal app.

Tech stack: Rust, in the workspace crates `kimun_core`, `kimun-notes` and `kimun-gui`. The desktop app uses gpui-kit. The installers use POSIX shell and PowerShell. The release scripts use bash.

Spec: `design/specs/2026-12-10-terminal-app-update-design.md`. Decision record: `design/adr/0080-the-desktop-app-package-carries-and-owns-the-terminal-app.md`. Glossary: `CONTEXT.md` ("Owned terminal app", "Install channel", "GUI"), already amended.

## Decisions made while planning

These decisions are not in the spec. The user made the first one on 2026-12-10. The planner made the others, and each one has the smallest cost that satisfies the spec.

1. Installers with no option always install the whole desktop package with an owned terminal app. The old rule "update only the app that is already installed" goes. The rule that skips the desktop app on a Linux machine with no display also goes. `--tui` alone is the only way to install the standalone terminal app. `--tui --gui` together is the same as no option. (User decision.)
2. Every desktop archive, on all five platforms, holds `kimun`. The macOS `.tar.gz` also gets it, because `release-dist.sh assemble` is the same for all platforms. Only the `.dmg` is used for owned installs on macOS.
3. On every platform, the desktop self-update downloads the archive for each channel that is not a bundle (`Script`, `Direct`, `Desktop`). It uses the fixed GitHub address of the version that the user accepted. A raw macOS `kimun-gui` with the `Script` channel uses the archive too, but it never owns a terminal app.
4. The archive is read in memory with crates: `flate2` and `tar` on Linux and macOS, `zip` (deflate only) on Windows. No `tar` program is started.
5. The swap of files uses "rename aside, then rename in" for both binaries, with undo. It replaces `self_replace` for the desktop app only. The terminal app's own self-update does not change.
6. `TerminalApp::Installed` gains the `path` and the `channel` of the file that was found.
7. An owned install into a folder that is not on `PATH` is documented, not handled. The success toast names the path.

## Global constraints

- Every host file operation (rename, copy, remove, create a directory, link, a truncating write) goes through `kimun_core::system`. `.github/scripts/check-host-fs.py` enforces this in CI (`design/adr/0044`).
- No hard-coded `/` separator or `.md` extension. Use `kimun_core::system::exe_name_for(HOST, stem)` for binary names.
- Blocking work (network, files, processes) runs on the blocking pool, never on the UI thread.
- The desktop app never changes a terminal app on the `Brew`, `Cargo` or `Unknown` channel.
- The desktop app never installs the terminal app silently and never asks for an administrator password.
- A failed install, takeover or update leaves the old files and the old marker as they were.
- End-user text says "desktop app", "terminal app" and "the terminal app that comes with the desktop app". It never says GUI, TUI or owned.
- Text for end users follows the simple-english rules of this repository: no contractions, no semicolons.
- The fixed download address is `https://github.com/nico2sh/kimun/releases/download/kimun-notes-v<version>/<asset>`.
- The package asset is `kimun-gui-<version>-<platform>.tar.gz`, or `kimun-gui-<version>-windows-x64.zip` on Windows.
- The marker is `install.toml` in the config directory, with the fields `channel`, `install_dir` and `version`.
- GUI tests run with `--bin kimun-gui`. Shared-crate tests run with `-p kimun-notes --lib`. Run clippy and the tests through `rtk proxy`.
- The user commits by hand. Each task ends at a commit point: report the green result and stop. Do not commit.

## Review focus

These five conditions are what the spec implies but does not test. Each has a test in the task that owns the code.

1. A file `<target>.old` from an earlier swap is still there (on Windows a running exe cannot be removed). The next swap must still succeed. Test in Task 2.
2. The found `kimun` is itself a link (a link that an earlier takeover made, or a hand-made one). The swap replaces the link, never the file that the link points to. Test in Task 2.
3. On Windows, `install_dir` contains backslashes. A marker that the desktop app writes must parse again. Test in Task 3.
4. The version check after an install fails (the new `kimun` prints another version). The old file and the old marker come back byte for byte. Test in Task 7.
5. A desktop update where the marker says `desktop` but names another directory, or names the right directory without a `kimun` in it. The update replaces only `kimun-gui`. Test in Task 8.

---

### Task 1: Release packages carry the terminal app

Files:
- Modify: `.github/scripts/release-dist.sh` (`assemble`, about line 23)
- Modify: `.github/scripts/macos-bundle.sh`
- Modify: `.github/scripts/macos-sign.sh` (the app section, about line 190)
- Modify: `.github/scripts/verify-release-assets.sh`
- Modify: `.github/workflows/build.yml` (the step "Assemble the macOS app bundle", about line 138)
- Test: `.github/scripts/test-release-dist.sh`, `.github/scripts/test-macos-packaging.sh`, `.github/scripts/test-verify-release-assets.sh`

Interfaces:
- Produces: each `dist-gui/` holds `kimun[.exe]` next to `kimun-gui[.exe]`. `Kimun.app/Contents/MacOS/kimun` exists. Later tasks rely on the archive root names `kimun-gui[.exe]` and `kimun[.exe]`, and on the bundle path `Contents/MacOS/kimun`.
- New usage: `macos-bundle.sh GUI_BINARY TERMINAL_BINARY VERSION OUT_DIR`.

- [ ] Step 1: Write the failing script tests.
  - `test-release-dist.sh`: after `assemble` for each of the five platforms, `$out/dist-gui/kimun[.exe]` exists and has the bytes of `$bin/kimun[.exe]`. After `package`, `tar -tzf kimun-gui-<v>-linux-x64.tar.gz` lists `kimun`, and `unzip -Z1 kimun-gui-<v>-windows-x64.zip` lists `kimun.exe`.
  - `test-macos-packaging.sh`: the bundle holds an executable `Contents/MacOS/kimun` with the terminal binary's bytes. A missing terminal binary makes no bundle. The dry-run sign log shows a `codesign --force --options runtime --timestamp` line for `Contents/MacOS/kimun` before the line for the app.
  - `test-verify-release-assets.sh`: a desktop archive without `kimun[.exe]` fails with `does not hold kimun`. A desktop archive whose `kimun[.exe]` has other bytes than the raw `kimun-<v>-<platform>[.exe]` asset fails with `is not the terminal app of this release`.
- [ ] Step 2: Run `bash .github/scripts/test-release-dist.sh`, `bash .github/scripts/test-macos-packaging.sh` and `bash .github/scripts/test-verify-release-assets.sh`. Expected: each new case fails.
- [ ] Step 3: Change the scripts.
  - `release-dist.sh assemble`: also copy `$bin_dir/kimun$ext` into `$out/dist-gui/`. Update the header comment.
  - `macos-bundle.sh`: take the terminal binary as the second argument, check that it exists, copy it to `Contents/MacOS/kimun`, and `chmod +x` it.
  - `macos-sign.sh`: before the app is signed, sign `$app/Contents/MacOS/kimun` with the same `codesign --force --options runtime --timestamp --keychain "$keychain" --sign "$identity"` call, under `with_timeout 300`. Update the "What it does" comment.
  - `verify-release-assets.sh`: for each `kimun-gui` archive, the listing holds `kimun$ext`. Extract that entry to a temp file (`tar -xzf ... -O kimun` or `unzip -p ... kimun.exe`) and compare its `sha256sum` with the line for `kimun-$version-$p$ext` in `checksums-sha256.txt`. Equal bytes prove that it is the console program on Windows, because the raw asset is already checked to be one.
  - `build.yml`: pass `target/${{ matrix.target }}/release/kimun` as the new second argument.
- [ ] Step 4: Run the three script tests again and `shellcheck -s bash .github/scripts/*.sh`. Expected: all pass, no shellcheck findings.
- [ ] Step 5: Commit point. Report and stop.

### Task 2: A file swap with undo, and a link, in `kimun_core::system`

Files:
- Create: `core/src/system/file_swap.rs`
- Modify: `core/src/system/mod.rs` (declare the module, re-export the public items)
- Test: in `core/src/system/file_swap.rs`

Interfaces:
- Produces:
  - `pub enum SwapContent<'a> { Bytes(&'a [u8]), Link(&'a Path) }`. `Bytes` writes an executable file. `Link` writes a symbolic link to the given absolute path. `Link` on Windows returns `SystemError` with `ErrorKind::Unsupported`.
  - `pub fn swap_files(entries: &[(&Path, SwapContent<'_>)]) -> Result<FileSwap, SystemError>`
  - `#[must_use] pub struct FileSwap` with `pub fn commit(self)` and `pub fn undo(self) -> Result<(), SystemError>`.

Behavior that the tests pin:
1. For each entry, stage `<target>.new` next to the target: bytes through `replace_atomically` plus `make_executable`, or a symbolic link. A failure removes every staged file and changes nothing else.
2. For each entry in order: remove a stale `<target>.old` (best effort), rename an existing target to `<target>.old`, then rename `<target>.new` to the target. A failure undoes every entry that was done, in reverse order, and removes the staged files.
3. `commit` removes each `<target>.old`, best effort. On Windows the `.old` of a running exe stays until the next swap.
4. `undo` puts each `<target>.old` back, or removes a target that did not exist before.
5. The renames use `symlink_metadata`, so a target that is a link is moved as a link. The file it points to is never touched.

The private `swap_files_with(entries, rename: impl FnMut(&Path, &Path) -> std::io::Result<()>)` is the seam for the failure tests. `swap_files` calls it with `std::fs::rename`.

- [ ] Step 1: Write the failing tests:
  - `a_swap_replaces_each_target_and_commit_removes_the_old_files`
  - `a_swap_creates_a_target_that_did_not_exist`
  - `undo_restores_each_old_file_and_removes_a_new_one`
  - `a_failed_second_rename_restores_the_first_target` (the rename seam fails on the second call that moves `.new` into place, and the first target has its old bytes again)
  - `a_stale_old_file_does_not_stop_the_swap` (Review focus 1)
  - `a_target_that_is_a_link_is_replaced_and_its_file_is_untouched` (unix only, Review focus 2)
  - `a_link_entry_points_at_the_given_path` (unix only)
  - `a_link_entry_is_unsupported_on_windows` (windows only)
- [ ] Step 2: Run `rtk proxy cargo test -p kimun_core file_swap`. Expected: compile failure, because `swap_files` does not exist.
- [ ] Step 3: Implement `swap_files`, `swap_files_with`, `FileSwap::commit` and `FileSwap::undo` in `core/src/system/file_swap.rs`. Use `std::os::unix::fs::symlink` under `cfg(unix)`. Map I/O errors with `SystemError::io("swap", path, e)`.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun_core file_swap` and `python3 .github/scripts/check-host-fs.py`. Expected: both pass.
- [ ] Step 5: Commit point. Report and stop.

### Task 3: The `desktop` channel, and the channel of any path

Files:
- Modify: `tui/src/update/channel.rs`
- Modify: `tui/src/update/mod.rs` (re-exports, module doc)
- Test: in `tui/src/update/channel.rs`

Interfaces:
- Produces:
  - `InstallChannel::Desktop`. `self_update_eligible()` is false. `upgrade_hint()` is `None`.
  - `pub fn classify_path(config_dir: &Path, path: &Path) -> InstallChannel`, re-exported as `kimun_notes::update::classify_path`.
  - `pub fn write_desktop_marker(config_dir: &Path, install_dir: &Path, version: &str) -> Result<(), UpdateError>`, re-exported. It writes through `kimun_core::system::replace_atomically`.
  - `pub(crate) struct MarkerInfo { pub channel: Option<InstallChannel>, pub install_dir: Option<PathBuf> }` and `pub(crate) fn read_marker(config_dir: &Path) -> Option<MarkerInfo>`, for Task 8.

The rules of `classify_path`, in order:
1. Resolve `path` with `SystemPath::canonical`. If that fails, use the path as given.
2. If the path as given or the resolved path is inside `.app/Contents/MacOS/`: a resolved file named `kimun` is `Desktop`, anything else is `Bundle`.
3. If the marker's `install_dir` is the resolved parent directory, the marker's channel. `"desktop"` maps to `Desktop`.
4. The path heuristic of today (Homebrew, cargo, a writable directory is `Direct`, else `Unknown`), applied to the resolved path.

`detect()` for the running exe uses the same rules. It keeps its `OnceLock` cache for the heuristic only. Refactor `channel_from_exe_path()` into `channel_from_path(exe: &Path) -> InstallChannel` and call it from both.

The marker text that `write_desktop_marker` writes:

```toml
# Kimün install marker, written by the desktop app. Safe to delete: the apps
# then work out the install channel from the binary path.
channel = "desktop"
install_dir = <TOML string of install_dir>
version = "<version>"
```

Build the `install_dir` value with the `toml` crate's string serializer, so that Windows backslashes are escaped.

- [ ] Step 1: Write the failing tests:
  - `the_marker_may_name_the_desktop_channel`
  - `a_terminal_binary_inside_an_app_bundle_is_the_desktop_channel` (`/x/Kimun.app/Contents/MacOS/kimun` is `Desktop`, `/x/Kimun.app/Contents/MacOS/kimun-gui` is `Bundle`)
  - `a_link_into_an_app_bundle_is_the_desktop_channel` (unix only: a link in a temp directory that points to a file in `<tmp>/Kimun.app/Contents/MacOS/kimun`)
  - `a_path_in_the_marker_directory_takes_the_marker_channel`
  - `a_path_in_another_directory_ignores_the_marker`
  - `the_desktop_channel_never_updates_itself` (`!Desktop.self_update_eligible()`, `Desktop.upgrade_hint() == None`)
  - `a_written_marker_reads_back_with_a_backslash_path` (write with `install_dir` = `C:\Users\me\AppData\Local\Programs\kimun`, then `read_marker` gives that same path and `Some(Desktop)`. Review focus 3.)
- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib update::channel`. Expected: compile failure.
- [ ] Step 3: Implement the variant, `classify_path`, `channel_from_path`, `read_marker` and `write_desktop_marker`. Add `"desktop" => Some(InstallChannel::Desktop)` to `channel_from_marker`. Update the module doc's order of precedence.
- [ ] Step 4: Run the same test command. Then run `rtk proxy cargo clippy -p kimun-notes --all-targets -- -D warnings`. Expected: pass. Fix every exhaustive `match` on `InstallChannel` that the compiler names.
- [ ] Step 5: Commit point. Report and stop.

### Task 4: The terminal app on the `desktop` channel says "update the desktop app"

Files:
- Modify: `tui/src/logic/update.rs` (`UpdateOffer`, `offer()`, the texts)
- Modify: `tui/src/cli/commands/update.rs`
- Modify: `tui/src/components/dialogs/update_dialog.rs`
- Modify: `gui/src/workspace/update.rs` (exhaustive matches on `UpdateOffer`, about lines 416 and 429)
- Test: `tui/src/logic/update.rs`, `tui/src/components/dialogs/update_dialog.rs`

Interfaces:
- Consumes: `InstallChannel::Desktop` (Task 3).
- Produces:
  - `UpdateOffer::WithDesktopApp`. `offer(InstallChannel::Desktop, _)` returns it.
  - `pub const WITH_DESKTOP_APP_TEXT: &str = "This terminal app comes with the desktop app. Update the desktop app to update it.";`

- [ ] Step 1: Write the failing tests:
  - `the_desktop_channel_offers_the_desktop_app` in `logic/update.rs`: `offer(InstallChannel::Desktop, true) == UpdateOffer::WithDesktopApp`.
  - In `update_dialog.rs`: a dialog for a status on the `Desktop` channel has no install action, and its rendered text holds `WITH_DESKTOP_APP_TEXT`.
- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib update`. Expected: fail.
- [ ] Step 3: Implement:
  - `offer()`: check `Desktop` first, before the `Bundle` branch.
  - `kimun update`: replace the `self_update_eligible()` branch with a `match` on `logic::update::offer(status.channel, true)`. `WithDesktopApp` prints `WITH_DESKTOP_APP_TEXT` and returns `Ok(())`. The other arms keep today's output.
  - `UpdateAvailableDialog`: a new field `note: Option<&'static str>`, set to `WITH_DESKTOP_APP_TEXT` for `WithDesktopApp` and drawn where the upgrade hint is drawn.
  - `gui/src/workspace/update.rs`: `WithDesktopApp` shows `rules::DOWNLOAD_TEXT`. The desktop app never meets it, because Task 8 sends the `Desktop` channel to the package installer.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-notes --lib update` and `rtk proxy cargo check -p kimun-gui`. Expected: pass.
- [ ] Step 5: Commit point. Report and stop.

### Task 5: The lookup reports the channel, and the rules for the row

Files:
- Modify: `tui/src/update/terminal_app.rs` (`TerminalApp::Installed`, `detect`, the module doc)
- Modify: `tui/src/logic/update.rs` (the terminal app row section)
- Modify: `gui/src/workspace/update_tests.rs` (constructors of `TerminalApp::Installed`)
- Test: `tui/src/update/terminal_app.rs`, `tui/src/logic/update.rs`

Interfaces:
- Consumes: `classify_path` (Task 3).
- Produces:
  - `TerminalApp::Installed { version: String, path: PathBuf, channel: InstallChannel }`.
  - In `logic::update`:

```rust
pub struct DesktopInstall {
    /// The desktop app can replace itself: Script, Direct or Desktop on Linux
    /// and Windows, a Bundle in a writable folder on macOS.
    pub can_update: bool,
    /// The directory of the desktop app's own executable (Linux, Windows).
    pub exe_dir: Option<PathBuf>,
    pub host: kimun_core::system::Host,
}

pub enum TerminalAppAction { Nothing, Install, Takeover { path: PathBuf }, Owned }

pub fn terminal_app_action(app: &TerminalApp, desktop: &DesktopInstall, desktop_version: &str) -> TerminalAppAction;
```

  - Texts and labels:
    - `INSTALL_TERMINAL_APP_LABEL = "Install terminal app"`
    - `TAKE_OVER_LABEL = "Update with the desktop app"`
    - `MISMATCH_TAKE_OVER_LABEL = "Update the terminal app"`
    - `TERMINAL_APP_INSTALLING_TEXT = "Terminal app: installing…"`
    - `owned_text(version) -> "Terminal app: comes with the desktop app, version {version}"`
    - `takeover_title() -> "Update the terminal app with the desktop app?"`
    - `takeover_text(path, version) -> "The terminal app that comes with the desktop app, version {version}, replaces {path}. After that, `kimun update` tells you to update the desktop app."`
    - `owned_installed_text(version, path) -> "The terminal app at {path} is now version {version} and updates with the desktop app."`
    - `owned_failed_text(reason) -> "Cannot install the terminal app: {reason}"`

The rules of `terminal_app_action`. Every row is a test:

| `can_update` | found | channel | version vs desktop | host, place | result |
|---|---|---|---|---|---|
| false | any | any | any | any | `Nothing` |
| true | `NotInstalled` | | | | `Install` |
| true | `Installed` | `Desktop` | any | any | `Owned` |
| true | `Installed` | `Script` or `Direct` | same or older | Unix | `Takeover { path }` |
| true | `Installed` | `Script` or `Direct` | same or older | Windows, in `exe_dir` | `Takeover { path }` |
| true | `Installed` | `Script` or `Direct` | same or older | Windows, elsewhere | `Nothing` |
| true | `Installed` | `Script` or `Direct` | newer, or not plain `X.Y.Z` | any | `Nothing` |
| true | `Installed` | `Brew`, `Cargo`, `Bundle`, `Unknown` | any | any | `Nothing` |
| true | `VersionUnknown` | | | | `Nothing` |

`terminal_app_text` keeps its signature. For `channel == Desktop` it returns `owned_text(version)`.

- [ ] Step 1: Write the failing tests: one test per table row in `logic/update.rs` (name each one after its row, for example `a_brew_terminal_app_is_never_taken_over`). In `terminal_app.rs`, `a_found_terminal_app_reports_its_path_and_channel` (a temp directory gives `Direct`). Add `an_owned_terminal_app_says_it_comes_with_the_desktop_app` for `terminal_app_text`.
- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib update`. Expected: compile failure.
- [ ] Step 3: Implement. In `detect`, fill `path` with the found file and `channel` with `classify_path(config_dir, &file)`. Rewrite the module doc of `tui/src/update/terminal_app.rs`: lookup stays read-only, and the install lives in `update::owned` (Task 7).
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-notes --lib update` and `rtk proxy cargo test -p kimun-gui --bin kimun-gui terminal_app`. Expected: pass.
- [ ] Step 5: Commit point. Report and stop.

### Task 6: Download a desktop package of a given version

Files:
- Create: `tui/src/update/package.rs`
- Modify: `tui/src/update/apply.rs` (make `checksum_for`, `hex_sha256` and `download_bytes` `pub(super)`)
- Modify: `tui/src/update/github.rs` (export `TAG_PREFIX` as `pub(super)`)
- Modify: `tui/src/update/platform.rs` (`package_asset_name`)
- Modify: `tui/Cargo.toml`
- Test: in `tui/src/update/package.rs`, `tui/src/update/platform.rs`

Interfaces:
- Produces:
  - `pub fn package_asset_name(version: &str) -> Option<String>` in `platform.rs`: `kimun-gui-<v>-<platform>.tar.gz`, or `.zip` on Windows.
  - `pub struct Package { pub desktop: Vec<u8>, pub terminal: Option<Vec<u8>> }`
  - `pub fn download_package(version: &str) -> Result<Package, UpdateError>`, re-exported from `update`.
  - `pub(crate) fn read_package(archive: &[u8]) -> Result<Package, UpdateError>`, the seam for the tests.
  - A new error `UpdateError::BadPackage(String)` with the text `the desktop package is damaged: {0}`.

Dependencies:

```toml
[target.'cfg(not(windows))'.dependencies]
flate2 = "1"
tar = "0.4"

[target.'cfg(windows)'.dependencies]
zip = { version = "2", default-features = false, features = ["deflate"] }
```

Remove `flate2` from `[dev-dependencies]`, because it is now a normal dependency on Unix. A clip fetch test uses it. If that test also runs on Windows, keep `flate2` in `[dev-dependencies]` too.

`download_package` gets `checksums-sha256.txt` and the asset from `https://github.com/nico2sh/kimun/releases/download/kimun-notes-v<version>/<name>`. It checks the digest with `checksum_for` before it reads the archive. `read_package` reads only the root entries `kimun-gui[.exe]` and `kimun[.exe]`, without a leading `./`, each capped at `MAX_DOWNLOAD_BYTES`. A missing `kimun-gui` is `BadPackage`. A missing `kimun` is `terminal: None`.

- [ ] Step 1: Write the failing tests. Build each archive in memory in the test, with `tar` and `flate2` on Unix or with `zip` on Windows:
  - `a_package_gives_both_binaries`
  - `a_package_without_the_terminal_app_gives_none`
  - `a_package_without_the_desktop_app_is_bad`
  - `an_entry_in_a_subfolder_is_not_a_binary` (`share/kimun` is ignored)
  - `the_package_asset_is_the_desktop_archive` in `platform.rs`
- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib update::package`. Expected: compile failure.
- [ ] Step 3: Implement `package.rs` and `package_asset_name`.
- [ ] Step 4: Run the test command again. If the target `x86_64-pc-windows-gnu` is installed, also run `rtk proxy cargo check --workspace --target x86_64-pc-windows-gnu`. If it is not installed, say so in the report, because the Windows CI job checks it. Expected: pass.
- [ ] Step 5: Commit point. Report and stop.

### Task 7: Install or take over the terminal app

Files:
- Create: `tui/src/update/owned.rs`
- Modify: `tui/src/update/mod.rs` (the module, the re-exports, the module doc)
- Test: in `tui/src/update/owned.rs`

Interfaces:
- Consumes: `swap_files`, `SwapContent` and `FileSwap` from Task 2. `write_desktop_marker` from Task 3. `download_package` from Task 6. `VersionProbe` and `ProcessProbe` from `terminal_app.rs`.
- Produces:

```rust
pub enum OwnedMode { Install, Takeover { found: PathBuf } }

/// Where the owned copy comes from.
pub enum TerminalSource {
    /// macOS: the `kimun` inside the running `Kimun.app`. `link_dir` is where a
    /// fresh install puts its link (`~/.local/bin`).
    Bundle { inner: PathBuf, link_dir: PathBuf },
    /// Linux and Windows: the binary from the package, placed in `install_dir`
    /// (the desktop app's own directory).
    Bytes { bytes: Vec<u8>, install_dir: PathBuf },
}

pub struct OwnedDone { pub path: PathBuf, pub version: String }

pub fn install_owned(
    mode: &OwnedMode,
    source: &TerminalSource,
    config_dir: &Path,
    desktop_version: &str,
) -> Result<OwnedDone, String>;

pub(crate) fn install_owned_with(/* same */, probe: &dyn VersionProbe) -> Result<OwnedDone, String>;

/// The real source for the running desktop app: on macOS the bundle's inner
/// `kimun`, elsewhere the download of `desktop_version`'s package.
pub fn terminal_source(desktop_exe: &Path, desktop_version: &str) -> Result<TerminalSource, String>;
```

The steps of `install_owned_with`:

| source | mode | swap entries | marker `install_dir` | path checked |
|---|---|---|---|---|
| `Bytes` | `Install` | `(install_dir/kimun, Bytes)` | `install_dir` | `install_dir/kimun` |
| `Bytes` | `Takeover`, found in `install_dir` | `(found, Bytes)` | `install_dir` | `found` |
| `Bytes` | `Takeover`, found elsewhere (Unix) | `(install_dir/kimun, Bytes)`, then `(found, Link(install_dir/kimun))` | `install_dir` | `found` |
| `Bundle` | `Install` | `(link_dir/kimun, Link(inner))` | `link_dir` | `link_dir/kimun` |
| `Bundle` | `Takeover` | `(found, Link(inner))` | parent of `found` | `found` |

1. Read the old marker bytes with `kimun_core::system::read_file`.
2. `swap_files(entries)`.
3. `write_desktop_marker`. On failure, `undo` the swap.
4. Run the probe on the path checked. A version other than `desktop_version` is an error. Then `undo` the swap and put the old marker back. If there was no old marker, remove the new one.
5. On success, `commit` the swap and return `OwnedDone`.

Use `exe_name_for(HOST, "kimun")` for the file name.

`terminal_source` on macOS: `inner` is the parent of `desktop_exe` joined with `kimun`. If the marker names an `install_dir`, that directory is `link_dir`. Else `link_dir` is `~/.local/bin`, built from `kimun_core::system::home()`. On Linux and Windows: `install_dir` is the resolved parent of `desktop_exe`, and `bytes` is `download_package(desktop_version)?.terminal`. A package without the terminal app is the error `this release has no terminal app in the desktop package`.

- [ ] Step 1: Write the failing tests. Use temp directories, a fake probe, and fake bytes:
  - `a_fresh_install_puts_kimun_in_the_install_dir_and_writes_the_marker`
  - `a_takeover_in_the_install_dir_replaces_the_file`
  - `a_takeover_elsewhere_links_the_old_path_to_the_owned_copy` (Unix only)
  - `a_bundle_install_links_into_the_app` (Unix only, with a fake `Kimun.app/Contents/MacOS/kimun`)
  - `a_wrong_version_after_the_swap_restores_the_file_and_the_marker` (Review focus 4: compare bytes before and after, for the file and the marker)
  - `a_wrong_version_on_a_fresh_install_removes_the_new_file_and_the_new_marker`
- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib update::owned`. Expected: compile failure.
- [ ] Step 3: Implement `owned.rs`.
- [ ] Step 4: Run the test command and `python3 .github/scripts/check-host-fs.py`. Expected: both pass.
- [ ] Step 5: Commit point. Report and stop.

### Task 8: The desktop self-update installs the package

Files:
- Modify: `tui/src/update/apply.rs` (a new `apply_package`)
- Modify: `tui/src/update/mod.rs` (re-export)
- Create: `gui/src/bundle/package.rs` (the real `PackageInstaller`)
- Modify: `gui/src/bundle/backend.rs` (route the channels), `gui/src/bundle/mod.rs` (module and doc)
- Modify: where the desktop app builds `DesktopUpdates` (find the call of `DesktopUpdates::new`) to pass the package installer
- Test: `tui/src/update/apply.rs`, `gui/src/bundle/backend.rs`

Interfaces:
- Consumes: `download_package` (Task 6), `swap_files` (Task 2), `read_marker` (Task 3).
- Produces:
  - `pub fn apply_package(version: &str, desktop_exe: &Path, config_dir: &Path) -> Result<(), UpdateError>`
  - `pub(crate) fn package_entries(package: &Package, desktop_exe: &Path, marker: Option<&MarkerInfo>) -> Vec<(PathBuf, Vec<u8>)>`, the pure seam for the tests.
  - In the desktop app: `pub(crate) trait PackageInstaller: Send + Sync { fn install(&self, version: &str) -> Result<String, String>; }`
  - `DesktopUpdates::new(inner, bundle, package: Option<Arc<dyn PackageInstaller>>)`.

The rules of `package_entries`:
- Always `(desktop_exe, package.desktop)`.
- If all of these are true, also `(dir/kimun, terminal)`: the marker says `Desktop`, its `install_dir` resolves to the parent of `desktop_exe`, `dir/kimun` exists, and `package.terminal` is `Some`.

`apply_package` calls `download_package(version)`, then `swap_files` over the entries, then `commit`. A swap error is `UpdateError::Replace`.

The routing in `DesktopUpdates`:
- `Bundle` with a bundle installer: the bundle installer, as today.
- `Script`, `Direct` or `Desktop` with a package installer, and `DESKTOP_BINARY_PUBLISHED`: offer `Install`, and install through the package installer with `status.latest`.
- Anything else: `inner`, as today.

The real `PackageInstaller` calls `apply_package(version, current_exe, config_dir)` and returns `version`. Build it under `cfg(not(test))` only, as `system::detect()` does for the bundle.

- [ ] Step 1: Write the failing tests:
  - In `apply.rs`: `only_the_desktop_app_is_replaced_without_a_desktop_marker`, `both_apps_are_replaced_with_a_desktop_marker_for_this_dir`, `a_desktop_marker_for_another_dir_replaces_only_the_desktop_app` (Review focus 5), `a_desktop_marker_without_kimun_in_the_dir_replaces_only_the_desktop_app` (Review focus 5), `a_package_without_the_terminal_app_replaces_only_the_desktop_app`.
  - In `backend.rs`: `the_desktop_channel_installs_through_the_package`, `a_script_install_installs_through_the_package`, `a_brew_install_never_uses_the_package`, `a_bundle_still_uses_the_bundle_installer`.
- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib update::apply` and `rtk proxy cargo test -p kimun-gui --bin kimun-gui bundle`. Expected: fail.
- [ ] Step 3: Implement the functions, the routing and the real installer. Update the module docs of `gui/src/bundle/mod.rs` and `backend.rs`.
- [ ] Step 4: Run the two test commands again. Expected: pass.
- [ ] Step 5: Commit point. Report and stop.

### Task 9: The desktop app: Preferences row, dialog and launch warning

Files:
- Modify: `gui/src/workspace/terminal_app.rs` (the lookup result, the installer seam, the flows, the module doc)
- Modify: `gui/src/workspace/preferences.rs` (the row and its button, a new event)
- Modify: `gui/src/workspace.rs` (`ToastAction`, `show_flash`, `flash_toast`, `flash_error_until_closed`)
- Test: a new `gui/src/workspace/terminal_app_tests.rs`

Interfaces:
- Consumes: from Task 5, `TerminalApp` with `path` and `channel`, `DesktopInstall`, `TerminalAppAction`, `terminal_app_action` and the texts. From Task 7, `install_owned`, `terminal_source`, `OwnedMode` and `OwnedDone`.
- Produces:
  - `TerminalAppLookup::find(&self) -> (TerminalApp, DesktopInstall)`. The real lookup builds `DesktopInstall` from `update::detect(config_dir)` on Linux and Windows, and from `bundle::system::detect().is_some()` on macOS.
  - `TerminalAppRow::Found { app: TerminalApp, action: TerminalAppAction }` and `TerminalAppRow::Installing`.
  - `pub(crate) trait TerminalAppInstaller: Send + Sync { fn install(&self, mode: OwnedMode) -> Result<OwnedDone, String>; }`. The real one is built under `cfg(not(test))` only. Tests set a fake with `set_terminal_app_installer`.
  - `PreferencesEvent::InstallTerminalApp` and `PreferencesEvent::TakeOverTerminalApp { path: PathBuf }`.
  - `Workspace::start_owned_install(&mut self, mode: OwnedMode, cx: &mut Context<Self>)` and `Workspace::confirm_takeover(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>)`.
  - Toasts take more than one action: `show_flash(text, error, actions: Vec<ToastAction>, cx)` and `flash_error_until_closed(text, actions: Vec<ToastAction>, cx)`. The first button keeps the id `TOAST_ACTION_ID`. The second gets `TOAST_SECOND_ACTION_ID = "toast-action-2"`. Both sit on the one row under the message.

The behavior:
- The row: `Install` shows `INSTALL_TERMINAL_APP_LABEL`. `Takeover` shows `TAKE_OVER_LABEL`. `Owned` shows `owned_text` with no button. `Nothing` shows today's text with no button.
- `InstallTerminalApp` starts the install at once. `TakeOverTerminalApp` opens a kit `AlertDialog` with `window.open_alert_dialog` (as `confirm_delete` in `gui/src/workspace/file_dialogs.rs` does). The title is `takeover_title()`, the description is `takeover_text(path, CURRENT_VERSION)`, the ok button is "Update" and the cancel button is "Cancel". Ok starts the takeover.
- `start_owned_install` sets the row to `Installing` and runs the installer on the blocking pool. Success flashes `owned_installed_text(done.version, done.path)`. If Preferences is open, success also starts the lookup again. Failure flashes `owned_failed_text(reason)` as an error. A second request while one runs does nothing.
- The launch warning: when the action is `Takeover`, the toast has two buttons. The first is `MISMATCH_TAKE_OVER_LABEL` and opens the takeover dialog. The second is `MISMATCH_DISMISS_LABEL` and stores the pair. For every other action the warning is as it is today.

- [ ] Step 1: Write the failing GUI tests, with a fake lookup and a fake installer:
  - `the_row_offers_an_install_when_no_terminal_app_is_found`
  - `the_row_offers_a_takeover_for_an_older_script_install`
  - `the_row_shows_an_owned_terminal_app_without_a_button`
  - `the_install_button_installs_and_shows_the_new_version`
  - `a_failed_install_shows_the_reason`
  - `the_takeover_asks_first_and_cancel_changes_nothing`
  - `the_launch_warning_offers_the_takeover_before_the_dismissal`
  - `the_launch_warning_without_a_takeover_keeps_one_button`
- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui terminal_app`. Expected: fail.
- [ ] Step 3: Implement. Read the gpui-kit and gpui-kit-design-guides skills before you change the row, the dialog and the toast. Rewrite the module doc of `gui/src/workspace/terminal_app.rs`. The new rule: only a request from the user makes the window install or take over the terminal app (ADR-0080).
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui`. Expected: pass. If one unrelated test fails, run the suite again before you debug (a known flake, about one run in three under load).
- [ ] Step 5: Commit point. Report and stop.

### Task 10: The installers set up an owned terminal app

Files:
- Modify: `install.sh`
- Modify: `install.ps1`
- Test: `.github/scripts/test-install.sh`, `.github/scripts/test-install.ps1`

The new option rules, in both installers:

| options | result |
|---|---|
| none, or `--tui --gui` | the desktop package with an owned terminal app, marker `channel = "desktop"` |
| `--tui` | the standalone terminal app, marker `channel = "script"`, as today |
| `--gui` | the desktop app only, with no `kimun`. An existing `"desktop"` marker keeps its channel. Else the channel is `"script"`, as today |
| `--uninstall` | both apps, as today, and a `kimun` link too |
| `--uninstall --gui` | the desktop app. With a `desktop` marker, also `kimun` |

Remove the "update only the app that is installed" block (`install.sh` `main` at about line 545, and `install.ps1` at about line 79). Remove the Linux "no display" skip (`install.sh` `main`, about line 588). Remove the best-effort desktop branch of a default run. If the desktop package fails, the default run now fails.

The owned terminal app in a default run:
- Linux: extract `kimun-gui`, `kimun` and `share/` from `kimun-gui-<v>-<platform>.tar.gz` and install both binaries into `INSTALL_DIR`.
- macOS: install `Kimun.app` from the `.dmg` as today. Then `ln -sfn "$apps/Kimun.app/Contents/MacOS/kimun" "$INSTALL_DIR/kimun"`. A release without a `.dmg` fails with a message that names `--tui`.
- Windows: extract `kimun-gui.exe` and `kimun.exe` from the zip, and move each into place with the existing rename-aside steps.
- Then write the marker with `channel = "desktop"` and `install_dir`.
- If `command -v kimun` (or `Get-Command kimun`) resolves to another path than the owned one, print: `Note: another kimun comes first on your PATH: <path>. The terminal app that comes with the desktop app is <owned path>.` Remove nothing.

- [ ] Step 1: Write the failing installer tests, with the fake releases that the test scripts already build (add `kimun` into the fake desktop archives):
  - a default run installs both binaries from the desktop archive and writes `channel = "desktop"`
  - a default run on macOS (the test's Darwin stub) makes the link into `Kimun.app` (`test-install.sh` only)
  - a default run over a script install replaces `kimun` and changes the marker to `desktop`
  - `--tui` writes `channel = "script"` and does not download the desktop archive
  - `--gui` alone keeps an existing `desktop` marker
  - `--uninstall --gui` with a `desktop` marker removes `kimun` too
  - with another `kimun` first on `PATH`, a default run prints the note
  - remove or rewrite the tests of the removed rules ("update only what is installed", "no display", "desktop is best effort")
- [ ] Step 2: Run `bash .github/scripts/test-install.sh`. If `pwsh` is installed, run `pwsh -NoProfile -File .github/scripts/test-install.ps1`. If it is not installed, say so in the report, because the Windows CI job runs it. Expected: the new cases fail.
- [ ] Step 3: Change both installers and their header comments.
- [ ] Step 4: Run both test scripts again and `shellcheck -s bash release.sh .github/scripts/*.sh`. Expected: pass.
- [ ] Step 5: Commit point. Report and stop.

### Task 11: User documentation

Files:
- Modify: `docs/content/getting-started/installation.md`
- Modify: `docs/content/using-kimun/desktop-app.md`
- Modify: `docs/content/getting-started/troubleshooting.md`
- Modify: `docs/content/using-kimun/cli.md`, the part about `kimun update`. If the page has no such part, skip this file.

Content:
- Installation: the installer with no option installs the desktop app and the terminal app that comes with it. `--tui` installs only the terminal app. `--gui` installs only the desktop app. The desktop download now contains the terminal app.
- Desktop app: the terminal app row in Preferences > Display, with its two buttons. The dialog that asks before a takeover. The meaning of "comes with the desktop app". One desktop update updates both apps. Brew and cargo installs are never changed.
- Troubleshooting:
  - On macOS, after you move `Kimun.app` or put it in the Trash, `kimun` says "no such file". Give the command that removes the link, `rm ~/.local/bin/kimun`, and the command that makes it again, `ln -sfn /Applications/Kimun.app/Contents/MacOS/kimun ~/.local/bin/kimun`.
  - Another `kimun` (brew, cargo) earlier on `PATH` hides the one that comes with the desktop app. Tell the user how to find it (`command -v kimun`, `Get-Command kimun`).
  - A desktop app in a folder that is not on `PATH`: the terminal app lands next to it. Add that folder to `PATH`, or use the installer.
- `kimun update` on the terminal app that comes with the desktop app prints the text that says to update the desktop app.

- [ ] Step 1: Write the pages. Follow the simple-english rules.
- [ ] Step 2: Run `zola build` in `docs/`. Expected: success with no broken links.
- [ ] Step 3: Commit point. Report and stop.

### Task 12: Full gate run

- [ ] Step 1: Run the gate set of `.github/workflows/check.yml`. Expected: every command passes.

```bash
cargo fmt --all -- --check
rtk proxy cargo clippy --workspace --all-targets -- -D warnings
rtk proxy cargo test -p kimun_core
rtk proxy cargo test -p kimun-notes --lib
rtk proxy cargo test -p kimun-gui --bin kimun-gui
cargo doc --no-deps --workspace
bash .github/scripts/check-logic-layer.sh
python3 .github/scripts/check-host-fs.py
python3 .github/scripts/check-design-records.py
python3 .github/scripts/check-agent-guidance.py
bash .github/scripts/test-verify-release-assets.sh
bash .github/scripts/test-release-dist.sh
bash .github/scripts/test-macos-packaging.sh
bash .github/scripts/test-install.sh
bash .github/scripts/test-sign-release.sh
(cd docs && zola build)
```

- [ ] Step 2: Report the result per gate to the user, with the hand checks that stay open:
  - the signed and notarized macOS `.dmg` with the inner `kimun`: install, takeover, and a bundle update
  - a takeover on Linux of a script install
  - a desktop update on Windows while `kimun.exe` runs in a terminal

## Amendment, 2026-12-10: the launch warning for an owned terminal app at another version

The Task 5 review found a gap. A terminal app on the `desktop` channel can end up at another version than the desktop app, for example after a failed update. The Preferences row then says that the terminal app comes with the desktop app. But the launch warning said "Run `kimun update` in a terminal", and on that channel `kimun update` tells the user to update the desktop app.

The user decided: on the `desktop` channel, the launch warning tells the user to update the desktop app. Task 9 builds this. `mismatch_text` takes the channel into account, and a test covers the `desktop` channel. A row action that installs the matching copy again is not part of this plan.

## Amendment, 2026-12-10: release order and Linux machines with no display

The Task 10 review found two results that the plan did not name.

First, `docs.yml` publishes the installers from `main`. Until a release carries the terminal app in the desktop package, every run with no option fails. The user decided: a release-order rule, with no fallback in the scripts. The release with the terminal app comes from `main`, so the installers reach `main` first. `.github/RELEASING.md` says to merge the code and installers with no change under `docs/`, to push nothing under `docs/` until the next app release is published, and to merge the documentation (Task 11) after it. The deploy after that release build publishes the new installers.

Second, the plan removed the Linux "no display" skip. A run with no option on a server then installs the desktop app and the `desktop` channel, and `kimun update` there tells the user to update a desktop app that cannot run. The user decided to keep the skip. On Linux with neither `DISPLAY` nor `WAYLAND_DISPLAY`, a run with no option installs the terminal app alone, on the `script` channel, with a plain note that names `--tui --gui`. Named options do not skip. `install.ps1` is not changed. `test-install.sh` covers the skip.
