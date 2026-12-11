# Release Assets Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every installer gets the checked bytes of a named file of release V from one module, behind one fetch seam.

**Architecture:** A new module `tui/src/update/assets.rs` holds the fetch seam `AssetSource` with two adapters: `GitHubAssets` (ureq, the fixed release address) and `FolderAssets` (a folder, for tests). Its main call `verified_asset(source, version, asset)` checks the version, reads the digest from the release's `checksums-sha256.txt`, downloads the file and compares. The raw binary update, the package update, the owned install and the macOS bundle all use it for the version that the user saw. The release lookup (`ReleaseProvider`) does not change.

**Tech Stack:** Rust, `kimun_notes` (crate `tui`), `kimun-gui` (crate `gui`), ureq, sha2, `tempfile` in tests.

**Spec:** There is no separate spec. The source is the leader's handoff for architecture review candidate 2 and the user's answers below. The rules come from design/adr/0014, design/adr/0056, design/adr/0057 and design/adr/0080.

## Decisions made while planning

The user made these decisions on 2026-12-10:

1. Every installer installs exactly the version V that the user saw. It downloads release V from its fixed address. A release that came out after the check does not change the install. `confirm_version` in `gui/src/bundle/system.rs` goes away.
2. Only tests use `FolderAssets`. The shipped apps read no new environment variable.
3. The rehearsal script does not run the Rust updater in this plan. That is later work.
4. Only the file download moves behind the seam. `ReleaseProvider`, `manifest::resolve` and the GitHub API fallback stay as they are.

The planner decided these points:

5. Every download checks against the checksums file of release V. The manifest's per-file digests are no longer used for downloads. The manifest lists the same GitHub addresses (`browser_download_url` in `.github/scripts/release_manifest.py`), so only the source of the digest changes.
6. An adapter reports a missing file as `UpdateError::MissingAsset(name)`: HTTP 404 for `GitHubAssets`, `NotFound` for `FolderAssets`. A release without the file then gives `NoChecksum(name)` (no line in the checksums file) or `MissingAsset(name)`. The existing desktop error text in `install_error` covers both.
7. The public functions keep a form without a source and use `GitHubAssets`. A crate-internal `_with` form takes `&dyn AssetSource`, as `install_owned_with` does today. Tests call the `_with` form.
8. `self_update` still replaces only the running executable through `self_replace`, so no test runs it end to end. Its download goes through `verified_asset`, which the tests cover.

## Visible changes

These changes are allowed by the refactor rule because each one is named, tested and reported:

- V1: Two updates install the version that the user saw: the desktop app's raw binary update (`SystemUpdates::install`) and the terminal app's in-app update (`UpdateFlow::Apply` in `tui/src/app_screen/editor.rs`). Today they install the newest release at install time. `kimun update` already installs the version it showed, so it does not change.
- V2: The macOS bundle installs the version that the user saw. Today it refuses and tells the user to check for updates again.
- V3: The raw binary and the bundle image make one more small download, the checksums file of release V. Today the manifest gives their digest.

## Global Constraints

- Do not reopen design/adr/0013, 0014, 0056, 0057 or 0080. ureq and the hand-rolled self-update stay. The manifest stays an optimization over the GitHub API.
- Keep `self_replace`, `kimun_core::system::swap_files` and `BundleSwap` as they are.
- Keep `manifest::resolve`, `package::read_package`, `install_owned_with` with its `VersionProbe` seam, `UpdateMachine` with the `UpdateBackend` seam, and `route.rs` as they are.
- Asset names stay in `tui/src/update/platform.rs`. Candidate 4 owns them.
- Host file work goes through `kimun_core::system` (design/adr/0044). `FolderAssets` only reads files.
- Keep the download cap `MAX_DOWNLOAD_BYTES` (256 MiB) in both adapters.
- New glossary terms go into `CONTEXT.md`.
- The user commits by hand. Do not commit. Stop after each task and report.
- Never write an absolute local path such as `/home/...` into a design record.
- GUI tests run with `--bin kimun-gui`. TUI tests run with `--lib`.

## Review Focus

1. A version that is not a plain `X.Y.Z` (for example `1.2.3/../x` or `1.2.3-beta.1`). Expected: `NoRelease` before any fetch, from every installer. Pinned in Task 1.
2. A release with no line for the file in its checksums file. Expected: `NoChecksum(name)`, and the large file is never fetched. Pinned in Task 1.
3. A file with other bytes than its checksum. Expected: `ChecksumMismatch`, and no file on disk changes. Pinned in Task 1 and Task 2.
4. A package update where the swap cannot write. Expected: the desktop app and the owned `kimun` keep their old bytes. Pinned in Task 2.
5. A newer release that comes out between the check and the install. Expected: the installer installs V (V1, V2). Pinned in Task 3 with a source that serves only V.

---

### Task 1: The asset module and its two adapters

**Files:**
- Create: `tui/src/update/assets.rs`
- Modify: `tui/src/update/apply.rs` (move `download_bytes`, `checksum_for`, `hex_sha256`, `MAX_DOWNLOAD_BYTES` and `CHECKSUMS_ASSET` into `assets.rs`)
- Modify: `tui/src/update/mod.rs` (declare the module, add `assets()` next to `provider()`, update the doc of `provider()`)

**Interfaces:**
- Consumes: `github::download_url` (`tui/src/update/github.rs:16`), `parse_version`, `http_get`, `UpdateError`.
- Produces:

```rust
// tui/src/update/assets.rs
pub(crate) const CHECKSUMS_ASSET: &str = "checksums-sha256.txt";
pub(crate) const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;

/// Where the files of a release come from. Blocking. Unchecked bytes, at most
/// MAX_DOWNLOAD_BYTES. A file that the release does not have is MissingAsset(asset).
pub(crate) trait AssetSource: Send + Sync {
    fn fetch(&self, version: &str, asset: &str) -> Result<Vec<u8>, UpdateError>;
}

/// The release's fixed GitHub address (github::download_url), through http_get.
pub(crate) struct GitHubAssets;

/// A folder that holds the files of one release, by their names (the layout of
/// the release build's artifacts folder). It ignores `version`. Tests only.
#[cfg(test)]
pub(crate) struct FolderAssets { pub dir: PathBuf }

/// The bytes of `asset` of release `version`, only when they match the line for
/// `asset` in that release's checksums file. Fetches the checksums file first.
pub(crate) fn verified_asset(
    source: &dyn AssetSource, version: &str, asset: &str,
) -> Result<Vec<u8>, UpdateError>;

// tui/src/update/mod.rs
/// The single switch point for where release files come from (provider() is the
/// one for the release lookup).
pub(crate) fn assets() -> GitHubAssets;
```

`verified_asset` returns `NoRelease` for a `version` that `parse_version` refuses, before any fetch. Then it fetches `CHECKSUMS_ASSET` and finds the line with `checksum_for`. If there is no line, it returns `NoChecksum(asset)`. Then it fetches `asset`. If the digests differ, it returns `ChecksumMismatch { expected, actual }`. `GitHubAssets::fetch` maps a ureq status 404 to `MissingAsset(asset)`.

- [ ] **Step 1: Write the failing tests in `tui/src/update/assets.rs`**

```rust
/// A source that records each fetch and serves `files` by name.
struct Recorded { files: HashMap<String, Vec<u8>>, asked: Mutex<Vec<String>> }

fn release_with(name: &str, bytes: &[u8]) -> Recorded; // the file plus a checksums file with its line

#[test]
fn a_file_that_matches_its_checksum_is_returned() {
    let src = release_with("kimun-1.2.3-linux-x64", b"bin");
    assert_eq!(verified_asset(&src, "1.2.3", "kimun-1.2.3-linux-x64").unwrap(), b"bin");
    assert_eq!(*src.asked.lock().unwrap(), ["checksums-sha256.txt", "kimun-1.2.3-linux-x64"]);
}

#[test]
fn other_bytes_are_a_checksum_mismatch() {
    // checksums line for b"bin", file holds b"evil": Err(ChecksumMismatch { .. }).
}

#[test]
fn no_checksum_line_stops_before_the_file_is_fetched() {
    // checksums file without the name: Err(NoChecksum(name)); asked == ["checksums-sha256.txt"].
}

#[test]
fn a_version_that_is_not_plain_is_refused_before_any_fetch() {
    for v in ["1.2.3/../x", "1.2.3-beta.1", "latest", ""] {
        // Err(NoRelease); asked is empty.
    }
}

#[test]
fn the_folder_source_reads_files_by_name_and_reports_a_missing_one() {
    // tmp with "a.txt": FolderAssets { dir }.fetch("1.2.3", "a.txt") == b"..."
    // fetch("1.2.3", "nope") is Err(MissingAsset("nope")).
}
```

Move the tests of `checksum_for` and `hex_sha256` from `apply.rs` to `assets.rs`. Delete the tests of `expected_digest` and `download_verified`.

- [ ] **Step 2: Run the tests and make sure that they fail**

Run: `cargo test -p kimun-notes --lib update::assets`
Expected: FAIL, because `verified_asset` does not exist.

- [ ] **Step 3: Implement `assets.rs` by the interfaces above**

- [ ] **Step 4: Run the tests and make sure that they pass**

Run: `cargo test -p kimun-notes --lib update::`
Expected: PASS. `apply.rs` still compiles with the old download functions until Task 2 and Task 3 remove them.

- [ ] **Step 5: Stop and report to the user. Do not commit.**

---

### Task 2: The package update and the owned install use the module

**Files:**
- Modify: `tui/src/update/package.rs` (`download_package` at about line 36)
- Modify: `tui/src/update/apply.rs` (`apply_package` at about line 59)
- Modify: `tui/src/update/owned.rs` (`terminal_source` at about line 216)

**Interfaces:**
- Consumes: `AssetSource`, `verified_asset`, `assets()`, `FolderAssets` (Task 1).
- Produces:

```rust
pub(crate) fn download_package(source: &dyn AssetSource, version: &str) -> Result<Package, UpdateError>;
pub fn apply_package(version: &str, desktop_exe: &Path, config_dir: &Path) -> Result<(), UpdateError>; // unchanged, uses assets()
pub(crate) fn apply_package_with(source: &dyn AssetSource, version: &str, desktop_exe: &Path,
                                 config_dir: &Path) -> Result<(), UpdateError>;
pub fn terminal_source(desktop_exe: &Path, desktop_version: &str, config_dir: &Path)
    -> Result<TerminalSource, String>; // unchanged, uses assets()
pub(crate) fn terminal_source_with(source: &dyn AssetSource, desktop_exe: &Path,
                                   desktop_version: &str, config_dir: &Path)
    -> Result<TerminalSource, String>;
```

`download_package` becomes `verified_asset(source, version, &name)` plus `read_package`. Make the test helper `archive` in `package.rs` `pub(crate)` under `cfg(test)`, so that the tests of `apply.rs` and `owned.rs` can build a package.

- [ ] **Step 1: Write the failing tests**

In `tui/src/update/apply.rs`:

```rust
#[test]
fn a_package_update_replaces_the_desktop_app_and_the_owned_terminal_app() {
    // tmp/release: the package archive (archive(&[("kimun-gui", b"gui-2"), ("kimun", b"tui-2")]))
    //   under package_asset_name("1.2.3"), and checksums-sha256.txt with its line.
    // tmp/bin: kimun-gui = b"gui-1", kimun = b"tui-1"; write_desktop_marker(tmp/config, tmp/bin, "1.2.2").
    // apply_package_with(&FolderAssets { dir: tmp/release }, "1.2.3", &bin/kimun-gui, &tmp/config)
    // then bin/kimun-gui == b"gui-2" and bin/kimun == b"tui-2".
}

#[test]
fn a_package_with_a_bad_checksum_changes_nothing() {
    // Same layout, but the checksums line is for other bytes:
    // Err(ChecksumMismatch { .. }); bin/kimun-gui == b"gui-1"; bin/kimun == b"tui-1".
}

#[cfg(unix)]
#[test]
fn a_package_update_that_cannot_write_keeps_both_old_files() {
    // bin set to 0o555 (skip the assert as root): Err(_); both files keep their old bytes.
    // Restore 0o755 before the TempDir drops.
}
```

In `tui/src/update/owned.rs` (not on macOS, where the source is the bundle):

```rust
#[cfg(not(target_os = "macos"))]
#[test]
fn the_owned_terminal_app_comes_from_the_package_of_this_version() {
    // FolderAssets release as above; terminal_source_with(&src, &bin/kimun-gui, "1.2.3", &config)
    // == Ok(TerminalSource::Bytes { bytes: b"tui-2".to_vec(), install_dir: canonical(bin) }).
}
```

Rewrite `a_version_that_is_not_plain_is_refused_before_any_download` in `package.rs` with a recording source.

- [ ] **Step 2: Run the tests and make sure that they fail**

Run: `cargo test -p kimun-notes --lib update::`
Expected: FAIL, because the `_with` functions do not exist.

- [ ] **Step 3: Implement the interfaces above**

- [ ] **Step 4: Run the tests and make sure that they pass**

Run: `cargo test -p kimun-notes --lib update::`
Expected: PASS.

- [ ] **Step 5: Stop and report to the user. Do not commit.**

---

### Task 3: The raw binary update and the bundle install version V

**Files:**
- Modify: `tui/src/update/apply.rs` (`self_update` at about line 33, and delete `download_verified`, `expected_digest` and `download_bytes`)
- Modify: `tui/src/update/mod.rs` (`apply` at about line 186, `download_asset` at about line 194, `install` at about line 228, the module docs)
- Modify: `tui/src/update/provider.rs` (module doc: the lookup only)
- Modify: `tui/src/logic/update.rs` (`SystemUpdates::install` at about line 752)
- Modify: `tui/src/cli/commands/update.rs:39`
- Modify: `tui/src/app_screen/editor.rs:1293-1310`
- Modify: `gui/src/bundle/system.rs` (`SystemBundleInstaller::install`, delete `confirm_version` and its test)

**Interfaces:**
- Consumes: `verified_asset`, `assets()` (Task 1).
- Produces:

```rust
// tui/src/update/apply.rs
pub fn self_update(version: &str, product: Product) -> Result<(), UpdateError>;
pub(crate) fn binary_bytes(source: &dyn AssetSource, version: &str, product: Product)
    -> Result<Vec<u8>, UpdateError>; // binary_asset_name, then verified_asset

// tui/src/update/mod.rs
pub fn apply(version: &str, product: Product) -> Result<(), UpdateError>;
pub fn download_asset(version: &str, asset_name: &str) -> Result<Vec<u8>, UpdateError>; // verified_asset(&assets(), ..)
pub async fn install(version: String, product: Product) -> Result<(), UpdateError>;
```

`SystemUpdates::install` calls `update::apply(&status.latest, product)` and returns `status.latest`. It no longer calls `fetch_latest`. `kimun update` passes `status.latest`. In `editor.rs`, `UpdateFlow::Apply` takes the version from `self.update`. With no known update, it flashes "Update failed: no update is known. Check for updates again." and starts no download. `SystemBundleInstaller::install(app, version)` calls `update::download_asset(version, &name)`. It maps `MissingAsset(name)` and `NoChecksum(name)` of the image to the text that the bundle installer uses today for a release with no macOS image (unchanged).

`LatestRelease::assets` and `Asset` stay, because `ReleaseProvider` and the manifest still fill them. No installer reads them after this task. Say that in the doc of `provider.rs`.

- [ ] **Step 1: Write the failing tests**

In `tui/src/update/apply.rs`:

```rust
#[test]
fn the_raw_binary_is_the_one_of_the_version_asked_for() {
    // A FolderAssets release that holds only version 1.2.3's raw binary for Product::Terminal
    // (binary_asset_name(Product::Terminal, "1.2.3")) and its checksums line.
    // binary_bytes(&src, "1.2.3", Product::Terminal) == the file's bytes.
    // binary_bytes(&src, "1.2.4", Product::Terminal) is Err(NoChecksum(_)) (V1: nothing newer is taken).
}
```

In `tui/src/logic/update.rs`, keep the test that `SystemUpdates::install` refuses every route other than `ReplaceBinary` without a network call.

In `tui/src/app_screen/editor.rs` tests, add `apply_without_a_known_update_starts_no_download`: with `update = None`, `UpdateFlow::Apply` sends the flash text above and no `UpdateFlow::Applied`.

- [ ] **Step 2: Run the tests and make sure that they fail**

Run: `cargo test -p kimun-notes --lib`
Expected: FAIL, because `binary_bytes` does not exist.

- [ ] **Step 3: Implement the interfaces above, and update every caller**

- [ ] **Step 4: Run the tests and make sure that they pass**

Run: `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`
Expected: PASS. If one random GUI test fails under load, run the suite again before you debug it (a known flake).

- [ ] **Step 5: Stop and report to the user. Do not commit.**

---

### Task 4: Glossary, docs and the full gate run

**Files:**
- Modify: `CONTEXT.md` (the `### Updates` section)
- Modify: the module docs of `tui/src/update/mod.rs`, `tui/src/update/apply.rs`, `tui/src/update/package.rs` and `gui/src/bundle/system.rs`

- [ ] **Step 1: Add the glossary entry after "Install route" in `CONTEXT.md`**

```markdown
**Release assets**:
The files of one release version, such as the raw binaries, the desktop packages, the macOS image and `checksums-sha256.txt`. Every installer gets them from one module (`tui/src/update/assets.rs`). It fetches a file through an **asset source** (GitHub, or a folder in tests) and returns it only when it matches the line in that release's checksums file. An installer always asks for the version that the user saw, never for "the newest".
```

- [ ] **Step 2: Update the module docs**

The doc of `provider()` and `provider.rs` says that the provider covers the release lookup only. The doc of `assets()` says that it is the switch point for the release files. The doc of `package.rs` and `apply.rs` points to `verified_asset`. The doc of `gui/src/bundle/system.rs` no longer mentions `confirm_version`.

- [ ] **Step 3: Run the full gate set from `.github/workflows/check.yml`**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p kimun-notes --lib
cargo test -p kimun-gui --bin kimun-gui
cargo test -p kimun-core
python3 .github/scripts/check-host-fs.py
python3 .github/scripts/check-design-records.py
```

Read `check.yml` again for gates that this list does not name, and run them too. Run clippy and the tests through `rtk proxy` to see the full output.
Expected: every gate passes.

- [ ] **Step 4: Stop and report to the user, with V1, V2 and V3 named. Do not commit.**

Two hand checks stay open. The first is a real update from GitHub, because the tests use a folder. The second is the macOS bundle on a Mac. Say so in the report.
