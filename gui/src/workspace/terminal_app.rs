//! The **terminal app** seen from the window, in two places. The window never
//! installs or updates it (`CONTEXT.md`, GUI).
//!
//! - Preferences > Display shows whether `kimun` is installed and which
//!   version it is, read-only. It looks **each time Preferences open** (so a
//!   terminal app updated in a shell shows its new version the next time).
//!   While the lookup runs the row says "checking…".
//! - At launch, once, the window warns about a **terminal app mismatch**: the
//!   installed terminal app reports another version, and two versions can
//!   break the notes index. The warning is an error toast that stays until
//!   the user closes it. Its action stores the pair of versions, so that pair
//!   never warns again ([`MismatchStore`]). The check runs where the update
//!   check runs, never under the setup assistant, and ignores `update_check`.
//!
//! The lookup is [`kimun_notes::update::detect_terminal_app`]: the install
//! marker's directory, then `PATH`, then `kimun --version` with a two-second
//! limit. It starts a process, so it runs on tokio's blocking pool, never on
//! the UI thread. The launch check and the row each look on their own. The
//! rules and the words are `logic::update`'s ([`terminal_app_text`],
//! [`terminal_app_mismatch`]).
//!
//! [`terminal_app_text`]: kimun_notes::logic::update::terminal_app_text
//! [`terminal_app_mismatch`]: kimun_notes::logic::update::terminal_app_mismatch

use std::sync::Arc;

use gpui_kit::{Context, Task};
use kimun_notes::logic::update as rules;
use kimun_notes::update::{TerminalApp, VersionPair};

use super::{ToastAction, Workspace};
use crate::tasks::blocking;

/// What Preferences shows about the terminal app: no row, the lookup under
/// way, or what it found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum TerminalAppRow {
    #[default]
    Hidden,
    Checking,
    Found(TerminalApp),
}

/// Looks for the terminal app. Blocking: it runs on the blocking pool.
pub(crate) trait TerminalAppLookup: Send + Sync {
    fn find(&self) -> TerminalApp;
}

/// The real lookup, over the config directory that holds the install marker.
/// Not built under `cfg(test)`: a test never starts a process on the machine.
#[cfg(not(test))]
struct SystemLookup {
    config_dir: std::path::PathBuf,
}

#[cfg(not(test))]
impl TerminalAppLookup for SystemLookup {
    fn find(&self) -> TerminalApp {
        kimun_notes::update::detect_terminal_app(&self.config_dir)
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
/// now and the lookup under way, and the launch check with its dismissal.
pub(crate) struct TerminalAppHost {
    lookup: Option<Arc<dyn TerminalAppLookup>>,
    row: TerminalAppRow,
    task: Option<Task<()>>,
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
    ) -> Self {
        Self {
            lookup,
            row: TerminalAppRow::Hidden,
            task: None,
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
        let Some(lookup) = self.terminal_app.lookup.clone() else {
            self.terminal_app.row = TerminalAppRow::Hidden;
            self.push_terminal_app_row(cx);
            return;
        };
        self.terminal_app.row = TerminalAppRow::Checking;
        self.push_terminal_app_row(cx);
        let job = blocking(move || lookup.find());
        self.terminal_app.task = Some(cx.spawn(async move |this, cx| {
            let found = job.await;
            this.update(cx, |w, cx| w.terminal_app_landed(found, cx))
                .ok();
        }));
    }

    fn terminal_app_landed(&mut self, found: Result<TerminalApp, String>, cx: &mut Context<Self>) {
        self.terminal_app.task = None;
        self.terminal_app.row = match found {
            Ok(app) => TerminalAppRow::Found(app),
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
        let job = blocking(move || (lookup.find(), store.dismissed()));
        self.terminal_app.launch_task = Some(cx.spawn(async move |this, cx| {
            let found = job.await;
            this.update(cx, |w, cx| w.terminal_app_launch_landed(found, cx))
                .ok();
        }));
    }

    fn terminal_app_launch_landed(
        &mut self,
        found: Result<(TerminalApp, Option<VersionPair>), String>,
        cx: &mut Context<Self>,
    ) {
        self.terminal_app.launch_task = None;
        let (app, dismissed) = match found {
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
        let action = ToastAction::new(rules::MISMATCH_DISMISS_LABEL, move |w, _, cx| {
            w.dismiss_mismatch(pair.clone(), cx)
        });
        self.flash_error_until_closed(rules::mismatch_text(&mismatch), action, cx);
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
