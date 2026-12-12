# Install Route Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One module answers "how does this binary update itself, and can the desktop app own a terminal app". Every caller reads its answer.

**Architecture:** A new module `tui/src/update/route.rs` takes the product, the executable path, the config directory and the operating system. It returns one `InstallRoute`. Bundle detection and the writability probe move into `tui/src/update`. `UpdateStatus` carries the route in place of the channel. `offer`, `DesktopUpdates`, `SystemUpdates::install` and the terminal app row read the route. The rules of design/adr/0013, 0056 and 0080 do not change. Only the place where they live changes.

**Tech Stack:** Rust, `kimun_notes` (crate `tui`), `kimun-gui` (crate `gui`), `tempfile` in tests.

**Spec:** There is no separate spec. The source is the leader's handoff for architecture review candidate 1 and the user's answers below. The rules come from design/adr/0013, design/adr/0056 and design/adr/0080.

## Decisions made while planning

The user made these decisions on 2026-12-10:

1. A raw `kimun-gui` on macOS outside `Kimun.app` has the channel `script`, `direct` or `desktop`. It replaces only its own binary from the raw `kimun-gui` asset, as before ADR 0080. It never owns a terminal app. This fixes the disagreement: today its update installs the desktop package, but the terminal app row says that it cannot own a terminal app.
2. `UpdateStatus` carries `route: InstallRoute` and loses `channel`. The tests change from `.channel(...)` to `.route(...)`.
3. The interface is the review design. No design-it-twice comparison.

The planner decided these points:

4. The kill switch `DESKTOP_BINARY_PUBLISHED` moves into `route.rs`. `logic::update` re-exports it. The route applies it, so `Frontend::binary_published` and `UpdateBackend::binary_published` go away.
5. The bundle route needs a writable bundle folder. A bundle in a read-only folder gets `Download`, as today. The kill switch does not turn off the bundle route, as today.
6. The route reads the channel from `channel.rs` (`detect` for the running executable, `classify_path` for any other path). `InstallChannel` stays. The terminal app row still uses the channel of the `kimun` that it found.
7. `package_entries` in `tui/src/update/apply.rs` keeps the owned `kimun` rule. The `Package` route carries only the desktop executable.

## Visible changes

These changes are allowed by the refactor rule because each one is named, tested and reported:

- V1: A raw macOS desktop app on `script`, `direct` or `desktop` downloads the raw `kimun-gui` asset, not the package archive. The offer is still `Install`. The terminal app row still offers nothing.
- V2: With the kill switch off (`DESKTOP_BINARY_PUBLISHED = false`), a desktop app on the `desktop` channel offers `Download`. Today it shows the terminal app text "This terminal app comes with the desktop app". No release ships with the switch off.

## Global Constraints

- Do not reopen design/adr/0013, 0014, 0056 or 0080.
- Keep `kimun_core::system::swap_files`, `BundleSwap` and `self_replace` as they are.
- Keep `UpdateMachine`, `BundleSignature`, `BundleSwap`, `install_owned_with` and `terminal_app::detect` as they are.
- Host file work goes through `kimun_core::system` (design/adr/0044, `.github/scripts/check-host-fs.py`). The route module can read files and metadata. The writability probe keeps today's `File::create` plus `kimun_core::system::remove_file`.
- New glossary terms go into `CONTEXT.md`.
- The user commits by hand. Do not commit. Stop after each task and report.
- Never write an absolute local path such as `/home/...` into a design record.
- GUI tests run with `--bin kimun-gui`. TUI tests run with `--lib`.

## Review Focus

1. A raw macOS desktop app (V1). Expected: `ReplaceBinary`, `Install` offer, and no owned terminal app. Pinned in Task 1 and Task 4.
2. A bundle in a read-only folder. Expected: `Download`, and the terminal app row offers nothing. Pinned in Task 1 and Task 4.
3. A link such as `~/.local/bin/kimun` into `Kimun.app/Contents/MacOS/kimun`. Expected: the terminal app gets `WithDesktopApp`. Pinned in Task 1.
4. The kill switch off. Expected: no `Package` and no desktop `ReplaceBinary`, but the bundle route stays. Pinned in Task 1 (the rule table takes the switch as an argument).
5. The running route is read at each check and each time Preferences open. Expected: the module probes each folder once per process, and no probe file stays behind. Pinned in Task 1.

---

### Task 1: The route module

**Files:**
- Create: `tui/src/update/route.rs`
- Modify: `tui/src/update/channel.rs` (replace `is_app_bundle_path` at about line 156, share `dir_is_writable` at about line 289)
- Modify: `tui/src/update/mod.rs` (declare the module, re-export)

**Interfaces:**
- Consumes: `channel::detect`, `channel::classify_path`, `InstallChannel`, `Product` (`tui/src/update/platform.rs`).
- Produces:

```rust
// tui/src/update/route.rs
pub const DESKTOP_BINARY_PUBLISHED: bool = true; // moved from logic::update, doc kept

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os { MacOs, Windows, Linux } // Linux stands for every other Unix
impl Os { pub const RUNNING: Os = /* cfg!(target_os) */; }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallRoute {
    ReplaceBinary,                                  // self_replace of the product's raw asset
    Package { exe: PathBuf },                       // desktop package over `exe` (resolved)
    Bundle { app: PathBuf },                        // swap `Kimun.app` at `app`
    PackageManager { command: Option<&'static str> },
    WithDesktopApp,                                 // the owned terminal app
    Download,                                       // the releases page
}
impl InstallRoute {
    /// Whether a desktop app on this route can own a terminal app: Package or Bundle.
    pub fn owns_terminal_app(&self) -> bool;
}

pub fn install_route(product: Product, exe: &Path, config_dir: &Path, os: Os) -> InstallRoute;
pub fn running_route(product: Product, config_dir: &Path) -> InstallRoute;

// tui/src/update/channel.rs
pub fn installed_bundle(exe: &Path) -> Option<PathBuf>; // moved from gui/src/bundle/mod.rs
pub(crate) fn dir_is_writable(dir: &Path) -> bool;      // the one probe
```

`tui/src/update/mod.rs` re-exports `InstallRoute`, `Os`, `install_route`, `running_route`, `installed_bundle` and `DESKTOP_BINARY_PUBLISHED`.

The rule table lives in one private function, so that tests can pass the kill switch and a fake probe:

```rust
fn route_for(
    product: Product,
    channel: InstallChannel,
    exe: &Path,          // resolved when resolving worked
    os: Os,
    published: bool,     // DESKTOP_BINARY_PUBLISHED in real calls
    writable: &dyn Fn(&Path) -> bool,
) -> InstallRoute;
```

The rules of `route_for`:

| product | channel | os | route |
|---|---|---|---|
| any | Brew, Cargo, Unknown | any | `PackageManager { command: channel.upgrade_hint() }` |
| Terminal | Desktop | any | `WithDesktopApp` |
| Terminal | Bundle | any | `Download` |
| Terminal | Script, Direct | any | `ReplaceBinary` |
| Desktop | Bundle | MacOs | `installed_bundle(exe)` is `Some(app)` and `writable(app.parent())`: `Bundle { app }`. Otherwise: `Download` |
| Desktop | Bundle | Windows, Linux | `Download` |
| Desktop | Script, Direct, Desktop | Windows, Linux | `published`: `Package { exe }`. Otherwise: `Download` |
| Desktop | Script, Direct, Desktop | MacOs | `published`: `ReplaceBinary`. Otherwise: `Download` (decision 1) |

`install_route` resolves `exe` with `kimun_core::SystemPath::canonical`. If that fails, it uses `exe` as given. It takes the channel from `classify_path` and probes with `dir_is_writable`. `running_route` uses `std::env::current_exe`, `channel::detect` (its cached heuristic) and `Os::RUNNING`. It keeps the bundle folder probe in a per-process memo (`OnceLock<bool>`), because the running bundle's folder does not change. Without a current executable, `running_route` returns `PackageManager { command: None }`, the answer for `Unknown`.

`classify` in `channel.rs` uses `installed_bundle(raw).is_some() || installed_bundle(resolved).is_some()` in place of the string test. `channel_from_path` calls the shared `dir_is_writable`. If no caller of `InstallChannel::self_update_eligible` remains after Task 2, delete it. `upgrade_hint` stays.

- [ ] **Step 1: Write the failing tests in `tui/src/update/route.rs`**

```rust
const ALL_OS: [Os; 3] = [Os::MacOs, Os::Windows, Os::Linux];
fn yes(_: &Path) -> bool { true }
fn no(_: &Path) -> bool { false }

#[test]
fn package_managers_keep_their_command() {
    for os in ALL_OS { for product in [Product::Terminal, Product::Desktop] {
        assert_eq!(route_for(product, InstallChannel::Brew, Path::new("/x/kimun"), os, true, &yes),
                   InstallRoute::PackageManager { command: Some("brew upgrade kimun") });
        assert_eq!(route_for(product, InstallChannel::Cargo, Path::new("/x/kimun"), os, true, &yes),
                   InstallRoute::PackageManager { command: Some("cargo install kimun-notes") });
        assert_eq!(route_for(product, InstallChannel::Unknown, Path::new("/x/kimun"), os, true, &yes),
                   InstallRoute::PackageManager { command: None });
    }}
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

#[test]
fn a_desktop_app_outside_macos_installs_the_package() {
    for os in [Os::Windows, Os::Linux] { for c in [InstallChannel::Script, InstallChannel::Direct, InstallChannel::Desktop] {
        assert_eq!(route_for(Product::Desktop, c, Path::new("/x/kimun-gui"), os, true, &yes),
                   InstallRoute::Package { exe: PathBuf::from("/x/kimun-gui") });
        assert_eq!(route_for(Product::Desktop, c, Path::new("/x/kimun-gui"), os, false, &yes),
                   InstallRoute::Download); // V2 for Desktop
    }}
}

#[test]
fn a_raw_desktop_app_on_macos_replaces_its_binary_and_owns_nothing() {
    for c in [InstallChannel::Script, InstallChannel::Direct, InstallChannel::Desktop] {
        let r = route_for(Product::Desktop, c, Path::new("/Users/me/.local/bin/kimun-gui"), Os::MacOs, true, &yes);
        assert_eq!(r, InstallRoute::ReplaceBinary); // V1
        assert!(!r.owns_terminal_app());
        assert_eq!(route_for(Product::Desktop, c, Path::new("/u/kimun-gui"), Os::MacOs, false, &yes),
                   InstallRoute::Download);
    }
}

#[test]
fn a_bundle_swaps_only_from_a_writable_folder() {
    let exe = Path::new("/Applications/Kimun.app/Contents/MacOS/kimun-gui");
    let r = route_for(Product::Desktop, InstallChannel::Bundle, exe, Os::MacOs, true, &yes);
    assert_eq!(r, InstallRoute::Bundle { app: PathBuf::from("/Applications/Kimun.app") });
    assert!(r.owns_terminal_app());
    // The kill switch does not turn the bundle off.
    assert_eq!(route_for(Product::Desktop, InstallChannel::Bundle, exe, Os::MacOs, false, &yes), r);
    assert_eq!(route_for(Product::Desktop, InstallChannel::Bundle, exe, Os::MacOs, true, &no),
               InstallRoute::Download);
    assert_eq!(route_for(Product::Desktop, InstallChannel::Bundle, exe, Os::Linux, true, &yes),
               InstallRoute::Download);
}

#[test]
fn only_package_and_bundle_own_a_terminal_app() {
    assert!(InstallRoute::Package { exe: PathBuf::from("/x") }.owns_terminal_app());
    for r in [InstallRoute::ReplaceBinary, InstallRoute::WithDesktopApp, InstallRoute::Download,
              InstallRoute::PackageManager { command: None }] {
        assert!(!r.owns_terminal_app(), "{r:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_into_the_bundle_is_the_owned_terminal_app() {
    // tmp/Kimun.app/Contents/MacOS/kimun, and tmp/bin/kimun linking to it.
    // install_route(Product::Terminal, &bin_kimun, tmp, Os::MacOs) == WithDesktopApp
}

#[cfg(unix)]
#[test]
fn a_bundle_in_a_read_only_folder_downloads() {
    // tmp/apps/Kimun.app/Contents/MacOS/kimun-gui, tmp/apps set to 0o555.
    // install_route(Product::Desktop, &exe, tmp, Os::MacOs) == Download (skip the assert as root,
    // like gui/src/bundle/system.rs does today). Restore 0o755 before the TempDir drops.
}

#[test]
fn the_writability_probe_leaves_no_file() {
    // dir_is_writable(tmp) is true and tmp is empty after it.
    // dir_is_writable(tmp/"nope") is false.
}
```

Move the tests of `installed_bundle` from `gui/src/bundle/mod.rs` and the probe tests from `gui/src/bundle/system.rs` (writable, missing, read-only) next to the code in `channel.rs`. Keep the existing `channel.rs` tests green, with `is_app_bundle_path` asserts rewritten to `installed_bundle(..).is_some()`.

- [ ] **Step 2: Run the tests and make sure that they fail**

Run: `cargo test -p kimun-notes --lib update::route`
Expected: FAIL, because `route_for` and `InstallRoute` do not exist.

- [ ] **Step 3: Implement `route.rs` and the `channel.rs` changes by the interfaces above**

- [ ] **Step 4: Run the tests and make sure that they pass**

Run: `cargo test -p kimun-notes --lib update::`
Expected: PASS, with the old `channel.rs` tests too.

- [ ] **Step 5: Stop and report to the user. Do not commit.**

---

### Task 2: The update status carries the route

**Files:**
- Modify: `tui/src/update/mod.rs` (`UpdateStatus` at about line 89, `check` at about line 117, `build_status`, `status_for`)
- Modify: `tui/src/logic/update.rs` (`Frontend`, `DESKTOP_BINARY_PUBLISHED`, `offer` at about line 92, `UpdateBackend` at about line 691, `SystemUpdates`, `ScriptedUpdates`, tests)
- Modify: `tui/src/cli/commands/update.rs:16-30`
- Modify: `tui/src/components/dialogs/update_dialog.rs:69` and its tests
- Modify: the test helpers that build an `UpdateStatus`: `tui/src/app_screen/editor.rs:5033`, `tui/src/components/dialogs/mod.rs:869`

**Interfaces:**
- Consumes: `InstallRoute`, `running_route`, `DESKTOP_BINARY_PUBLISHED` from Task 1.
- Produces:

```rust
pub struct UpdateStatus { pub current: String, pub latest: String, pub route: InstallRoute,
                          pub update_available: bool, pub dismissed: bool }
pub fn check(config_dir: &Path, product: Product, force: bool) -> Result<Option<UpdateStatus>, UpdateError>;
pub fn status_for(config_dir: &Path, product: Product, latest: &LatestRelease) -> UpdateStatus;

// logic::update
pub use crate::update::DESKTOP_BINARY_PUBLISHED;
pub fn offer(route: &InstallRoute) -> UpdateOffer;
pub trait UpdateBackend { /* binary_published removed */
    fn offer(&self, status: &UpdateStatus) -> UpdateOffer { offer(&status.route) } }
impl ScriptedUpdates { pub fn route(self, route: InstallRoute) -> Self; } // replaces .channel()
```

`offer` maps `ReplaceBinary`, `Package` and `Bundle` to `Install`, `PackageManager { command }` to `PackageManager { command }`, `WithDesktopApp` to `WithDesktopApp`, and `Download` to `Download`. `Frontend::binary_published` goes away. `Frontend::product` stays. `SystemUpdates::check` passes `self.frontend.product()`. `SystemUpdates::install` installs only on `InstallRoute::ReplaceBinary`, and refuses every other route with today's refusal text (unchanged). `ScriptedUpdates::from_spec("managed")` sets `PackageManager { command: Some("brew upgrade kimun") }`. The default scripted route is `ReplaceBinary` (today: `Direct`).

- [ ] **Step 1: Rewrite the `offer` tests in `tui/src/logic/update.rs` (about lines 1040-1090) as a route table**

```rust
#[test]
fn the_offer_follows_the_route() {
    use InstallRoute as R;
    assert_eq!(offer(&R::ReplaceBinary), UpdateOffer::Install);
    assert_eq!(offer(&R::Package { exe: PathBuf::from("/x/kimun-gui") }), UpdateOffer::Install);
    assert_eq!(offer(&R::Bundle { app: PathBuf::from("/A/Kimun.app") }), UpdateOffer::Install);
    assert_eq!(offer(&R::PackageManager { command: Some("brew upgrade kimun") }),
               UpdateOffer::PackageManager { command: Some("brew upgrade kimun") });
    assert_eq!(offer(&R::WithDesktopApp), UpdateOffer::WithDesktopApp);
    assert_eq!(offer(&R::Download), UpdateOffer::Download);
}

#[test]
fn the_system_backend_installs_only_a_binary_replacement() {
    // For every route except ReplaceBinary, SystemUpdates::new(Frontend::Desktop).install(&status)
    // returns today's refusal Err without a network call.
}
```

Delete the `updates_from_package` test (about line 1840). Task 1 covers its rules. Change each `status(.., InstallChannel::X, ..)` helper call to the matching route: `Direct` and `Script` to `ReplaceBinary`, `Brew` to `PackageManager { command: Some("brew upgrade kimun") }`, `Bundle` to `Download`, `Desktop` to `WithDesktopApp`. The expected values of the machine tests stay the same.

- [ ] **Step 2: Run the tests and make sure that they fail to compile**

Run: `cargo test -p kimun-notes --lib logic::update`
Expected: FAIL, because `offer` still takes a channel.

- [ ] **Step 3: Make the changes of the Interfaces block. Update the CLI and the TUI dialog to `rules::offer(&status.route)`.**

- [ ] **Step 4: Run the tests and make sure that they pass**

Run: `cargo test -p kimun-notes --lib` and `cargo clippy -p kimun-notes --all-targets -- -D warnings`
Expected: PASS, no warnings. The GUI crate does not compile yet. Task 3 fixes it.

- [ ] **Step 5: Stop and report to the user. Do not commit.**

---

### Task 3: The desktop backend routes by the route

**Files:**
- Modify: `gui/src/bundle/backend.rs` (the whole routing part and its tests)
- Modify: `gui/src/bundle/system.rs` (drop `replaceable_bundle`, `folder_writable`, `once` and their tests)
- Modify: `gui/src/bundle/package.rs`
- Modify: `gui/src/bundle/mod.rs` (drop `installed_bundle`, update the module doc)
- Modify: `gui/src/bundle/relaunch.rs:63` (use `kimun_notes::update::installed_bundle`)
- Modify: `gui/src/workspace/update.rs:176-201` (`default_backend`, `bundle_installer`)
- Modify: `gui/src/workspace/update_tests.rs` (`.channel(InstallChannel::Brew)` at lines 465 and 1146)

**Interfaces:**
- Consumes: `UpdateStatus::route`, `InstallRoute` (Tasks 1 and 2).
- Produces:

```rust
pub(crate) trait BundleInstaller: Send + Sync {
    fn install(&self, app: &Path, version: &str) -> Result<String, String>;
}
pub(crate) trait PackageInstaller: Send + Sync {
    fn install(&self, exe: &Path, version: &str) -> Result<String, String>;
}
impl DesktopUpdates {
    pub(crate) fn new(inner: Arc<dyn UpdateBackend>,
                      bundle: Option<Arc<dyn BundleInstaller>>,
                      package: Option<Arc<dyn PackageInstaller>>) -> Self;
}
// gui/src/bundle/system.rs: pub(crate) fn installer() -> Arc<dyn BundleInstaller>  (replaces detect)
// gui/src/bundle/package.rs: pub(crate) fn installer() -> Option<Arc<dyn PackageInstaller>> (None without a config dir)
```

`DesktopUpdates::install` matches `status.route`. `Bundle { app }` with a bundle installer calls `bundle.install(app, &status.latest)`. `Package { exe }` with a package installer calls `package.install(exe, &status.latest)`. Every other case calls `inner.install(status)`, which installs `ReplaceBinary` and refuses the rest. `DesktopUpdates` has no `offer` override and no `binary_published`. `SystemBundleInstaller` has no fields. `SystemPackageInstaller` keeps `config_dir` only.

- [ ] **Step 1: Rewrite the tests in `gui/src/bundle/backend.rs`**

```rust
#[test]
fn a_bundle_route_installs_through_the_bundle_with_its_path() {
    // route Bundle { app: "/A/Kimun.app" }: FakeBundle records ("/A/Kimun.app", NEW); inner not called.
}
#[test]
fn a_package_route_installs_through_the_package_with_its_exe() {
    // route Package { exe: "/x/kimun-gui" }: FakePackage records ("/x/kimun-gui", NEW); inner not called.
}
#[test]
fn a_binary_replacement_goes_to_the_shared_backend() {
    // route ReplaceBinary: inner install called once; no fake installer called.
}
#[test]
fn the_offer_is_the_routes() {
    // desktop.offer(&s) == logic::update::offer(&s.route) for every InstallRoute variant.
}
#[test]
fn a_route_without_its_installer_falls_back_to_the_shared_refusal() {
    // route Bundle with bundle = None: today's refusal Err from the shared backend.
}
```

Keep today's tests for a failing installer and for the version that the user accepted, rewritten to routes.

- [ ] **Step 2: Run the tests and make sure that they fail**

Run: `cargo test -p kimun-gui --bin kimun-gui bundle::`
Expected: FAIL to compile.

- [ ] **Step 3: Make the changes of the Interfaces block**

`default_backend` builds `DesktopUpdates::new(Arc::new(SystemUpdates::new(Frontend::Desktop)), bundle_installer(), crate::bundle::package::installer())`. `bundle_installer` returns `Some(crate::bundle::system::installer())` on macOS and `None` elsewhere.

- [ ] **Step 4: Run the tests and make sure that they pass**

Run: `cargo test -p kimun-gui --bin kimun-gui` and `cargo clippy -p kimun-gui --all-targets -- -D warnings`
Expected: PASS. If one random GUI test fails under load, run the suite again before you debug it (a known flake).

- [ ] **Step 5: Stop and report to the user. Do not commit.**

---

### Task 4: The terminal app row reads the route

**Files:**
- Modify: `tui/src/logic/update.rs` (`DesktopInstall` at about line 198, `updates_from_package` at about line 187, `terminal_app_action` at about line 232, tests at about line 1507)
- Modify: `gui/src/workspace/terminal_app.rs:95-122` (delete `desktop_install`)

**Interfaces:**
- Consumes: `InstallRoute::owns_terminal_app`, `install_route`, `running_route`, `Os` (Task 1).
- Produces:

```rust
impl DesktopInstall {
    /// The desktop app at `exe` on `route`: `can_update` is `route.owns_terminal_app()`,
    /// `exe_dir` is the resolved folder of `exe`, `host` is `kimun_core::system::HOST`.
    pub fn new(route: &InstallRoute, exe: &Path) -> DesktopInstall;
    /// The running desktop app: `running_route(Product::Desktop, config_dir)` and `current_exe`.
    /// Not able to work out the executable: `can_update` false.
    pub fn running(config_dir: &Path) -> DesktopInstall;
}
```

`DesktopInstall` keeps its three fields, so `terminal_app_action` and its tests do not change. `updates_from_package` goes away. `SystemLookup::find` in `gui/src/workspace/terminal_app.rs` returns `DesktopInstall::running(&self.config_dir)`. The `cfg(target_os = "macos")` split and its comment "the same rule as the desktop app's own update" go away. Update the module doc of `terminal_app.rs` to say that the route decides.

- [ ] **Step 1: Write the failing tests in `tui/src/logic/update.rs`**

```rust
#[test]
fn the_row_offers_only_what_the_update_refreshes() {
    // The same answer that DesktopUpdates routes by: pins the macOS disagreement.
    let raw_mac = install_route(Product::Desktop, &tmp.join("kimun-gui"), tmp, Os::MacOs);
    assert_eq!(raw_mac, InstallRoute::ReplaceBinary);
    let d = DesktopInstall::new(&raw_mac, &tmp.join("kimun-gui"));
    assert!(!d.can_update);
    assert_eq!(terminal_app_action(&TerminalApp::NotInstalled, &d, "1.0.0"), TerminalAppAction::Nothing);

    let linux = install_route(Product::Desktop, &tmp.join("kimun-gui"), tmp, Os::Linux);
    // tmp is writable, so the heuristic says Direct, so Package.
    assert!(matches!(linux, InstallRoute::Package { .. }));
    assert!(DesktopInstall::new(&linux, &tmp.join("kimun-gui")).can_update);
}

#[cfg(unix)]
#[test]
fn a_read_only_bundle_owns_nothing() {
    // tmp/apps/Kimun.app/Contents/MacOS/kimun-gui with tmp/apps at 0o555 (skip as root):
    // DesktopInstall::new(&install_route(Desktop, &exe, tmp, Os::MacOs), &exe).can_update == false.
}
```

Write a real file at `tmp/kimun-gui` first, so that resolving the path works.

- [ ] **Step 2: Run the tests and make sure that they fail**

Run: `cargo test -p kimun-notes --lib logic::update`
Expected: FAIL, because `DesktopInstall::new` does not exist.

- [ ] **Step 3: Implement `DesktopInstall::new` and `DesktopInstall::running`, delete `updates_from_package` and the GUI `desktop_install`**

- [ ] **Step 4: Run the tests and make sure that they pass**

Run: `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui terminal_app`
Expected: PASS.

- [ ] **Step 5: Stop and report to the user. Do not commit.**

---

### Task 5: Glossary, docs and the full gate run

**Files:**
- Modify: `CONTEXT.md` (the `### Updates` section at about line 805)
- Modify: the module docs of `tui/src/update/channel.rs`, `tui/src/logic/update.rs` and `gui/src/bundle/backend.rs`

- [ ] **Step 1: Add the glossary entry after "Install channel" in `CONTEXT.md`**

```markdown
**Install route**:
How one kimün binary updates, worked out from its product, its install channel, its path and the operating system. Six routes: replace the binary, install the desktop package, swap the macOS bundle, use the package manager, update with the desktop app, or download from the releases page. A desktop app whose route is the package or the bundle can own a terminal app. The route lives in `tui/src/update/route.rs`, and every update offer and the terminal app row read it.
```

- [ ] **Step 2: Update the module docs**

The doc of `channel.rs` says that the route (`route.rs`) turns the channel into an update path. The doc of `logic::update` says that `offer` reads the route. The doc of `gui/src/bundle/backend.rs` lists the routes, not the channels.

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

- [ ] **Step 4: Stop and report to the user, with V1 and V2 named. Do not commit.**

The macOS hand check stays open: nobody can run a raw `kimun-gui` or a bundle on a Mac from this machine. Say so in the report.

## Amendment, 2026-12-10: a third visible change, V3

The whole-plan review found a visible change that the plan did not name.

- V3: a desktop app started through a link into `Kimun.app/Contents/MacOS/kimun-gui` is now the bundle. `running_route` reads the link's target, as the channel does. Before, the GUI's bundle check read the link itself, so the offer was `Download` and the terminal app row offered nothing. Now the offer is `Install`, and the row can offer a terminal app. Users usually open the app from Finder, so this is rare. The new answer is the one the channel already gave.

The test `a_link_into_the_bundle_is_the_bundle` in `tui/src/update/route.rs` pins V3. The review also added `the_kill_switch_leaves_the_terminal_app_alone`, because the table's terminal rows had no test with the kill switch off.
