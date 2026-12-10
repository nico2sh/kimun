//! The **terminal app** seen from the window, in three places. Only a
//! request from the user makes the window install the terminal app or take
//! it over (design/adr/0080). The window never does it on its own.
//!
//! - Preferences > Display shows whether `kimun` is installed and which
//!   version it is. It looks **each time Preferences open** (so a terminal
//!   app updated in a shell shows its new version the next time). While the
//!   lookup runs the row says "checking…".
//! - The row offers what [`terminal_app_action`] allows: install the terminal
//!   app that comes with the desktop app when none is found, or take over an
//!   older `script` or `direct` one. A takeover asks first in a kit alert
//!   dialog. While the install runs the row says "installing…". The result
//!   is a toast, and an open Preferences looks again.
//! - At launch, once, the window warns about a **terminal app mismatch**: the
//!   installed terminal app reports another version, and two versions can
//!   break the notes index. The warning is an error toast that stays until
//!   the user closes it. When a takeover is possible, its first button opens
//!   the takeover dialog. Its last button stores the pair of versions, so
//!   that pair never warns again ([`MismatchStore`]). The check runs where
//!   the update check runs, never under the setup assistant, and ignores
//!   `update_check`.
//!
//! The lookup is [`kimun_notes::update::detect_terminal_app`]: the install
//! marker's directory, then `PATH`, then `kimun --version` with a two-second
//! limit. It also reads how the desktop app is installed. It starts a
//! process, so it runs on tokio's blocking pool with the action rule, never
//! on the UI thread. The install ([`TerminalAppInstaller`]) downloads and
//! writes files, so it runs there too. The launch check and the row each
//! look on their own. The rules and the words are `logic::update`'s
//! ([`terminal_app_text`], [`terminal_app_mismatch`]).
//!
//! [`terminal_app_action`]: kimun_notes::logic::update::terminal_app_action
//! [`terminal_app_text`]: kimun_notes::logic::update::terminal_app_text
//! [`terminal_app_mismatch`]: kimun_notes::logic::update::terminal_app_mismatch

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    Context, InteractiveElement as _, ParentElement as _, Role, StatefulInteractiveElement as _,
    Task, Window, div,
};
use kimun_notes::logic::update::{self as rules, DesktopInstall, TerminalAppAction};
use kimun_notes::update::{CURRENT_VERSION, OwnedDone, OwnedMode, TerminalApp, VersionPair};

use super::{ToastAction, Workspace};
use crate::tasks::blocking;

/// The element id of the takeover dialog's description.
const TAKEOVER_TEXT_ID: &str = "terminal-app-takeover-text";

/// What Preferences shows about the terminal app: no row, the lookup under
/// way, what it found with what the row offers, or an install under way.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum TerminalAppRow {
    #[default]
    Hidden,
    Checking,
    Found {
        app: TerminalApp,
        action: TerminalAppAction,
    },
    Installing,
}

/// Looks for the terminal app, and reads how the desktop app is installed.
/// Blocking: it runs on the blocking pool.
pub(crate) trait TerminalAppLookup: Send + Sync {
    fn find(&self) -> (TerminalApp, DesktopInstall);
}

/// Installs the terminal app that comes with the desktop app, or takes one
/// over. Blocking (a download, files, a process): it runs on the blocking
/// pool.
pub(crate) trait TerminalAppInstaller: Send + Sync {
    fn install(&self, mode: OwnedMode) -> Result<OwnedDone, String>;
}

/// The real lookup, over the config directory that holds the install marker.
/// Not built under `cfg(test)`: a test never starts a process on the machine.
#[cfg(not(test))]
struct SystemLookup {
    config_dir: std::path::PathBuf,
}

#[cfg(not(test))]
impl TerminalAppLookup for SystemLookup {
    fn find(&self) -> (TerminalApp, DesktopInstall) {
        (
            kimun_notes::update::detect_terminal_app(&self.config_dir),
            desktop_install(&self.config_dir),
        )
    }
}

/// How the running desktop app is installed: whether it can replace itself
/// (a bundle in a writable folder on macOS, a `script`, `direct` or
/// `desktop` install elsewhere), and its resolved folder.
#[cfg(not(test))]
fn desktop_install(config_dir: &std::path::Path) -> DesktopInstall {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| kimun_core::SystemPath::canonical(exe).ok())
        .and_then(|exe| exe.parent())
        .map(kimun_core::SystemPath::into_path_buf);
    #[cfg(target_os = "macos")]
    let can_update = {
        let _ = config_dir;
        crate::bundle::system::detect().is_some()
    };
    // The same rule as the desktop app's own update: an owned terminal app
    // is one that update refreshes. A raw macOS desktop app owns none.
    #[cfg(not(target_os = "macos"))]
    let can_update = rules::updates_from_package(kimun_notes::update::detect(config_dir));
    DesktopInstall {
        can_update,
        exe_dir,
        host: kimun_core::system::HOST,
    }
}

/// The real installer: the terminal app from the running desktop app's own
/// release ([`kimun_notes::update::terminal_source`]), put in place by
/// [`kimun_notes::update::install_owned`]. Not built under `cfg(test)`.
#[cfg(not(test))]
struct SystemInstaller {
    config_dir: std::path::PathBuf,
}

#[cfg(not(test))]
impl TerminalAppInstaller for SystemInstaller {
    fn install(&self, mode: OwnedMode) -> Result<OwnedDone, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let source = kimun_notes::update::terminal_source(&exe, CURRENT_VERSION, &self.config_dir)?;
        kimun_notes::update::install_owned(&mode, &source, &self.config_dir, CURRENT_VERSION)
    }
}

/// The installer a window gets: the real one, or none under `cfg(test)` or
/// without a config directory. Without one, the row offers nothing.
pub(crate) fn default_installer() -> Option<Arc<dyn TerminalAppInstaller>> {
    #[cfg(test)]
    {
        None
    }
    #[cfg(not(test))]
    {
        let config_dir = kimun_notes::settings::config_dir().ok()?;
        Some(Arc::new(SystemInstaller { config_dir }))
    }
}

/// The lookup a window gets: the real one, or none under `cfg(test)` (a test
/// never starts a process on the machine) or without a config directory.
pub(crate) fn default_lookup() -> Option<Arc<dyn TerminalAppLookup>> {
    #[cfg(test)]
    {
        None
    }
    #[cfg(not(test))]
    {
        let config_dir = kimun_notes::settings::config_dir().ok()?;
        Some(Arc::new(SystemLookup { config_dir }))
    }
}

/// Where the pair of versions the user chose not to be warned about lives.
/// Both methods block: they run on the blocking pool.
pub(crate) trait MismatchStore: Send + Sync {
    /// The dismissed pair, if any. A missing or unreadable store is none.
    fn dismissed(&self) -> Option<VersionPair>;
    /// Store `pair`, replacing the one before. `Err` holds the reason.
    fn dismiss(&self, pair: VersionPair) -> Result<(), String>;
}

/// The real store: `terminal_app_state.toml` in the config directory. Not
/// built under `cfg(test)`: a test never writes the real config directory.
#[cfg(not(test))]
struct ConfigDirStore {
    config_dir: std::path::PathBuf,
}

#[cfg(not(test))]
impl MismatchStore for ConfigDirStore {
    fn dismissed(&self) -> Option<VersionPair> {
        kimun_notes::update::TerminalAppState::load(&self.config_dir).dismissed_pair
    }

    fn dismiss(&self, pair: VersionPair) -> Result<(), String> {
        let mut state = kimun_notes::update::TerminalAppState::load(&self.config_dir);
        state.dismissed_pair = Some(pair);
        state.save(&self.config_dir).map_err(|e| e.to_string())
    }
}

/// The store a window gets: the real one, or none under `cfg(test)` or
/// without a config directory. Without one, the launch check does nothing.
pub(crate) fn default_store() -> Option<Arc<dyn MismatchStore>> {
    #[cfg(test)]
    {
        None
    }
    #[cfg(not(test))]
    {
        let config_dir = kimun_notes::settings::config_dir().ok()?;
        Some(Arc::new(ConfigDirStore { config_dir }))
    }
}

/// The window's terminal app: how it is looked up, what Preferences shows
/// now and the lookup under way, the install under way, and the launch check
/// with its dismissal.
pub(crate) struct TerminalAppHost {
    lookup: Option<Arc<dyn TerminalAppLookup>>,
    row: TerminalAppRow,
    task: Option<Task<()>>,
    installer: Option<Arc<dyn TerminalAppInstaller>>,
    install_task: Option<Task<()>>,
    store: Option<Arc<dyn MismatchStore>>,
    /// The launch check started: a later entry (a vault reopen) does not
    /// look or warn again.
    launch_done: bool,
    launch_task: Option<Task<()>>,
    save_task: Option<Task<()>>,
}

impl TerminalAppHost {
    pub(crate) fn new(
        lookup: Option<Arc<dyn TerminalAppLookup>>,
        store: Option<Arc<dyn MismatchStore>>,
        installer: Option<Arc<dyn TerminalAppInstaller>>,
    ) -> Self {
        Self {
            lookup,
            row: TerminalAppRow::Hidden,
            task: None,
            installer,
            install_task: None,
            store,
            launch_done: false,
            launch_task: None,
            save_task: None,
        }
    }
}

impl Workspace {
    /// Preferences opened: look for the terminal app, off the UI thread. A
    /// lookup still running from an earlier open is dropped. With no lookup
    /// (see [`default_lookup`]) the row stays hidden. Needs the tokio runtime
    /// entered.
    pub(crate) fn start_terminal_app_lookup(&mut self, cx: &mut Context<Self>) {
        // An install under way: the row says so, and its end looks again.
        if self.terminal_app.install_task.is_some() {
            self.terminal_app.row = TerminalAppRow::Installing;
            self.push_terminal_app_row(cx);
            return;
        }
        let Some(lookup) = self.terminal_app.lookup.clone() else {
            self.terminal_app.row = TerminalAppRow::Hidden;
            self.push_terminal_app_row(cx);
            return;
        };
        self.terminal_app.row = TerminalAppRow::Checking;
        self.push_terminal_app_row(cx);
        let can_install = self.terminal_app.installer.is_some();
        let job = blocking(move || found_with_action(lookup.as_ref(), can_install));
        self.terminal_app.task = Some(cx.spawn(async move |this, cx| {
            let found = job.await;
            this.update(cx, |w, cx| w.terminal_app_landed(found, cx))
                .ok();
        }));
    }

    fn terminal_app_landed(
        &mut self,
        found: Result<(TerminalApp, TerminalAppAction), String>,
        cx: &mut Context<Self>,
    ) {
        self.terminal_app.task = None;
        self.terminal_app.row = match found {
            Ok((app, action)) => TerminalAppRow::Found { app, action },
            // The lookup itself failed (its task panicked): say nothing rather
            // than claim the terminal app is missing.
            Err(e) => {
                tracing::debug!("the terminal app lookup failed: {e}");
                TerminalAppRow::Hidden
            }
        };
        self.push_terminal_app_row(cx);
    }

    /// Preferences closed: no lookup is left running, and the row is gone.
    pub(super) fn stop_terminal_app_lookup(&mut self) {
        self.terminal_app.task = None;
        self.terminal_app.row = TerminalAppRow::Hidden;
    }

    /// Tell an open Preferences what to show about the terminal app.
    fn push_terminal_app_row(&mut self, cx: &mut Context<Self>) {
        let row = self.terminal_app.row.clone();
        if let Some(view) = self.preferences.clone() {
            view.update(cx, |view, cx| view.set_terminal_app(row, cx));
        }
    }

    /// The launch check for a terminal app mismatch: once per launch, never
    /// under the setup assistant (the entry after it runs it), whatever
    /// `update_check` says. Without a lookup or a store it does nothing.
    /// The lookup and the stored dismissal are read off the UI thread. Needs
    /// the tokio runtime entered.
    pub(super) fn check_terminal_app_on_start(&mut self, cx: &mut Context<Self>) {
        if self.terminal_app.launch_done || self.onboarding_open() {
            return;
        }
        let (Some(lookup), Some(store)) = (
            self.terminal_app.lookup.clone(),
            self.terminal_app.store.clone(),
        ) else {
            return;
        };
        self.terminal_app.launch_done = true;
        let can_install = self.terminal_app.installer.is_some();
        let job = blocking(move || {
            let (app, action) = found_with_action(lookup.as_ref(), can_install);
            (app, action, store.dismissed())
        });
        self.terminal_app.launch_task = Some(cx.spawn(async move |this, cx| {
            let found = job.await;
            this.update(cx, |w, cx| w.terminal_app_launch_landed(found, cx))
                .ok();
        }));
    }

    fn terminal_app_launch_landed(
        &mut self,
        found: Result<(TerminalApp, TerminalAppAction, Option<VersionPair>), String>,
        cx: &mut Context<Self>,
    ) {
        self.terminal_app.launch_task = None;
        let (app, action, dismissed) = match found {
            Ok(found) => found,
            // The lookup itself failed (its task panicked): no mismatch is
            // known, so say nothing.
            Err(e) => {
                tracing::debug!("the terminal app launch check failed: {e}");
                return;
            }
        };
        let Some(mismatch) =
            rules::terminal_app_mismatch(&app, kimun_notes::update::CURRENT_VERSION)
        else {
            return;
        };
        if mismatch.is_dismissed(dismissed.as_ref()) {
            return;
        }
        let pair = mismatch.pair.clone();
        let dismiss = ToastAction::new(rules::MISMATCH_DISMISS_LABEL, move |w, _, cx| {
            w.dismiss_mismatch(pair.clone(), cx)
        });
        let actions = match action {
            TerminalAppAction::Takeover { path } => {
                let take_over =
                    ToastAction::new(rules::MISMATCH_TAKE_OVER_LABEL, move |w, window, cx| {
                        w.confirm_takeover(path.clone(), window, cx)
                    });
                vec![take_over, dismiss]
            }
            _ => vec![dismiss],
        };
        self.flash_error_until_closed(rules::mismatch_text(&mismatch), actions, cx);
    }

    /// Ask before the takeover of the terminal app at `path`, in a kit alert
    /// dialog: what replaces which file, and what changes. `Update` starts
    /// it, `Cancel` changes nothing.
    pub(crate) fn confirm_takeover(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = cx.entity().downgrade();
        let text: gpui_kit::SharedString = rules::takeover_text(&path, CURRENT_VERSION).into();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let workspace = workspace.clone();
            let path = path.clone();
            alert
                .confirm()
                .title(rules::takeover_title())
                // Named by its text, so a screen reader reads it.
                .description(
                    div()
                        .id(TAKEOVER_TEXT_ID)
                        .test_support()
                        .role(Role::Label)
                        .aria_label(text.clone())
                        .child(text.clone()),
                )
                .ok_text("Update")
                .cancel_text("Cancel")
                .on_ok(move |_, _, cx| {
                    let mode = OwnedMode::Takeover {
                        found: path.clone(),
                    };
                    workspace
                        .update(cx, |w, cx| w.start_owned_install(mode, cx))
                        .ok();
                    true
                })
        });
    }

    /// Install the terminal app that comes with the desktop app, or take one
    /// over, off the UI thread. A notice and the row say "installing…"
    /// meanwhile (the launch toast's takeover has no row to show it). A
    /// second request while one runs shows the notice again and starts
    /// nothing. Without an installer it does nothing. Needs the tokio runtime
    /// entered.
    pub(crate) fn start_owned_install(&mut self, mode: OwnedMode, cx: &mut Context<Self>) {
        if self.terminal_app.install_task.is_some() {
            self.flash(rules::TERMINAL_APP_INSTALLING_TEXT, cx);
            return;
        }
        let Some(installer) = self.terminal_app.installer.clone() else {
            return;
        };
        self.flash(rules::TERMINAL_APP_INSTALLING_TEXT, cx);
        self.terminal_app.row = TerminalAppRow::Installing;
        // A lookup that lands now would hide the install.
        self.terminal_app.task = None;
        self.push_terminal_app_row(cx);
        let job = blocking(move || installer.install(mode));
        self.terminal_app.install_task = Some(cx.spawn(async move |this, cx| {
            let done = job.await.and_then(|done| done);
            this.update(cx, |w, cx| w.owned_install_landed(done, cx))
                .ok();
        }));
    }

    /// The install ended: a toast says how, and an open Preferences looks
    /// again. After a failure that gives the button back, so the user can
    /// try again, whatever the row showed when the install started.
    fn owned_install_landed(&mut self, done: Result<OwnedDone, String>, cx: &mut Context<Self>) {
        self.terminal_app.install_task = None;
        match done {
            Ok(done) => self.flash(rules::owned_installed_text(&done.version, &done.path), cx),
            Err(reason) => self.flash_error(rules::owned_failed_text(&reason), cx),
        }
        if self.preferences.is_some() {
            self.start_terminal_app_lookup(cx);
        }
    }

    /// The warning's action: store `pair` off the UI thread (the click
    /// already closed the toast). A failed save says so; the warning then
    /// returns at the next launch.
    fn dismiss_mismatch(&mut self, pair: VersionPair, cx: &mut Context<Self>) {
        let Some(store) = self.terminal_app.store.clone() else {
            return;
        };
        let job = blocking(move || store.dismiss(pair));
        self.terminal_app.save_task = Some(cx.spawn(async move |this, cx| {
            let saved = job.await.and_then(|saved| saved);
            this.update(cx, |w, cx| {
                w.terminal_app.save_task = None;
                if let Err(reason) = saved {
                    w.flash_error(rules::save_choice_failed_text(&reason), cx);
                }
            })
            .ok();
        }));
    }

    /// Replace the terminal app lookup (tests).
    #[cfg(test)]
    pub(crate) fn set_terminal_app_lookup(&mut self, lookup: Arc<dyn TerminalAppLookup>) {
        self.terminal_app.lookup = Some(lookup);
    }

    /// Replace the terminal app installer (tests).
    #[cfg(test)]
    pub(crate) fn set_terminal_app_installer(&mut self, installer: Arc<dyn TerminalAppInstaller>) {
        self.terminal_app.installer = Some(installer);
    }

    /// Replace the store of the dismissed pair (tests).
    #[cfg(test)]
    pub(crate) fn set_mismatch_store(&mut self, store: Arc<dyn MismatchStore>) {
        self.terminal_app.store = Some(store);
    }

    /// Whether the launch check's lookup still runs (tests).
    #[cfg(test)]
    pub(crate) fn terminal_app_launch_running(&self) -> bool {
        self.terminal_app.launch_task.is_some()
    }
}

/// The lookup's answer with what the row offers for it. Blocking: the action
/// rule reads the filesystem on Windows. Without an installer the row only
/// reports.
fn found_with_action(
    lookup: &dyn TerminalAppLookup,
    can_install: bool,
) -> (TerminalApp, TerminalAppAction) {
    let (app, desktop) = lookup.find();
    let action = if can_install {
        rules::terminal_app_action(&app, &desktop, CURRENT_VERSION)
    } else {
        TerminalAppAction::Nothing
    };
    (app, action)
}
