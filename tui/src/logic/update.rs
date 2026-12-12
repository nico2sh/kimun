//! The **update flow**'s rules, shared by both frontends: what a frontend may
//! offer for a newer release (install it in place, point at the package
//! manager, point at the releases page, or point at the desktop app that
//! updates this terminal app), the flow's state machine, the
//! words it reports in, and the seam to the release backend. The offer reads
//! the status's install route ([`crate::update::InstallRoute`]): [`offer`]
//! only names what the route allows.
//!
//! The release machinery itself is [`crate::update`] (the GitHub query, the
//! throttle and its `update_state.toml`, the dismissal, the in-place binary
//! swap); nothing here re-implements it. Every [`UpdateBackend`] method is
//! **blocking**: a frontend runs it on tokio's blocking pool.
//!
//! **The flow** ([`UpdateMachine`]): Idle → Checking → Available → Installing
//! → Installed (a restart runs it) or Failed (retry). Skipping a version
//! (`dismiss`) leaves it Skipped. A startup check is silent unless it finds a
//! newer version that was not skipped, and says so once per session; a
//! manual check bypasses the throttle and always reports (asked for while a
//! throttled check runs, a forced one follows it and is the report).

use std::path::{Path, PathBuf};

use crate::update::{self, InstallChannel, InstallRoute, UpdateStatus};

/// The product's name in the flow's messages.
pub const PRODUCT: &str = "Kimün";

/// Which frontend asks: the release ships a self-update binary per frontend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frontend {
    /// The terminal app (`kimun`), whose raw binary every release ships.
    Terminal,
    /// The desktop app (`kimun-gui`).
    Desktop,
}

impl Frontend {
    /// The product whose release asset this frontend replaces itself with.
    pub fn product(self) -> update::Product {
        match self {
            Self::Terminal => update::Product::Terminal,
            Self::Desktop => update::Product::Desktop,
        }
    }
}

/// What a frontend offers for a newer release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOffer {
    /// Download, verify and replace the running binary.
    Install,
    /// A package manager owns the install (or it could not be told how it
    /// was installed): the user updates with it. `command` is the upgrade
    /// command when one is known.
    PackageManager { command: Option<&'static str> },
    /// Nothing can update this install in place: the user downloads the
    /// release from the releases page.
    Download,
    /// The terminal app comes with the desktop app, which updates it
    /// (design/adr/0080): the user updates the desktop app
    /// ([`WITH_DESKTOP_APP_TEXT`]).
    WithDesktopApp,
}

/// What the terminal app on the `desktop` channel says instead of installing.
pub const WITH_DESKTOP_APP_TEXT: &str =
    "This terminal app comes with the desktop app. Update the desktop app to update it.";

/// What can be offered on `route`: the route ([`InstallRoute`]) decides.
/// A binary, a desktop package or a bundle installs. The others say who
/// updates the app.
pub fn offer(route: &InstallRoute) -> UpdateOffer {
    match route {
        InstallRoute::ReplaceBinary
        | InstallRoute::Package { .. }
        | InstallRoute::Bundle { .. } => UpdateOffer::Install,
        InstallRoute::PackageManager { command } => {
            UpdateOffer::PackageManager { command: *command }
        }
        InstallRoute::WithDesktopApp => UpdateOffer::WithDesktopApp,
        InstallRoute::Download => UpdateOffer::Download,
    }
}

// ---- The words --------------------------------------------------------------

/// A newer version was found.
pub fn available_text(version: &str) -> String {
    format!("{PRODUCT} {version} is available")
}

/// A manual check found nothing newer than `current`.
pub fn up_to_date_text(current: &str) -> String {
    format!("{PRODUCT} is up to date ({current})")
}

/// A manual check failed.
pub fn check_failed_text(error: &str) -> String {
    format!("Couldn't check for updates: {error}")
}

/// The install finished; the new binary runs from the next start.
pub fn installed_text(version: &str) -> String {
    format!("Updated to {version}. Restart {PRODUCT} to use it.")
}

/// The install failed (or could not start).
pub fn install_failed_text(error: &str) -> String {
    format!("Couldn't install the update: {error}")
}

/// The version line: running → newest.
pub fn versions_text(status: &UpdateStatus) -> String {
    format!("{PRODUCT} {} → {}", status.current, status.latest)
}

// ---- The terminal app row ---------------------------------------------------

pub use crate::update::TerminalApp;

/// What the row says while the lookup runs.
pub const TERMINAL_APP_CHECKING_TEXT: &str = "Terminal app: checking…";

/// The row's text. When the terminal app is older than the desktop app
/// (`desktop`), the hint is `kimun update`. When it is newer, the hint is the
/// desktop app's own `Check now`, because `kimun update` would do nothing for
/// the desktop app. Versions that cannot be compared (a pre-release, garbage)
/// give no hint, like the update check. The direction comes from
/// [`terminal_app_mismatch`], so the row and the launch warning always agree.
pub fn terminal_app_text(app: &TerminalApp, desktop: &str) -> String {
    match app {
        TerminalApp::NotInstalled => "Terminal app: not installed".to_string(),
        TerminalApp::Installed {
            version,
            channel: InstallChannel::Desktop,
            ..
        } => owned_text(version),
        TerminalApp::Installed { version, .. } => match terminal_app_mismatch(app, desktop) {
            Some(m) if m.terminal_is_older => format!(
                "Terminal app: {version} (this app is {desktop}). Run `kimun update` to update it."
            ),
            Some(_) => format!(
                "Terminal app: {version} (this app is {desktop}). Check for updates with Check now."
            ),
            None => format!("Terminal app: {version}"),
        },
        TerminalApp::VersionUnknown { path } => {
            format!("Terminal app: found at {path}, version unknown")
        }
    }
}

/// The row's text for the terminal app that comes with the desktop app.
pub fn owned_text(version: &str) -> String {
    format!("Terminal app: comes with the desktop app, version {version}")
}

/// How the desktop app itself is installed, as far as the terminal app row
/// needs to know (design/adr/0080).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopInstall {
    /// The desktop app's own update also refreshes a terminal app: its route
    /// is the package or the bundle ([`InstallRoute::owns_terminal_app`]).
    pub can_update: bool,
    /// The directory of the desktop app's own executable (Linux, Windows).
    pub exe_dir: Option<PathBuf>,
    /// The host's rules (Windows takes over only in `exe_dir`).
    pub host: kimun_core::system::Host,
}

impl DesktopInstall {
    /// The desktop app at `exe` on `route`: `can_update` is the route's
    /// [`InstallRoute::owns_terminal_app`], so the row offers an owned
    /// terminal app only where the desktop app's update refreshes it.
    /// `exe_dir` is the resolved folder of `exe`.
    pub fn new(route: &InstallRoute, exe: &Path) -> DesktopInstall {
        let exe_dir = kimun_core::SystemPath::canonical(exe)
            .ok()
            .and_then(|exe| exe.parent())
            .map(kimun_core::SystemPath::into_path_buf);
        DesktopInstall {
            can_update: route.owns_terminal_app(),
            exe_dir,
            host: kimun_core::system::HOST,
        }
    }

    /// The running desktop app, with the install marker in `config_dir`.
    /// When its executable cannot be worked out, it owns nothing.
    ///
    /// Blocking: it resolves paths and may probe a folder.
    pub fn running(config_dir: &Path) -> DesktopInstall {
        match std::env::current_exe() {
            Ok(exe) => DesktopInstall::new(
                &update::running_route(update::Product::Desktop, config_dir),
                &exe,
            ),
            Err(_) => DesktopInstall {
                can_update: false,
                exe_dir: None,
                host: kimun_core::system::HOST,
            },
        }
    }
}

/// What the terminal app row offers ([`terminal_app_action`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalAppAction {
    /// The row only reports.
    Nothing,
    /// No terminal app: install the one that comes with the desktop app.
    Install,
    /// Replace the terminal app at `path` with the one that comes with the
    /// desktop app, after the user confirms.
    Takeover { path: PathBuf },
    /// The terminal app already comes with the desktop app.
    Owned,
}

/// What the row offers for `app`, when the desktop app is installed as
/// `desktop` at version `desktop_version` (the spec's "When the desktop app
/// offers to install or take over"). A desktop app that cannot update itself
/// never owns a terminal app. Only a `script` or `direct` terminal app at the
/// same or an older plain `X.Y.Z` version is taken over, and on Windows only
/// in the desktop app's own folder. Brew, cargo and anything unknown are
/// never touched.
///
/// Blocking on Windows: the folder check resolves both folders on the
/// filesystem. A frontend calls it on the blocking pool.
pub fn terminal_app_action(
    app: &TerminalApp,
    desktop: &DesktopInstall,
    desktop_version: &str,
) -> TerminalAppAction {
    if !desktop.can_update {
        return TerminalAppAction::Nothing;
    }
    let (version, path, channel) = match app {
        TerminalApp::NotInstalled => return TerminalAppAction::Install,
        TerminalApp::VersionUnknown { .. } => return TerminalAppAction::Nothing,
        TerminalApp::Installed {
            version,
            path,
            channel,
        } => (version, path, *channel),
    };
    // The terminal app's own route says whether the desktop app may touch
    // it: one that comes with a desktop app is owned, one that replaces its
    // own binary can be taken over, and any other is left alone.
    match update::terminal_route(channel) {
        InstallRoute::WithDesktopApp => return TerminalAppAction::Owned,
        InstallRoute::ReplaceBinary => {}
        InstallRoute::PackageManager { .. }
        | InstallRoute::Download
        | InstallRoute::Package { .. }
        | InstallRoute::Bundle { .. } => return TerminalAppAction::Nothing,
    }
    let same_or_older = update::parse_version(version)
        .zip(update::parse_version(desktop_version))
        .is_some_and(|(terminal, ours)| terminal <= ours);
    if !same_or_older {
        return TerminalAppAction::Nothing;
    }
    let in_place = match desktop.host {
        kimun_core::system::Host::Unix => true,
        kimun_core::system::Host::Windows => desktop
            .exe_dir
            .as_deref()
            .zip(path.parent())
            .is_some_and(|(exe_dir, found)| kimun_core::system::same_place(exe_dir, found)),
    };
    if in_place {
        TerminalAppAction::Takeover { path: path.clone() }
    } else {
        TerminalAppAction::Nothing
    }
}

/// The row's button with no terminal app.
pub const INSTALL_TERMINAL_APP_LABEL: &str = "Install terminal app";
/// The row's button for a terminal app the desktop app can take over.
pub const TAKE_OVER_LABEL: &str = "Update with the desktop app…";
/// The launch warning's first button when a takeover is possible.
pub const MISMATCH_TAKE_OVER_LABEL: &str = "Update the terminal app…";
/// What the row says while the install or the takeover runs.
pub const TERMINAL_APP_INSTALLING_TEXT: &str = "Terminal app: installing…";
/// Why the install or the takeover does not start while the desktop app's
/// own update installs or waits for a restart: the running desktop app is
/// then not the version on disk, so the terminal app it would install is
/// the wrong one.
pub const TERMINAL_APP_WAITS_FOR_UPDATE_TEXT: &str =
    "Restart Kimün to finish the update first, then install the terminal app.";

/// The takeover dialog's title.
pub fn takeover_title() -> &'static str {
    "Update the terminal app with the desktop app?"
}

/// The takeover dialog's text: what replaces which file, and what changes.
pub fn takeover_text(path: &Path, version: &str) -> String {
    format!(
        "The terminal app that comes with the desktop app, version {version}, replaces {}. \
         After that, `kimun update` tells you to update the desktop app.",
        path.display()
    )
}

/// The install or the takeover worked.
pub fn owned_installed_text(version: &str, path: &Path) -> String {
    format!(
        "The terminal app at {} is now version {version} and updates with the desktop app.",
        path.display()
    )
}

/// The install or the takeover failed.
pub fn owned_failed_text(reason: &str) -> String {
    format!("Cannot install the terminal app: {reason}")
}

// ---- The terminal app mismatch ---------------------------------------------

pub use crate::update::VersionPair;

/// The installed terminal app reports another version than the desktop app.
/// Two versions can break the notes index: an older app can rebuild an index
/// that a newer one wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalAppMismatch {
    /// The two versions, as a dismissal stores them.
    pub pair: VersionPair,
    /// Whether the terminal app is the older of the two.
    pub terminal_is_older: bool,
    /// Whether the terminal app comes with the desktop app (the `desktop`
    /// channel): then only a desktop app update changes it.
    pub owned: bool,
}

/// The mismatch between `app` and the desktop app's version `desktop`, if
/// any. Only an installed terminal app whose version and `desktop` both parse
/// as plain `X.Y.Z` can mismatch: a missing app, an unknown version or a
/// pre-release is no mismatch, so a correct install never warns. Any
/// difference counts, the patch number included.
pub fn terminal_app_mismatch(app: &TerminalApp, desktop: &str) -> Option<TerminalAppMismatch> {
    let TerminalApp::Installed {
        version, channel, ..
    } = app
    else {
        return None;
    };
    let terminal = update::parse_version(version)?;
    let ours = update::parse_version(desktop)?;
    (terminal != ours).then(|| TerminalAppMismatch {
        pair: VersionPair {
            desktop: desktop.to_string(),
            terminal: version.clone(),
        },
        terminal_is_older: terminal < ours,
        owned: *channel == InstallChannel::Desktop,
    })
}

impl TerminalAppMismatch {
    /// Whether the user chose not to be warned for this exact pair. Any change
    /// of either version brings the warning back.
    pub fn is_dismissed(&self, dismissed: Option<&VersionPair>) -> bool {
        dismissed == Some(&self.pair)
    }
}

/// The launch warning: the cause, then the fix. A terminal app that comes
/// with the desktop app changes only with a desktop app update, whatever the
/// direction (`kimun update` says so too). Any other terminal app: the fix
/// for the direction.
pub fn mismatch_text(m: &TerminalAppMismatch) -> String {
    let VersionPair { desktop, terminal } = &m.pair;
    let fix = if m.owned {
        "The terminal app comes with this app: check for updates in Preferences > Display."
    } else if m.terminal_is_older {
        "Run `kimun update` in a terminal."
    } else {
        "Check for updates in Preferences > Display."
    };
    format!(
        "The terminal app is {terminal}, but this app is {desktop}. Different versions can \
         break the notes index. {fix}"
    )
}

/// The warning's action: store the pair and stop warning for it.
pub const MISMATCH_DISMISS_LABEL: &str = "Do not warn for these versions";

/// Storing the dismissed pair failed.
pub fn save_choice_failed_text(reason: &str) -> String {
    format!("Cannot save the choice: {reason}")
}

/// What a manual check says while it runs.
pub const CHECKING_TEXT: &str = "Checking for updates…";
/// What the install says while it runs.
pub const INSTALLING_TEXT: &str = "Downloading and installing the update…";
/// What a package-managed install says instead of offering to install.
pub const PACKAGE_MANAGER_TEXT: &str = "Update available. Update with your package manager.";
/// What an install whose binary is not published says instead.
pub const DOWNLOAD_TEXT: &str = "Update available. Download it from the releases page.";
/// The window's close while the install runs.
pub const CLOSE_REFUSED_TEXT: &str = "Wait until the update is installed, then close again.";

// ---- The state machine -----------------------------------------------------------

/// Where the update flow stands.
#[derive(Debug, Clone)]
pub enum UpdatePhase {
    /// Nothing known (no check yet, or nothing newer).
    Idle,
    /// A check runs; `manual` when it reports whatever it finds, `force`
    /// when it bypasses the throttle.
    Checking { manual: bool, force: bool },
    /// A newer version is known.
    Available(UpdateStatus),
    /// That version is being installed.
    Installing(UpdateStatus),
    /// `version` is installed; a restart runs it.
    Installed { version: String },
    /// The install failed; it can be tried again.
    Failed { status: UpdateStatus, error: String },
    /// The user skipped `version` (persisted by the backend's `dismiss`).
    Skipped(String),
}

/// Whether a check may start ([`UpdateMachine::begin_check`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStart {
    /// Run the check; `force` bypasses the throttle (a manual check).
    Run { force: bool },
    /// A check or an install runs: this one is coalesced into it.
    Busy,
    /// An update is already installed this session: nothing newer to find
    /// until a restart (the running version is still the old one).
    Installed,
}

/// What a check that landed should tell the user
/// ([`UpdateMachine::check_landed`]).
#[derive(Debug, Clone)]
pub enum CheckReport {
    /// A newer version: say it is available (with a way to the details).
    Available(UpdateStatus),
    /// A manual check found nothing newer: say so, with this text.
    UpToDate(String),
    /// A manual check failed: say so, with this text.
    Failed(String),
    /// Nothing to say (a startup check that found nothing, was offline, or
    /// found a version already announced or skipped).
    Silent,
    /// The check that landed was throttled and a manual check waits on it:
    /// its answer is dropped (a throttled "nothing known" is no "up to
    /// date"). Run a forced check now and give its result to
    /// [`UpdateMachine::check_landed`]; the flow is still checking.
    RunForced,
}

/// The update flow's state machine. See the module docs.
#[derive(Debug, Clone)]
pub struct UpdateMachine {
    phase: UpdatePhase,
    /// What the phase was before the running check: a failed check goes
    /// back to it.
    before_check: Option<UpdatePhase>,
    /// The version already announced this session: a startup check does not
    /// announce it again.
    announced: Option<String>,
    /// A manual check asked for while a throttled one runs: a forced check
    /// runs once that one lands ([`CheckReport::RunForced`]).
    forced_after: bool,
}

impl Default for UpdateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateMachine {
    pub fn new() -> Self {
        Self {
            phase: UpdatePhase::Idle,
            before_check: None,
            announced: None,
            forced_after: false,
        }
    }

    pub fn phase(&self) -> &UpdatePhase {
        &self.phase
    }

    /// The newer version known now, while it can be acted on (offered,
    /// installing, or failed to install).
    pub fn known(&self) -> Option<&UpdateStatus> {
        match &self.phase {
            UpdatePhase::Available(status)
            | UpdatePhase::Installing(status)
            | UpdatePhase::Failed { status, .. } => Some(status),
            _ => None,
        }
    }

    /// The phase to display: while a check runs, the phase it replaced, so
    /// a known version (or a failure) does not vanish for the round trip.
    pub fn shown_phase(&self) -> &UpdatePhase {
        match (&self.phase, &self.before_check) {
            (UpdatePhase::Checking { .. }, Some(before)) => before,
            _ => &self.phase,
        }
    }

    /// [`Self::known`] over [`Self::shown_phase`].
    pub fn shown(&self) -> Option<&UpdateStatus> {
        match self.shown_phase() {
            UpdatePhase::Available(status)
            | UpdatePhase::Installing(status)
            | UpdatePhase::Failed { status, .. } => Some(status),
            _ => None,
        }
    }

    pub fn is_checking(&self) -> bool {
        matches!(self.phase, UpdatePhase::Checking { .. })
    }

    pub fn is_installing(&self) -> bool {
        matches!(self.phase, UpdatePhase::Installing(_))
    }

    pub fn is_installed(&self) -> bool {
        matches!(self.phase, UpdatePhase::Installed { .. })
    }

    /// A check is asked for (`manual`: by the user, so it bypasses the
    /// throttle and reports). One asked for while a check runs joins it: a
    /// manual ask makes the running check report, and when that check is
    /// throttled (a startup check) a forced one follows it, whose answer is
    /// the report ([`CheckReport::RunForced`]).
    pub fn begin_check(&mut self, manual: bool) -> CheckStart {
        match &mut self.phase {
            UpdatePhase::Checking {
                manual: running,
                force,
            } => {
                *running |= manual;
                if manual && !*force {
                    self.forced_after = true;
                }
                CheckStart::Busy
            }
            UpdatePhase::Installing(_) => CheckStart::Busy,
            UpdatePhase::Installed { .. } => CheckStart::Installed,
            _ => {
                let checking = UpdatePhase::Checking {
                    manual,
                    force: manual,
                };
                let before = std::mem::replace(&mut self.phase, checking);
                self.before_check = Some(before);
                self.forced_after = false;
                CheckStart::Run { force: manual }
            }
        }
    }

    /// The check's result. Ignored unless a check runs. A throttled check
    /// a manual one waits on is not reported: the forced check runs instead
    /// ([`CheckReport::RunForced`]), still checking.
    pub fn check_landed(&mut self, result: Result<Option<UpdateStatus>, String>) -> CheckReport {
        let UpdatePhase::Checking { manual, .. } = self.phase else {
            return CheckReport::Silent;
        };
        if std::mem::take(&mut self.forced_after) {
            self.phase = UpdatePhase::Checking {
                manual: true,
                force: true,
            };
            return CheckReport::RunForced;
        }
        let before = self.before_check.take().unwrap_or(UpdatePhase::Idle);
        match result {
            Ok(Some(status)) if status.update_available => {
                let version = status.latest.clone();
                if !manual && status.dismissed {
                    self.phase = UpdatePhase::Skipped(version);
                    return CheckReport::Silent;
                }
                self.phase = UpdatePhase::Available(status.clone());
                let repeat = self.announced.as_deref() == Some(version.as_str());
                if manual || !repeat {
                    self.announced = Some(version);
                    CheckReport::Available(status)
                } else {
                    CheckReport::Silent
                }
            }
            Ok(found) => {
                self.phase = UpdatePhase::Idle;
                if manual {
                    let current = found
                        .map(|s| s.current)
                        .unwrap_or_else(|| update::CURRENT_VERSION.to_string());
                    CheckReport::UpToDate(up_to_date_text(&current))
                } else {
                    CheckReport::Silent
                }
            }
            Err(error) => {
                self.phase = before;
                if manual {
                    CheckReport::Failed(check_failed_text(&error))
                } else {
                    CheckReport::Silent
                }
            }
        }
    }

    /// Skip the known version: the version to persist, or `None` when
    /// there is none to skip (or it is being installed).
    pub fn dismiss(&mut self) -> Option<String> {
        let version = match &self.phase {
            UpdatePhase::Available(status) | UpdatePhase::Failed { status, .. } => {
                status.latest.clone()
            }
            _ => return None,
        };
        self.phase = UpdatePhase::Skipped(version.clone());
        Some(version)
    }

    /// Start installing the known version, when `offer` allows it: the
    /// status to install, or `None` (nothing known, already installing,
    /// or not an [`UpdateOffer::Install`]).
    pub fn begin_install(&mut self, offer: &UpdateOffer) -> Option<UpdateStatus> {
        if *offer != UpdateOffer::Install {
            return None;
        }
        let status = match &self.phase {
            UpdatePhase::Available(status) | UpdatePhase::Failed { status, .. } => status.clone(),
            _ => return None,
        };
        self.phase = UpdatePhase::Installing(status.clone());
        Some(status)
    }

    /// The install could not start (the open note could not be saved
    /// first): back to offering it, with why.
    pub fn install_refused(&mut self, error: String) {
        if let UpdatePhase::Available(status) | UpdatePhase::Failed { status, .. } = &self.phase {
            self.phase = UpdatePhase::Failed {
                status: status.clone(),
                error,
            };
        }
    }

    /// The install's result: the version installed, or why it failed.
    /// Ignored unless an install runs.
    pub fn install_landed(&mut self, result: Result<String, String>) {
        let UpdatePhase::Installing(status) = &self.phase else {
            return;
        };
        self.phase = match result {
            Ok(version) => UpdatePhase::Installed { version },
            Err(error) => UpdatePhase::Failed {
                status: status.clone(),
                error,
            },
        };
    }

    /// `Later` after a failure: the version is offered again, clean. While
    /// a check runs, the phase it replaced (the one shown) is cleaned, so
    /// the check going back to it does not bring the failure back.
    pub fn later(&mut self) {
        let checking = self.is_checking();
        let shown = match self.before_check.as_mut() {
            Some(before) if checking => before,
            _ => &mut self.phase,
        };
        if let UpdatePhase::Failed { status, .. } = shown {
            *shown = UpdatePhase::Available(status.clone());
        }
    }
}

// ---- The backend seam ----------------------------------------------------------

/// Where a frontend gets releases from and installs them. Every method is
/// blocking (network, files): run it on the blocking pool.
pub trait UpdateBackend: Send + Sync {
    /// Check for a newer release; `force` bypasses the throttle
    /// ([`crate::update::check`]). `Ok(None)`: throttled with nothing known.
    fn check(&self, force: bool) -> Result<Option<UpdateStatus>, String>;
    /// Download and install release `status.latest`, the version the user
    /// saw, in place of the running binary: the version installed. A newer
    /// release that came out since the check does not change it.
    fn install(&self, status: &UpdateStatus) -> Result<String, String>;
    /// Persist that `version` was skipped.
    fn dismiss(&self, version: &str) -> Result<(), String>;
    /// The human releases page.
    fn releases_url(&self) -> String;
    /// What to offer for `status`: its route decides.
    fn offer(&self, status: &UpdateStatus) -> UpdateOffer {
        offer(&status.route)
    }
}

/// What a backend says when asked to install on a route that it does not
/// install (only [`InstallRoute::ReplaceBinary`] installs in the shared one).
pub const REFUSED_INSTALL_TEXT: &str = "this install can't update itself";

/// The real backend: [`crate::update`] (GitHub, `update_state.toml` in
/// kimün's config directory).
#[derive(Debug, Clone, Copy)]
pub struct SystemUpdates {
    frontend: Frontend,
}

impl SystemUpdates {
    pub fn new(frontend: Frontend) -> Self {
        Self { frontend }
    }
}

/// An install error, in words. A release without the desktop app's asset
/// (cut before desktop builds were published, or no build for this system)
/// is not the user's problem to decode: say what it is. The desktop package
/// download fetches the checksum first, so there a missing package is a
/// missing checksum.
pub fn install_error(frontend: Frontend, error: &update::UpdateError) -> String {
    match (frontend, error) {
        (
            Frontend::Desktop,
            update::UpdateError::MissingAsset(name) | update::UpdateError::NoChecksum(name),
        ) if name.starts_with("kimun-gui-") => {
            format!(
                "this release has no desktop build for this system ({name}); see the releases page"
            )
        }
        _ => error.to_string(),
    }
}

fn config_dir() -> Result<std::path::PathBuf, String> {
    crate::settings::config_dir().map_err(|e| e.to_string())
}

impl UpdateBackend for SystemUpdates {
    fn check(&self, force: bool) -> Result<Option<UpdateStatus>, String> {
        update::check(&config_dir()?, self.frontend.product(), force).map_err(|e| e.to_string())
    }

    fn install(&self, status: &UpdateStatus) -> Result<String, String> {
        // Only a binary replacement installs here: the package and the bundle
        // are the desktop app's own installers, and no other route installs.
        if status.route != InstallRoute::ReplaceBinary {
            return Err(REFUSED_INSTALL_TEXT.to_string());
        }
        // The version the user saw: a release that came out since the check
        // does not change the install.
        update::apply(&status.latest, self.frontend.product())
            .map_err(|e| install_error(self.frontend, &e))?;
        Ok(status.latest.clone())
    }

    fn dismiss(&self, version: &str) -> Result<(), String> {
        update::dismiss(&config_dir()?, version).map_err(|e| e.to_string())
    }

    fn releases_url(&self) -> String {
        update::releases_url().to_string()
    }
}

/// The scripted backend: tests and the `scripted-updates` feature only,
/// never the shipped build.
#[cfg(any(test, feature = "scripted-updates"))]
mod scripted {
    use super::*;
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    /// A scripted backend: no network, no files. The tests' fake, and the
    /// manual gate's (`KIMUN_GUI_FAKE_UPDATE`, [`ScriptedUpdates::from_spec`]).
    /// A check can be held until [`Self::release`] to stand for a slow network.
    pub struct ScriptedUpdates {
        script: Mutex<Script>,
        /// Whether a check may land (`false`: held).
        open: Mutex<bool>,
        opened: Condvar,
    }

    #[derive(Debug, Clone)]
    struct Script {
        /// The newest release (`None`: nothing newer than the running version),
        /// or the check's error.
        latest: Result<Option<String>, String>,
        route: InstallRoute,
        install: Result<(), String>,
        install_delay: Duration,
        dismissed: Option<String>,
        /// Each check's `force`, in order.
        checks: Vec<bool>,
        installs: usize,
        /// A check without `force` answers "nothing known" (`Ok(None)`), as
        /// the real throttle does with a fresh state file and no version
        /// cached.
        throttled: bool,
    }

    /// The releases page the scripted backend names.
    pub const SCRIPTED_RELEASES_URL: &str = "https://example.invalid/kimun/releases";

    impl Default for ScriptedUpdates {
        fn default() -> Self {
            Self::up_to_date()
        }
    }

    impl ScriptedUpdates {
        /// Nothing newer than the running version.
        pub fn up_to_date() -> Self {
            Self {
                script: Mutex::new(Script {
                    latest: Ok(None),
                    route: InstallRoute::ReplaceBinary,
                    install: Ok(()),
                    install_delay: Duration::ZERO,
                    dismissed: None,
                    checks: Vec::new(),
                    installs: 0,
                    throttled: false,
                }),
                open: Mutex::new(true),
                opened: Condvar::new(),
            }
        }

        /// `version` is the newest release, newer than the running one, on a
        /// self-update install whose binary is published.
        pub fn with_release(version: &str) -> Self {
            let this = Self::up_to_date();
            this.edit(|s| s.latest = Ok(Some(version.to_string())));
            this
        }

        /// Every check fails with `error` (offline).
        pub fn offline(error: &str) -> Self {
            let this = Self::up_to_date();
            this.edit(|s| s.latest = Err(error.to_string()));
            this
        }

        /// The manual gate's fake, from `KIMUN_GUI_FAKE_UPDATE`:
        /// `<version>` (installable), `<version>:fail` (the install fails),
        /// `<version>:managed` (a Homebrew install), `<version>:download` (the
        /// binary is not published), `offline`, or `current` (up to date).
        /// The install takes two seconds and touches nothing. `None` for an
        /// empty or unknown spec.
        pub fn from_spec(spec: &str) -> Option<Self> {
            let spec = spec.trim();
            match spec {
                "" => return None,
                "offline" => return Some(Self::offline("network unreachable (simulated)")),
                "current" => return Some(Self::up_to_date()),
                _ => {}
            }
            let (version, mode) = spec.split_once(':').unwrap_or((spec, ""));
            let valid = version.split('.').count() == 3
                && version.split('.').all(|p| p.parse::<u64>().is_ok());
            if !valid {
                return None;
            }
            let this = Self::with_release(version).install_delay(Duration::from_secs(2));
            match mode {
                "" => {}
                "fail" => {
                    this.edit(|s| s.install = Err("checksum mismatch (simulated)".to_string()))
                }
                "managed" => this.edit(|s| {
                    s.route = InstallRoute::PackageManager {
                        command: Some("brew upgrade kimun"),
                    }
                }),
                "download" => this.edit(|s| s.route = InstallRoute::Download),
                _ => return None,
            }
            Some(this)
        }

        fn edit(&self, f: impl FnOnce(&mut Script)) {
            f(&mut self.script.lock().unwrap_or_else(|e| e.into_inner()));
        }

        fn read<R>(&self, f: impl FnOnce(&Script) -> R) -> R {
            f(&self.script.lock().unwrap_or_else(|e| e.into_inner()))
        }

        /// The install route the statuses report.
        pub fn route(self, route: InstallRoute) -> Self {
            self.edit(|s| s.route = route);
            self
        }

        /// The install fails with `error` (until [`Self::set_install`]).
        pub fn install_fails(self, error: &str) -> Self {
            self.edit(|s| s.install = Err(error.to_string()));
            self
        }

        /// How long an install takes.
        pub fn install_delay(self, delay: Duration) -> Self {
            self.edit(|s| s.install_delay = delay);
            self
        }

        /// Checks without `force` are throttled with nothing cached: they
        /// answer `Ok(None)` (see `throttled` in the script).
        pub fn throttled(self) -> Self {
            self.edit(|s| s.throttled = true);
            self
        }

        /// Later checks fail with `error` (offline).
        pub fn go_offline(&self, error: &str) {
            self.edit(|s| s.latest = Err(error.to_string()));
        }

        /// What later installs do.
        pub fn set_install(&self, result: Result<(), String>) {
            self.edit(|s| s.install = result);
        }

        /// Hold every check until [`Self::release`].
        pub fn hold(&self) {
            *self.open.lock().unwrap_or_else(|e| e.into_inner()) = false;
        }

        /// Let held checks land.
        pub fn release(&self) {
            *self.open.lock().unwrap_or_else(|e| e.into_inner()) = true;
            self.opened.notify_all();
        }

        /// Each check's `force`, in order.
        pub fn checks(&self) -> Vec<bool> {
            self.read(|s| s.checks.clone())
        }

        /// How many installs ran.
        pub fn installs(&self) -> usize {
            self.read(|s| s.installs)
        }

        /// The version skipped, if any.
        pub fn dismissed(&self) -> Option<String> {
            self.read(|s| s.dismissed.clone())
        }
    }

    impl UpdateBackend for ScriptedUpdates {
        fn check(&self, force: bool) -> Result<Option<UpdateStatus>, String> {
            self.edit(|s| s.checks.push(force));
            let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
            while !*open {
                open = self.opened.wait(open).unwrap_or_else(|e| e.into_inner());
            }
            drop(open);
            self.read(|s| {
                if s.throttled && !force {
                    return Ok(None);
                }
                let current = update::CURRENT_VERSION.to_string();
                Ok(Some(match s.latest.clone()? {
                    Some(latest) => UpdateStatus {
                        dismissed: s.dismissed.as_deref() == Some(latest.as_str()),
                        current,
                        latest,
                        route: s.route.clone(),
                        update_available: true,
                    },
                    None => UpdateStatus {
                        latest: current.clone(),
                        current,
                        route: s.route.clone(),
                        update_available: false,
                        dismissed: false,
                    },
                }))
            })
        }

        fn install(&self, status: &UpdateStatus) -> Result<String, String> {
            // The same contract as the real backend: only a binary
            // replacement installs here.
            if status.route != InstallRoute::ReplaceBinary {
                return Err(REFUSED_INSTALL_TEXT.to_string());
            }
            let (delay, result) = self.read(|s| (s.install_delay, s.install.clone()));
            self.edit(|s| s.installs += 1);
            std::thread::sleep(delay);
            result.map(|()| status.latest.clone())
        }

        fn dismiss(&self, version: &str) -> Result<(), String> {
            self.edit(|s| s.dismissed = Some(version.to_string()));
            Ok(())
        }

        fn releases_url(&self) -> String {
            SCRIPTED_RELEASES_URL.to_string()
        }
    }
}
#[cfg(any(test, feature = "scripted-updates"))]
pub use scripted::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::InstallRoute;
    use crate::update::UpdateState;
    use std::path::PathBuf;
    use std::time::Duration;

    fn status(latest: &str, route: InstallRoute, dismissed: bool) -> UpdateStatus {
        UpdateStatus {
            current: "0.1.0".into(),
            latest: latest.into(),
            route,
            update_available: true,
            dismissed,
        }
    }

    fn brew() -> InstallRoute {
        InstallRoute::PackageManager {
            command: Some("brew upgrade kimun"),
        }
    }

    fn up_to_date() -> UpdateStatus {
        UpdateStatus {
            current: "0.1.0".into(),
            latest: "0.1.0".into(),
            route: InstallRoute::ReplaceBinary,
            update_available: false,
            dismissed: false,
        }
    }

    #[test]
    fn the_offer_follows_the_route() {
        use InstallRoute as R;
        assert_eq!(offer(&R::ReplaceBinary), UpdateOffer::Install);
        assert_eq!(
            offer(&R::Package {
                exe: PathBuf::from("/x/kimun-gui")
            }),
            UpdateOffer::Install
        );
        assert_eq!(
            offer(&R::Bundle {
                app: PathBuf::from("/A/Kimun.app")
            }),
            UpdateOffer::Install
        );
        assert_eq!(
            offer(&R::PackageManager {
                command: Some("brew upgrade kimun")
            }),
            UpdateOffer::PackageManager {
                command: Some("brew upgrade kimun")
            }
        );
        assert_eq!(offer(&R::WithDesktopApp), UpdateOffer::WithDesktopApp);
        assert_eq!(offer(&R::Download), UpdateOffer::Download);
    }

    /// The real backend replaces only a binary. The package and the bundle
    /// are the desktop app's own installers (`gui/src/bundle/backend.rs`), and
    /// every other route installs nothing. Each refusal comes before any
    /// network call.
    #[test]
    fn the_system_backend_installs_only_a_binary_replacement() {
        use InstallRoute as R;
        let real = SystemUpdates::new(Frontend::Desktop);
        for route in [
            R::Package {
                exe: PathBuf::from("/x/kimun-gui"),
            },
            R::Bundle {
                app: PathBuf::from("/A/Kimun.app"),
            },
            R::PackageManager {
                command: Some("brew upgrade kimun"),
            },
            R::PackageManager { command: None },
            R::WithDesktopApp,
            R::Download,
        ] {
            let s = status("999.0.0", route.clone(), false);
            assert_eq!(
                real.install(&s),
                Err(REFUSED_INSTALL_TEXT.to_string()),
                "{route:?}"
            );
        }
    }

    #[test]
    fn a_startup_check_announces_a_new_version_once() {
        let mut m = UpdateMachine::new();
        assert_eq!(m.begin_check(false), CheckStart::Run { force: false });
        assert!(m.is_checking());
        let s = status("0.2.0", InstallRoute::ReplaceBinary, false);
        assert!(matches!(
            m.check_landed(Ok(Some(s.clone()))),
            CheckReport::Available(found) if found.latest == "0.2.0"
        ));
        assert_eq!(m.known().map(|s| s.latest.as_str()), Some("0.2.0"));
        // Again in the same session: not repeated.
        m.begin_check(false);
        assert!(matches!(m.check_landed(Ok(Some(s))), CheckReport::Silent));
        // A manual check says it anyway.
        assert_eq!(m.begin_check(true), CheckStart::Run { force: true });
        let s = status("0.2.0", InstallRoute::ReplaceBinary, false);
        assert!(matches!(
            m.check_landed(Ok(Some(s))),
            CheckReport::Available(_)
        ));
    }

    #[test]
    fn a_startup_check_is_silent_offline_up_to_date_or_skipped() {
        let mut m = UpdateMachine::new();
        m.begin_check(false);
        assert!(matches!(
            m.check_landed(Err("offline".into())),
            CheckReport::Silent
        ));
        assert!(matches!(m.phase(), UpdatePhase::Idle));
        m.begin_check(false);
        assert!(matches!(
            m.check_landed(Ok(Some(up_to_date()))),
            CheckReport::Silent
        ));
        m.begin_check(false);
        assert!(matches!(m.check_landed(Ok(None)), CheckReport::Silent));
        m.begin_check(false);
        let skipped = status("0.2.0", InstallRoute::ReplaceBinary, true);
        assert!(matches!(
            m.check_landed(Ok(Some(skipped))),
            CheckReport::Silent
        ));
        assert!(matches!(m.phase(), UpdatePhase::Skipped(v) if v == "0.2.0"));
    }

    #[test]
    fn a_manual_check_always_reports() {
        let mut m = UpdateMachine::new();
        m.begin_check(true);
        assert!(matches!(
            m.check_landed(Ok(Some(up_to_date()))),
            CheckReport::UpToDate(text) if text == up_to_date_text("0.1.0")
        ));
        m.begin_check(true);
        assert!(matches!(
            m.check_landed(Err("offline".into())),
            CheckReport::Failed(text) if text == check_failed_text("offline")
        ));
        // Even a skipped version: the user asked.
        m.begin_check(true);
        let skipped = status("0.2.0", InstallRoute::ReplaceBinary, true);
        assert!(matches!(
            m.check_landed(Ok(Some(skipped))),
            CheckReport::Available(_)
        ));
    }

    #[test]
    fn a_check_while_one_runs_is_coalesced_and_reports_if_manual() {
        let mut m = UpdateMachine::new();
        m.begin_check(false);
        assert_eq!(m.begin_check(false), CheckStart::Busy);
        assert_eq!(m.begin_check(true), CheckStart::Busy);
        // The throttled check's answer waits for the forced one's.
        assert!(matches!(
            m.check_landed(Err("offline".into())),
            CheckReport::RunForced
        ));
        assert!(matches!(
            m.check_landed(Err("offline".into())),
            CheckReport::Failed(_)
        ));
        // A result with no check running is dropped.
        assert!(matches!(
            m.check_landed(Ok(Some(up_to_date()))),
            CheckReport::Silent
        ));
    }

    /// A manual ask while a throttled (startup) check runs: that check's
    /// answer is not reported (a throttled `Ok(None)` is no "up to date"),
    /// a forced check runs after it and its answer is the report.
    #[test]
    fn a_manual_check_during_a_throttled_one_runs_a_forced_check_after_it() {
        let mut m = UpdateMachine::new();
        assert_eq!(m.begin_check(false), CheckStart::Run { force: false });
        assert_eq!(m.begin_check(true), CheckStart::Busy);
        assert!(matches!(m.check_landed(Ok(None)), CheckReport::RunForced));
        assert!(m.is_checking(), "the forced check runs now");
        assert!(matches!(
            m.check_landed(Ok(Some(status("0.2.0", InstallRoute::ReplaceBinary, false)))),
            CheckReport::Available(found) if found.latest == "0.2.0"
        ));
        assert!(!m.is_checking());
        // Its failure reports too, and what was known before stays.
        let mut m = UpdateMachine::new();
        m.begin_check(false);
        m.begin_check(true);
        assert!(matches!(
            m.check_landed(Ok(Some(up_to_date()))),
            CheckReport::RunForced
        ));
        assert!(matches!(
            m.check_landed(Err("offline".into())),
            CheckReport::Failed(text) if text == check_failed_text("offline")
        ));
        assert!(matches!(m.phase(), UpdatePhase::Idle));
    }

    /// Two manual asks during a throttled check: one forced check after
    /// it. A manual ask during a forced check joins it.
    #[test]
    fn manual_asks_coalesce_into_one_forced_check() {
        let mut m = UpdateMachine::new();
        m.begin_check(false);
        assert_eq!(m.begin_check(true), CheckStart::Busy);
        assert_eq!(m.begin_check(true), CheckStart::Busy);
        assert!(matches!(m.check_landed(Ok(None)), CheckReport::RunForced));
        assert_eq!(m.begin_check(true), CheckStart::Busy, "joins the forced");
        assert_eq!(m.begin_check(false), CheckStart::Busy);
        assert!(matches!(
            m.check_landed(Ok(Some(up_to_date()))),
            CheckReport::UpToDate(_)
        ));
        assert!(!m.is_checking(), "no third check");
        // A manual check alone is forced from the start: nothing follows.
        assert_eq!(m.begin_check(true), CheckStart::Run { force: true });
        assert_eq!(m.begin_check(true), CheckStart::Busy);
        assert!(matches!(
            m.check_landed(Ok(Some(up_to_date()))),
            CheckReport::UpToDate(_)
        ));
        assert!(!m.is_checking());
    }

    /// While a check runs, nothing can act on the version shown (the dialog
    /// says the check runs and disables Install and Skip): `dismiss` and
    /// `begin_install` refuse, `known` is none; once it lands they act.
    #[test]
    fn nothing_acts_while_a_check_runs() {
        let mut m = UpdateMachine::new();
        m.begin_check(true);
        m.check_landed(Ok(Some(status(
            "0.2.0",
            InstallRoute::ReplaceBinary,
            false,
        ))));
        m.begin_check(true);
        assert!(m.is_checking());
        assert!(m.shown().is_some(), "still shown");
        assert!(m.known().is_none());
        assert_eq!(m.dismiss(), None);
        assert!(m.begin_install(&UpdateOffer::Install).is_none());
        assert!(m.is_checking(), "the check still runs");
        m.check_landed(Err("offline".into()));
        assert_eq!(m.dismiss().as_deref(), Some("0.2.0"));
    }

    /// `Later` on a failed install while a check runs: the failure goes
    /// (the version is offered clean), and a check that fails then goes
    /// back to that, not to the failure.
    #[test]
    fn later_on_a_failure_cleans_up_while_a_check_runs() {
        let mut m = UpdateMachine::new();
        m.begin_check(true);
        m.check_landed(Ok(Some(status(
            "0.2.0",
            InstallRoute::ReplaceBinary,
            false,
        ))));
        m.begin_install(&UpdateOffer::Install);
        m.install_landed(Err("checksum mismatch".into()));
        m.begin_check(true);
        assert!(matches!(m.shown_phase(), UpdatePhase::Failed { .. }));
        m.later();
        assert!(matches!(m.shown_phase(), UpdatePhase::Available(_)));
        assert!(m.is_checking(), "the check still runs");
        m.check_landed(Err("offline".into()));
        assert!(matches!(m.phase(), UpdatePhase::Available(_)));
    }

    #[test]
    fn a_failed_check_keeps_what_was_known() {
        let mut m = UpdateMachine::new();
        m.begin_check(false);
        m.check_landed(Ok(Some(status(
            "0.2.0",
            InstallRoute::ReplaceBinary,
            false,
        ))));
        m.begin_check(true);
        m.check_landed(Err("offline".into()));
        assert_eq!(m.known().map(|s| s.latest.as_str()), Some("0.2.0"));
    }

    #[test]
    fn a_running_check_keeps_showing_what_was_known() {
        let mut m = UpdateMachine::new();
        m.begin_check(false);
        m.check_landed(Ok(Some(status(
            "0.2.0",
            InstallRoute::ReplaceBinary,
            false,
        ))));
        m.begin_check(true);
        assert!(m.is_checking());
        assert!(matches!(m.shown_phase(), UpdatePhase::Available(_)));
        assert_eq!(m.shown().map(|s| s.latest.as_str()), Some("0.2.0"));
        m.check_landed(Err("offline".into()));
        assert!(matches!(m.shown_phase(), UpdatePhase::Available(_)));
    }

    #[test]
    fn install_runs_only_when_offered_and_lands_installed_or_failed() {
        let mut m = UpdateMachine::new();
        assert!(m.begin_install(&UpdateOffer::Install).is_none());
        m.begin_check(false);
        m.check_landed(Ok(Some(status("0.2.0", brew(), false))));
        // A managed install has nothing to install.
        let managed = offer(&brew());
        assert!(m.begin_install(&managed).is_none());
        assert!(m.begin_install(&UpdateOffer::Download).is_none());
        let s = m.begin_install(&UpdateOffer::Install).expect("installs");
        assert_eq!(s.latest, "0.2.0");
        assert!(m.is_installing());
        assert_eq!(m.begin_check(true), CheckStart::Busy);
        assert_eq!(m.dismiss(), None, "not while installing");
        m.install_landed(Err("checksum mismatch".into()));
        assert!(
            matches!(m.phase(), UpdatePhase::Failed { error, .. } if error == "checksum mismatch")
        );
        // Retry.
        assert!(m.begin_install(&UpdateOffer::Install).is_some());
        m.install_landed(Ok("0.2.0".into()));
        assert!(matches!(m.phase(), UpdatePhase::Installed { version } if version == "0.2.0"));
        assert!(m.known().is_none());
        assert_eq!(m.begin_check(true), CheckStart::Installed);
    }

    #[test]
    fn a_refused_install_is_a_failure_and_later_offers_it_again() {
        let mut m = UpdateMachine::new();
        m.begin_check(true);
        m.check_landed(Ok(Some(status(
            "0.2.0",
            InstallRoute::ReplaceBinary,
            false,
        ))));
        m.install_refused("the note could not be saved".into());
        assert!(matches!(m.phase(), UpdatePhase::Failed { .. }));
        m.later();
        assert!(matches!(m.phase(), UpdatePhase::Available(_)));
    }

    #[test]
    fn dismiss_skips_the_known_version() {
        let mut m = UpdateMachine::new();
        assert_eq!(m.dismiss(), None);
        m.begin_check(true);
        m.check_landed(Ok(Some(status(
            "0.2.0",
            InstallRoute::ReplaceBinary,
            false,
        ))));
        assert_eq!(m.dismiss().as_deref(), Some("0.2.0"));
        assert!(matches!(m.phase(), UpdatePhase::Skipped(v) if v == "0.2.0"));
    }

    /// The real throttle (`update::check` without `force`) answers from
    /// `update_state.toml` while it is fresh: no network, the cached
    /// version, the dismissal applied.
    #[test]
    fn a_fresh_state_file_throttles_the_startup_check() {
        let dir = tempfile::tempdir().unwrap();
        let state = UpdateState {
            last_check: Some(chrono::Utc::now()),
            latest_version: Some("999.0.0".into()),
            dismissed_version: Some("999.0.0".into()),
        };
        state.save(dir.path()).unwrap();
        let status = update::check(dir.path(), update::Product::Terminal, false)
            .expect("no network needed")
            .expect("the cached version");
        assert_eq!(status.latest, "999.0.0");
        assert!(status.update_available);
        assert!(status.dismissed, "the skip persists");
        // Fresh with nothing cached: nothing known, still no network.
        let empty = tempfile::tempdir().unwrap();
        UpdateState {
            last_check: Some(chrono::Utc::now()),
            ..UpdateState::default()
        }
        .save(empty.path())
        .unwrap();
        assert!(
            update::check(empty.path(), update::Product::Terminal, false)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn dismiss_persists_in_the_state_file() {
        let dir = tempfile::tempdir().unwrap();
        update::dismiss(dir.path(), "999.0.0").unwrap();
        assert_eq!(
            UpdateState::load(dir.path()).dismissed_version.as_deref(),
            Some("999.0.0")
        );
    }

    #[test]
    fn the_scripted_backend_reads_its_spec() {
        assert!(ScriptedUpdates::from_spec("").is_none());
        assert!(ScriptedUpdates::from_spec("nonsense").is_none());
        assert!(ScriptedUpdates::from_spec("9.9.9:weird").is_none());
        let b = ScriptedUpdates::from_spec("9.9.9").unwrap();
        let s = b.check(false).unwrap().unwrap();
        assert!(s.update_available);
        assert_eq!(s.latest, "9.9.9");
        assert_eq!(b.offer(&s), UpdateOffer::Install);
        let b = ScriptedUpdates::from_spec("9.9.9:managed").unwrap();
        let s = b.check(true).unwrap().unwrap();
        assert!(matches!(b.offer(&s), UpdateOffer::PackageManager { .. }));
        let b = ScriptedUpdates::from_spec("9.9.9:download").unwrap();
        let s = b.check(true).unwrap().unwrap();
        assert_eq!(b.offer(&s), UpdateOffer::Download);
        assert!(
            ScriptedUpdates::from_spec("offline")
                .unwrap()
                .check(true)
                .is_err()
        );
        let current = ScriptedUpdates::from_spec("current").unwrap();
        assert!(!current.check(true).unwrap().unwrap().update_available);
        let fails = ScriptedUpdates::from_spec("1.2.3:fail")
            .unwrap()
            .install_delay(Duration::ZERO);
        let s = fails.check(true).unwrap().unwrap();
        assert!(fails.install(&s).is_err());
        assert_eq!(fails.checks(), [true]);
        assert_eq!(fails.installs(), 1);
        fails.dismiss("1.2.3").unwrap();
        assert!(fails.check(false).unwrap().unwrap().dismissed);
    }

    /// A desktop app in a macOS bundle is offered the download, and the real
    /// backend refuses to install over it before any network or file work.
    #[test]
    fn a_bundled_desktop_app_never_installs_in_place() {
        let real = SystemUpdates::new(Frontend::Desktop);
        let s = status("999.0.0", InstallRoute::Download, false);
        assert_eq!(real.offer(&s), UpdateOffer::Download);
        assert!(real.install(&s).is_err());
    }

    /// An install on a package manager's channel is refused too, for either app.
    #[test]
    fn a_managed_install_never_installs_in_place() {
        for frontend in [Frontend::Terminal, Frontend::Desktop] {
            let real = SystemUpdates::new(frontend);
            let s = status("999.0.0", brew(), false);
            assert!(matches!(real.offer(&s), UpdateOffer::PackageManager { .. }));
            assert!(real.install(&s).is_err());
        }
    }

    #[test]
    fn a_release_without_a_desktop_build_says_so() {
        let missing = update::UpdateError::MissingAsset("kimun-gui-9.9.9-linux-x64".into());
        let said = install_error(Frontend::Desktop, &missing);
        assert!(said.contains("no desktop build"), "{said}");
        // The terminal app, and any other error, keep the plain wording.
        assert_eq!(
            install_error(Frontend::Terminal, &missing),
            missing.to_string()
        );
        let other = update::UpdateError::MissingAsset("checksums-sha256.txt".into());
        assert_eq!(install_error(Frontend::Desktop, &other), other.to_string());
    }

    #[test]
    fn a_release_without_a_desktop_package_says_so() {
        // The package download fetches the checksum first, so a missing
        // package shows up as a missing checksum.
        let missing = update::UpdateError::NoChecksum("kimun-gui-9.9.9-linux-arm64.tar.gz".into());
        let said = install_error(Frontend::Desktop, &missing);
        assert!(said.contains("no desktop build"), "{said}");
        let other = update::UpdateError::NoChecksum("kimun-9.9.9-linux-arm64".into());
        assert_eq!(install_error(Frontend::Desktop, &other), other.to_string());
    }

    #[test]
    fn each_frontend_updates_to_its_own_product() {
        assert_eq!(Frontend::Terminal.product(), update::Product::Terminal);
        assert_eq!(Frontend::Desktop.product(), update::Product::Desktop);
    }

    // ---- The terminal app row ----------------------------------------------

    fn installed(version: &str) -> TerminalApp {
        installed_as(version, InstallChannel::Script, "/home/me/.local/bin/kimun")
    }

    fn installed_as(version: &str, channel: InstallChannel, path: &str) -> TerminalApp {
        TerminalApp::Installed {
            version: version.into(),
            path: path.into(),
            channel,
        }
    }

    #[test]
    fn an_owned_terminal_app_says_it_comes_with_the_desktop_app() {
        let app = installed_as(
            "0.25.3",
            InstallChannel::Desktop,
            "/home/me/.local/bin/kimun",
        );
        assert_eq!(
            terminal_app_text(&app, "0.25.3"),
            "Terminal app: comes with the desktop app, version 0.25.3"
        );
    }

    // ---- What the row offers (`terminal_app_action`) ---------------------------

    const DESKTOP: &str = "0.25.3";

    fn unix_desktop(can_update: bool) -> DesktopInstall {
        DesktopInstall {
            can_update,
            exe_dir: Some("/home/me/.local/bin".into()),
            host: kimun_core::system::Host::Unix,
        }
    }

    fn windows_desktop() -> DesktopInstall {
        DesktopInstall {
            can_update: true,
            exe_dir: Some(PathBuf::from("/programs/kimun")),
            host: kimun_core::system::Host::Windows,
        }
    }

    fn takeover(path: &str) -> TerminalAppAction {
        TerminalAppAction::Takeover { path: path.into() }
    }

    #[test]
    fn a_desktop_app_that_cannot_update_itself_offers_nothing() {
        let apps = [
            TerminalApp::NotInstalled,
            installed(DESKTOP),
            installed_as(DESKTOP, InstallChannel::Desktop, "/x/kimun"),
            TerminalApp::VersionUnknown {
                path: "/x/kimun".into(),
            },
        ];
        for app in apps {
            assert_eq!(
                terminal_app_action(&app, &unix_desktop(false), DESKTOP),
                TerminalAppAction::Nothing,
                "{app:?}"
            );
        }
    }

    #[test]
    fn a_missing_terminal_app_can_be_installed() {
        assert_eq!(
            terminal_app_action(&TerminalApp::NotInstalled, &unix_desktop(true), DESKTOP),
            TerminalAppAction::Install
        );
    }

    #[test]
    fn a_terminal_app_on_the_desktop_channel_is_owned() {
        for version in [DESKTOP, "0.1.0", "9.0.0", "garbage"] {
            let app = installed_as(version, InstallChannel::Desktop, "/x/kimun");
            for desktop in [unix_desktop(true), windows_desktop()] {
                assert_eq!(
                    terminal_app_action(&app, &desktop, DESKTOP),
                    TerminalAppAction::Owned,
                    "{version}"
                );
            }
        }
    }

    #[test]
    fn a_script_or_direct_terminal_app_at_the_same_or_an_older_version_is_taken_over_on_unix() {
        for channel in [InstallChannel::Script, InstallChannel::Direct] {
            for version in [DESKTOP, "0.25.0", "0.9.9"] {
                let app = installed_as(version, channel, "/usr/local/bin/kimun");
                assert_eq!(
                    terminal_app_action(&app, &unix_desktop(true), DESKTOP),
                    takeover("/usr/local/bin/kimun"),
                    "{channel:?} {version}"
                );
            }
        }
    }

    #[test]
    fn a_script_or_direct_terminal_app_in_the_install_directory_is_taken_over_on_windows() {
        let path = PathBuf::from("/programs/kimun").join("kimun.exe");
        for channel in [InstallChannel::Script, InstallChannel::Direct] {
            let app = TerminalApp::Installed {
                version: "0.25.0".into(),
                path: path.clone(),
                channel,
            };
            assert_eq!(
                terminal_app_action(&app, &windows_desktop(), DESKTOP),
                TerminalAppAction::Takeover { path: path.clone() },
                "{channel:?}"
            );
        }
    }

    #[test]
    fn a_script_or_direct_terminal_app_elsewhere_is_not_taken_over_on_windows() {
        let path = PathBuf::from("/tools").join("kimun.exe");
        for channel in [InstallChannel::Script, InstallChannel::Direct] {
            let app = TerminalApp::Installed {
                version: "0.25.0".into(),
                path: path.clone(),
                channel,
            };
            assert_eq!(
                terminal_app_action(&app, &windows_desktop(), DESKTOP),
                TerminalAppAction::Nothing,
                "{channel:?}"
            );
        }
    }

    #[test]
    fn a_newer_or_unparsable_terminal_app_is_not_taken_over() {
        for channel in [InstallChannel::Script, InstallChannel::Direct] {
            for version in ["0.25.4", "1.0.0", "0.25.3-beta.1", "garbage"] {
                let app = installed_as(version, channel, "/usr/local/bin/kimun");
                assert_eq!(
                    terminal_app_action(&app, &unix_desktop(true), DESKTOP),
                    TerminalAppAction::Nothing,
                    "{channel:?} {version}"
                );
            }
        }
        // A desktop version that is not plain X.Y.Z compares with nothing.
        let app = installed_as("0.25.0", InstallChannel::Script, "/usr/local/bin/kimun");
        assert_eq!(
            terminal_app_action(&app, &unix_desktop(true), "0.25.3-beta.1"),
            TerminalAppAction::Nothing
        );
    }

    #[test]
    fn a_brew_terminal_app_is_never_taken_over() {
        for channel in [
            InstallChannel::Brew,
            InstallChannel::Cargo,
            InstallChannel::Bundle,
            InstallChannel::Unknown,
        ] {
            let app = installed_as("0.25.0", channel, "/opt/homebrew/bin/kimun");
            for desktop in [unix_desktop(true), windows_desktop()] {
                assert_eq!(
                    terminal_app_action(&app, &desktop, DESKTOP),
                    TerminalAppAction::Nothing,
                    "{channel:?}"
                );
            }
        }
    }

    #[test]
    fn a_terminal_app_with_an_unknown_version_is_left_alone() {
        let app = TerminalApp::VersionUnknown {
            path: "/usr/local/bin/kimun".into(),
        };
        assert_eq!(
            terminal_app_action(&app, &unix_desktop(true), DESKTOP),
            TerminalAppAction::Nothing
        );
    }

    #[test]
    fn a_terminal_app_that_is_not_installed_says_so() {
        assert_eq!(
            terminal_app_text(&TerminalApp::NotInstalled, "0.25.3"),
            "Terminal app: not installed"
        );
    }

    #[test]
    fn a_terminal_app_at_the_same_version_has_no_hint() {
        assert_eq!(
            terminal_app_text(&installed("0.25.3"), "0.25.3"),
            "Terminal app: 0.25.3"
        );
    }

    #[test]
    fn an_older_terminal_app_gets_the_update_hint() {
        assert_eq!(
            terminal_app_text(&installed("0.24.0"), "0.25.3"),
            "Terminal app: 0.24.0 (this app is 0.25.3). Run `kimun update` to update it."
        );
    }

    #[test]
    fn the_order_is_numeric_not_textual() {
        // 0.9.0 is older than 0.25.3 numerically, but newer as text.
        assert!(terminal_app_text(&installed("0.9.0"), "0.25.3").contains("kimun update"));
    }

    #[test]
    fn a_newer_terminal_app_gets_the_check_now_hint() {
        // `kimun update` would do nothing for the desktop app: point at its own update.
        assert_eq!(
            terminal_app_text(&installed("0.26.0"), "0.25.3"),
            "Terminal app: 0.26.0 (this app is 0.25.3). Check for updates with Check now."
        );
    }

    #[test]
    fn versions_that_cannot_be_compared_give_no_hint() {
        // A pre-release or garbage never nudges (the same rule as the update check).
        assert_eq!(
            terminal_app_text(&installed("0.24.0-beta.1"), "0.25.3"),
            "Terminal app: 0.24.0-beta.1"
        );
        assert_eq!(
            terminal_app_text(&installed("0.24.0"), "0.25.3-beta.1"),
            "Terminal app: 0.24.0"
        );
    }

    #[test]
    fn a_terminal_app_with_an_unknown_version_names_its_path() {
        let app = TerminalApp::VersionUnknown {
            path: "/usr/local/bin/kimun".into(),
        };
        assert_eq!(
            terminal_app_text(&app, "0.25.3"),
            "Terminal app: found at /usr/local/bin/kimun, version unknown"
        );
    }

    // ---- The terminal app mismatch -----------------------------------------

    fn pair(desktop: &str, terminal: &str) -> VersionPair {
        VersionPair {
            desktop: desktop.into(),
            terminal: terminal.into(),
        }
    }

    #[test]
    fn an_older_terminal_app_is_a_mismatch() {
        assert_eq!(
            terminal_app_mismatch(&installed("0.24.8"), "0.26.0"),
            Some(TerminalAppMismatch {
                pair: pair("0.26.0", "0.24.8"),
                terminal_is_older: true,
                owned: false,
            })
        );
    }

    #[test]
    fn a_newer_terminal_app_is_a_mismatch() {
        let m = terminal_app_mismatch(&installed("0.27.0"), "0.26.0").unwrap();
        assert!(!m.terminal_is_older);
        assert_eq!(m.pair, pair("0.26.0", "0.27.0"));
    }

    #[test]
    fn a_patch_difference_is_a_mismatch() {
        assert!(terminal_app_mismatch(&installed("0.26.1"), "0.26.0").is_some());
    }

    #[test]
    fn equal_versions_are_no_mismatch() {
        assert_eq!(terminal_app_mismatch(&installed("0.26.0"), "0.26.0"), None);
    }

    #[test]
    fn unparseable_versions_are_no_mismatch() {
        assert_eq!(
            terminal_app_mismatch(&installed("0.24.0-beta.1"), "0.26.0"),
            None
        );
        assert_eq!(
            terminal_app_mismatch(&installed("0.24.0"), "0.26.0-beta.1"),
            None
        );
        assert_eq!(terminal_app_mismatch(&installed("garbage"), "0.26.0"), None);
    }

    #[test]
    fn a_missing_or_unknown_terminal_app_is_no_mismatch() {
        assert_eq!(
            terminal_app_mismatch(&TerminalApp::NotInstalled, "0.26.0"),
            None
        );
        let unknown = TerminalApp::VersionUnknown {
            path: "/usr/local/bin/kimun".into(),
        };
        assert_eq!(terminal_app_mismatch(&unknown, "0.26.0"), None);
    }

    #[test]
    fn a_dismissal_matches_its_exact_pair() {
        let m = terminal_app_mismatch(&installed("0.24.8"), "0.26.0").unwrap();
        assert!(m.is_dismissed(Some(&pair("0.26.0", "0.24.8"))));
        assert!(!m.is_dismissed(None));
    }

    #[test]
    fn a_dismissal_for_another_pair_does_not_match() {
        let m = terminal_app_mismatch(&installed("0.24.8"), "0.26.0").unwrap();
        assert!(!m.is_dismissed(Some(&pair("0.26.0", "0.24.9"))));
        assert!(!m.is_dismissed(Some(&pair("0.25.0", "0.24.8"))));
    }

    #[test]
    fn the_warning_words_each_direction() {
        let older = terminal_app_mismatch(&installed("0.24.8"), "0.26.0").unwrap();
        assert_eq!(
            mismatch_text(&older),
            "The terminal app is 0.24.8, but this app is 0.26.0. Different versions can \
             break the notes index. Run `kimun update` in a terminal."
        );
        let newer = terminal_app_mismatch(&installed("0.27.0"), "0.26.0").unwrap();
        assert_eq!(
            mismatch_text(&newer),
            "The terminal app is 0.27.0, but this app is 0.26.0. Different versions can \
             break the notes index. Check for updates in Preferences > Display."
        );
    }

    #[test]
    fn the_warning_for_a_terminal_app_that_comes_with_the_desktop_app_says_to_update_it() {
        let owned = |version: &str| TerminalApp::Installed {
            version: version.into(),
            path: "/home/me/.local/bin/kimun".into(),
            channel: InstallChannel::Desktop,
        };
        for terminal in ["0.24.8", "0.27.0"] {
            let m = terminal_app_mismatch(&owned(terminal), "0.26.0").unwrap();
            assert_eq!(
                mismatch_text(&m),
                format!(
                    "The terminal app is {terminal}, but this app is 0.26.0. Different versions \
                     can break the notes index. The terminal app comes with this app: check for \
                     updates in Preferences > Display."
                )
            );
        }
    }

    /// The row offers an owned terminal app only where the desktop app's own
    /// update refreshes it: the same route that `DesktopUpdates` installs by.
    #[test]
    fn the_row_offers_only_what_the_update_refreshes() {
        use crate::update::{Os, Product, install_route};
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path();
        let exe = tmp.join("kimun-gui");
        std::fs::write(&exe, b"gui").unwrap();

        // V1: a raw desktop app on macOS replaces only its own binary.
        let raw_mac = install_route(Product::Desktop, &exe, tmp, Os::MacOs);
        assert_eq!(raw_mac, InstallRoute::ReplaceBinary);
        let d = DesktopInstall::new(&raw_mac, &exe);
        assert!(!d.can_update);
        assert_eq!(
            terminal_app_action(&TerminalApp::NotInstalled, &d, "1.0.0"),
            TerminalAppAction::Nothing
        );

        // tmp is writable, so the heuristic says Direct, so Package.
        let linux = install_route(Product::Desktop, &exe, tmp, Os::Linux);
        assert!(matches!(linux, InstallRoute::Package { .. }), "{linux:?}");
        let d = DesktopInstall::new(&linux, &exe);
        assert!(d.can_update);
        assert_eq!(
            d.exe_dir.as_deref(),
            Some(kimun_core::SystemPath::canonical(tmp).unwrap().as_path())
        );
        assert_eq!(
            terminal_app_action(&TerminalApp::NotInstalled, &d, "1.0.0"),
            TerminalAppAction::Install
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_bundle_owns_nothing() {
        use crate::update::{Os, Product, install_route};
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let apps = dir.path().join("apps");
        let macos = apps.join("Kimun.app").join("Contents").join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let exe = macos.join("kimun-gui");
        std::fs::write(&exe, b"gui").unwrap();
        let mut perms = std::fs::metadata(&apps).unwrap().permissions();
        perms.set_mode(0o555);
        std::fs::set_permissions(&apps, perms.clone()).unwrap();
        let route = install_route(Product::Desktop, &exe, dir.path(), Os::MacOs);
        perms.set_mode(0o755);
        std::fs::set_permissions(&apps, perms).unwrap();
        let root = std::process::Command::new("id")
            .arg("-u")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0");
        // Running as root writes anywhere: only assert when the mode held.
        if !root {
            assert!(!DesktopInstall::new(&route, &exe).can_update);
        }
    }

    #[test]
    fn a_failed_save_names_the_reason() {
        assert_eq!(
            save_choice_failed_text("disk full"),
            "Cannot save the choice: disk full"
        );
    }
}
