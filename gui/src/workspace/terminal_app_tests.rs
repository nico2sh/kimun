//! UI integration tests for the terminal app in the window
//! ([`terminal_app`]): the Preferences row with its install and takeover,
//! the takeover dialog, and the launch warning for a terminal app mismatch.
//! The lookup, the installer and the dismissal store are fakes: no process,
//! no file outside the temp vault.
//!
//! [`terminal_app`]: super::terminal_app
#![cfg(test)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, TestAppContext};
use kimun_core::nfs::VaultPath;
use kimun_notes::logic::update::{self as rules, DesktopInstall};
use kimun_notes::update::{
    CURRENT_VERSION, InstallChannel, OwnedDone, OwnedMode, TerminalApp, VersionPair,
};
use tokio::runtime::Runtime;

use super::preferences::{Section, TERMINAL_APP_BUTTON_ID, TERMINAL_APP_ID};
use super::start_tests::{Started, drive, runtime, vault_start};
use super::terminal_app::{MismatchStore, TerminalAppInstaller, TerminalAppLookup};
use super::update::ACTION_TOAST_LIFETIME;
use super::update_tests::{on_vault, open_configured, set_update_check, vault};
use super::{TOAST_ACTION_ID, TOAST_SECOND_ACTION_ID};
use crate::startup::{FirstNote, Start};
use crate::test_vault::TestVault;

// ---- Preferences > Display: the terminal app row --------------------------------

/// A lookup the test steers: it answers from a queue, and each call waits
/// until the test lets it go, so the "checking…" state can be seen.
struct FakeTerminalApp {
    answers: std::sync::Mutex<std::collections::VecDeque<TerminalApp>>,
    gate: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    asked: std::sync::atomic::AtomicUsize,
    /// What the lookup says about the desktop app's own install.
    desktop: DesktopInstall,
}

/// A desktop app that can replace itself, so it can own a terminal app.
fn updating_desktop() -> DesktopInstall {
    DesktopInstall {
        can_update: true,
        exe_dir: None,
        host: kimun_core::system::Host::Unix,
    }
}

impl FakeTerminalApp {
    /// The lookup, and the sender that lets one call finish. The desktop app
    /// cannot update itself, so the row only reports.
    fn new(answers: Vec<TerminalApp>) -> (Arc<Self>, std::sync::mpsc::Sender<()>) {
        Self::with_desktop(
            answers,
            DesktopInstall {
                can_update: false,
                ..updating_desktop()
            },
        )
    }

    /// [`Self::new`] for a desktop app that can update itself.
    fn updating(answers: Vec<TerminalApp>) -> (Arc<Self>, std::sync::mpsc::Sender<()>) {
        Self::with_desktop(answers, updating_desktop())
    }

    fn with_desktop(
        answers: Vec<TerminalApp>,
        desktop: DesktopInstall,
    ) -> (Arc<Self>, std::sync::mpsc::Sender<()>) {
        let (release, gate) = std::sync::mpsc::channel();
        let fake = Arc::new(Self {
            answers: std::sync::Mutex::new(answers.into()),
            gate: std::sync::Mutex::new(gate),
            asked: Default::default(),
            desktop,
        });
        (fake, release)
    }

    fn asked(&self) -> usize {
        self.asked.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl TerminalAppLookup for FakeTerminalApp {
    fn find(&self) -> (TerminalApp, DesktopInstall) {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // A closed gate (the test is over) lets the call through.
        let _ = self.gate.lock().unwrap().recv();
        let app = self
            .answers
            .lock()
            .unwrap()
            .pop_front()
            .expect("an answer that the test did not script");
        (app, self.desktop.clone())
    }
}

/// The window on a vault, the update check off, with `fake` as its terminal app lookup.
fn with_terminal_app(
    cx: &mut TestAppContext,
    rt: &Runtime,
    fake: &Arc<FakeTerminalApp>,
) -> (TestVault, Started) {
    let v = vault(rt);
    set_update_check(&v, false);
    let s = on_vault(cx, rt, &v, None);
    let lookup = fake.clone() as Arc<dyn TerminalAppLookup>;
    s.up_on_window(cx, |w, _, _| w.set_terminal_app_lookup(lookup));
    (v, s)
}

fn open_display(s: &Started, rt: &Runtime, cx: &mut TestAppContext) {
    s.pf_route(cx);
    s.pf_loaded(rt, cx);
    s.pf_section(cx, Section::Display);
}

/// The row says "checking…" while the lookup runs, then the text for what it found: an older
/// terminal app gets the update hint.
#[gpui_kit::test]
fn preferences_shows_the_terminal_app_after_checking(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![TerminalApp::Installed {
        version: "0.0.1".into(),
        path: "/home/me/.local/bin/kimun".into(),
        channel: kimun_notes::update::InstallChannel::Script,
    }]);
    let (_v, s) = with_terminal_app(cx, &rt, &fake);
    open_display(&s, &rt, cx);
    assert_eq!(
        s.up_label(TERMINAL_APP_ID, cx).as_deref(),
        Some("Terminal app: checking…")
    );

    release.send(()).unwrap();
    let current = kimun_notes::update::CURRENT_VERSION;
    let expected =
        format!("Terminal app: 0.0.1 (this app is {current}). Run `kimun update` to update it.");
    drive(&rt, cx, |cx| {
        s.up_label(TERMINAL_APP_ID, cx).as_deref() == Some(expected.as_str())
    });
}

/// Each way the lookup can end has its own words.
#[gpui_kit::test]
fn the_terminal_app_row_words_what_was_found(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let current = kimun_notes::update::CURRENT_VERSION;
    for (found, text) in [
        (
            TerminalApp::NotInstalled,
            "Terminal app: not installed".to_string(),
        ),
        (
            TerminalApp::Installed {
                version: current.into(),
                path: "/home/me/.local/bin/kimun".into(),
                channel: kimun_notes::update::InstallChannel::Script,
            },
            format!("Terminal app: {current}"),
        ),
        (
            TerminalApp::VersionUnknown {
                path: "/x/kimun".into(),
            },
            "Terminal app: found at /x/kimun, version unknown".to_string(),
        ),
    ] {
        let (fake, release) = FakeTerminalApp::new(vec![found]);
        let (_v, s) = with_terminal_app(cx, &rt, &fake);
        open_display(&s, &rt, cx);
        release.send(()).unwrap();
        drive(&rt, cx, |cx| {
            s.up_label(TERMINAL_APP_ID, cx).as_deref() == Some(text.as_str())
        });
    }
}

/// Each open of Preferences looks again: a terminal app updated in a shell shows its new version.
#[gpui_kit::test]
fn each_open_of_preferences_looks_again(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let current = kimun_notes::update::CURRENT_VERSION;
    let (fake, release) = FakeTerminalApp::new(vec![
        TerminalApp::NotInstalled,
        TerminalApp::Installed {
            version: current.into(),
            path: "/home/me/.local/bin/kimun".into(),
            channel: kimun_notes::update::InstallChannel::Script,
        },
    ]);
    let (_v, s) = with_terminal_app(cx, &rt, &fake);
    open_display(&s, &rt, cx);
    release.send(()).unwrap();
    drive(&rt, cx, |cx| {
        s.up_label(TERMINAL_APP_ID, cx).as_deref() == Some("Terminal app: not installed")
    });

    // Close Preferences, open them again.
    s.up_press("escape", cx);
    assert!(!s.pf_is_open(cx), "Preferences closed");
    open_display(&s, &rt, cx);
    assert_eq!(
        s.up_label(TERMINAL_APP_ID, cx).as_deref(),
        Some("Terminal app: checking…"),
        "the old answer is not shown while the new lookup runs"
    );
    release.send(()).unwrap();
    let expected = format!("Terminal app: {current}");
    drive(&rt, cx, |cx| {
        s.up_label(TERMINAL_APP_ID, cx).as_deref() == Some(expected.as_str())
    });
    assert_eq!(fake.asked(), 2);
}

/// With no lookup (a window that cannot find its config directory, and every test that does not
/// give one) there is no row.
#[gpui_kit::test]
fn without_a_lookup_there_is_no_terminal_app_row(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    set_update_check(&v, false);
    let s = on_vault(cx, &rt, &v, None);
    open_display(&s, &rt, cx);
    assert!(s.up_label(TERMINAL_APP_ID, cx).is_none());
}

// ---- The terminal app mismatch warning at launch --------------------------------

/// A dismissal store in memory: no file. `fail` makes each save fail with that reason.
#[derive(Default)]
struct MemoryStore {
    pair: std::sync::Mutex<Option<VersionPair>>,
    fail: Option<String>,
}

impl MemoryStore {
    fn holding(desktop: &str, terminal: &str) -> Arc<Self> {
        Arc::new(Self {
            pair: std::sync::Mutex::new(Some(pair(desktop, terminal))),
            fail: None,
        })
    }

    fn stored(&self) -> Option<VersionPair> {
        self.pair.lock().unwrap().clone()
    }
}

impl MismatchStore for MemoryStore {
    fn dismissed(&self) -> Option<VersionPair> {
        self.stored()
    }

    fn dismiss(&self, pair: VersionPair) -> Result<(), String> {
        if let Some(reason) = &self.fail {
            return Err(reason.clone());
        }
        *self.pair.lock().unwrap() = Some(pair);
        Ok(())
    }
}

/// A lookup whose task fails: `find` panics. It counts its calls first.
#[derive(Default)]
struct BrokenLookup {
    asked: std::sync::atomic::AtomicUsize,
}

impl TerminalAppLookup for BrokenLookup {
    fn find(&self) -> (TerminalApp, DesktopInstall) {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        panic!("the lookup broke");
    }
}

fn pair(desktop: &str, terminal: &str) -> VersionPair {
    VersionPair {
        desktop: desktop.into(),
        terminal: terminal.into(),
    }
}

fn installed(version: &str) -> TerminalApp {
    TerminalApp::Installed {
        version: version.into(),
        path: "/home/me/.local/bin/kimun".into(),
        channel: kimun_notes::update::InstallChannel::Script,
    }
}

/// The mismatch warning for a terminal app at `terminal`.
fn warning(terminal: &str) -> String {
    let m =
        rules::terminal_app_mismatch(&installed(terminal), CURRENT_VERSION).expect("a mismatch");
    rules::mismatch_text(&m)
}

/// The window on a fresh vault with the update check off, `lookup` and `store` set before the
/// launch, `a.md` open.
fn launch(
    cx: &mut TestAppContext,
    rt: &Runtime,
    lookup: Arc<dyn TerminalAppLookup>,
    store: Arc<dyn MismatchStore>,
) -> (TestVault, Started) {
    let v = vault(rt);
    set_update_check(&v, false);
    let s = open_configured(
        cx,
        vault_start(&v, FirstNote::Note(VaultPath::new("a.md"))),
        v.settings.clone(),
        move |w| {
            w.set_terminal_app_lookup(lookup);
            w.set_mismatch_store(store);
            w.set_terminal_app_installer(idle_installer());
        },
    );
    drive(rt, cx, |cx| !s.indexing(cx) && s.text(cx) == "alpha");
    (v, s)
}

impl Started {
    /// Whether the launch check's lookup still runs.
    fn launch_checking(&self, cx: &TestAppContext) -> bool {
        cx.read(|cx| self.workspace.read(cx).terminal_app_launch_running())
    }

    /// Drive until the launch check landed, then let its toast show.
    fn launch_landed(&self, rt: &Runtime, cx: &mut TestAppContext) {
        drive(rt, cx, |cx| !self.launch_checking(cx));
        self.age_toasts(Duration::from_millis(500), cx);
    }
}

/// An older terminal app: one error toast at launch, with the dismiss action.
#[gpui_kit::test]
fn an_older_terminal_app_warns_at_launch(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    let (_v, s) = launch(cx, &rt, fake, Arc::new(MemoryStore::default()));
    s.launch_landed(&rt, cx);
    assert_eq!(s.up_flashes(cx), [(warning("0.0.1"), true)]);
    assert_eq!(s.up_toasts(cx), [warning("0.0.1")]);
    assert_eq!(
        s.up_action_label(cx).as_deref(),
        Some(rules::MISMATCH_DISMISS_LABEL)
    );
}

/// A newer terminal app: the warning points at the desktop app's own update.
#[gpui_kit::test]
fn a_newer_terminal_app_warns_at_launch(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("999.0.0")]);
    release.send(()).unwrap();
    let (_v, s) = launch(cx, &rt, fake, Arc::new(MemoryStore::default()));
    s.launch_landed(&rt, cx);
    let flashes = s.up_flashes(cx);
    assert_eq!(flashes.len(), 1);
    assert!(
        flashes[0]
            .0
            .contains("Check for updates in Preferences > Display."),
        "{flashes:?}"
    );
}

/// A matching, missing or unknown terminal app is no mismatch: no toast.
#[gpui_kit::test]
fn a_matching_missing_or_unknown_terminal_app_does_not_warn(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    for found in [
        installed(CURRENT_VERSION),
        TerminalApp::NotInstalled,
        TerminalApp::VersionUnknown {
            path: "/x/kimun".into(),
        },
    ] {
        let (fake, release) = FakeTerminalApp::new(vec![found.clone()]);
        release.send(()).unwrap();
        let (_v, s) = launch(cx, &rt, fake.clone(), Arc::new(MemoryStore::default()));
        s.launch_landed(&rt, cx);
        assert_eq!(fake.asked(), 1, "{found:?}: looked");
        assert!(s.up_flashes(cx).is_empty(), "{found:?}: no toast");
    }
}

/// The exact pair the user dismissed: no toast.
#[gpui_kit::test]
fn a_dismissed_pair_does_not_warn(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    let store = MemoryStore::holding(CURRENT_VERSION, "0.0.1");
    let (_v, s) = launch(cx, &rt, fake.clone(), store);
    s.launch_landed(&rt, cx);
    assert_eq!(fake.asked(), 1);
    assert!(s.up_flashes(cx).is_empty());
}

/// A dismissal for another terminal version does not cover this one.
#[gpui_kit::test]
fn a_dismissal_for_another_terminal_version_still_warns(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    let store = MemoryStore::holding(CURRENT_VERSION, "0.0.2");
    let (_v, s) = launch(cx, &rt, fake, store);
    s.launch_landed(&rt, cx);
    assert_eq!(s.up_flashes(cx), [(warning("0.0.1"), true)]);
}

/// The action stores the pair and closes the toast.
#[gpui_kit::test]
fn the_action_stores_the_pair_and_closes_the_toast(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    let store = Arc::new(MemoryStore::default());
    let (_v, s) = launch(cx, &rt, fake, store.clone());
    s.launch_landed(&rt, cx);
    s.up_click(TOAST_ACTION_ID, cx);
    drive(&rt, cx, |_| store.stored().is_some());
    assert_eq!(store.stored(), Some(pair(CURRENT_VERSION, "0.0.1")));
    s.age_toasts(Duration::from_millis(500), cx);
    assert!(s.up_toasts(cx).is_empty());
    assert_eq!(s.up_flashes(cx).len(), 1, "no error toast");
}

/// A failed save says so in an error toast.
#[gpui_kit::test]
fn a_failed_save_shows_an_error_toast(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    let store = Arc::new(MemoryStore {
        pair: Default::default(),
        fail: Some("disk full".into()),
    });
    let (_v, s) = launch(cx, &rt, fake, store.clone());
    s.launch_landed(&rt, cx);
    s.up_click(TOAST_ACTION_ID, cx);
    drive(&rt, cx, |cx| s.up_flashes(cx).len() == 2);
    assert_eq!(
        s.up_flashes(cx).last(),
        Some(&("Cannot save the choice: disk full".to_string(), true))
    );
    assert_eq!(store.stored(), None);
}

/// The warning outlives the action toasts' ten seconds.
#[gpui_kit::test]
fn the_warning_does_not_close_after_ten_seconds(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    let (_v, s) = launch(cx, &rt, fake, Arc::new(MemoryStore::default()));
    s.launch_landed(&rt, cx);
    s.age_toasts(ACTION_TOAST_LIFETIME + Duration::from_secs(1), cx);
    assert_eq!(s.up_toasts(cx), [warning("0.0.1")]);
}

/// The check is no update check: `update_check` off does not stop it.
#[gpui_kit::test]
fn the_check_runs_with_update_check_off(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    // `launch` turns the update check off.
    let (v, s) = launch(cx, &rt, fake, Arc::new(MemoryStore::default()));
    assert!(!v.settings.read().unwrap().update_check());
    s.launch_landed(&rt, cx);
    assert_eq!(s.up_flashes(cx).len(), 1);
}

/// A later entry (a vault reopen) does not look or warn again.
#[gpui_kit::test]
fn the_warning_shows_once_per_launch(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    let (_v, s) = launch(cx, &rt, fake.clone(), Arc::new(MemoryStore::default()));
    s.launch_landed(&rt, cx);
    s.up_on_window(cx, |w, _, cx| w.check_terminal_app_on_start(cx));
    s.launch_landed(&rt, cx);
    assert_eq!(fake.asked(), 1);
    assert_eq!(s.up_flashes(cx).len(), 1);
}

/// Under the setup assistant nothing is looked up; the entry after it checks.
#[gpui_kit::test]
fn the_terminal_app_check_waits_for_the_setup_assistant(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    let lookup = fake.clone() as Arc<dyn TerminalAppLookup>;
    let s = open_configured(cx, Start::NoWorkspace, v.settings.clone(), move |w| {
        w.set_terminal_app_lookup(lookup);
        w.set_mismatch_store(Arc::new(MemoryStore::default()));
    });
    drive(&rt, cx, |cx| {
        cx.read(|cx| s.workspace.read(cx).onboarding_open())
    });
    assert_eq!(fake.asked(), 0, "not under the assistant");
    s.up_on_window(cx, |w, _, cx| {
        w.drop_onboarding();
        w.check_terminal_app_on_start(cx);
    });
    s.launch_landed(&rt, cx);
    assert_eq!(fake.asked(), 1);
    assert_eq!(s.up_flashes(cx), [(warning("0.0.1"), true)]);
}

/// A lookup task that fails says nothing.
#[gpui_kit::test]
fn a_failed_launch_lookup_is_silent(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let broken = Arc::new(BrokenLookup::default());
    let (_v, s) = launch(cx, &rt, broken.clone(), Arc::new(MemoryStore::default()));
    s.launch_landed(&rt, cx);
    assert_eq!(
        broken.asked.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the check ran"
    );
    assert!(s.up_flashes(cx).is_empty());
}

/// Preferences opened while the launch lookup runs: both lookups land, the row shows what was
/// found, and one toast shows.
#[gpui_kit::test]
fn a_preferences_open_during_the_launch_check_keeps_both(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1"), installed("0.0.1")]);
    let (_v, s) = launch(cx, &rt, fake.clone(), Arc::new(MemoryStore::default()));
    assert!(s.launch_checking(cx), "the launch lookup is held");
    open_display(&s, &rt, cx);
    assert_eq!(
        s.up_label(TERMINAL_APP_ID, cx).as_deref(),
        Some("Terminal app: checking…")
    );
    release.send(()).unwrap();
    release.send(()).unwrap();
    let expected = format!(
        "Terminal app: 0.0.1 (this app is {CURRENT_VERSION}). Run `kimun update` to update it."
    );
    drive(&rt, cx, |cx| {
        s.up_label(TERMINAL_APP_ID, cx).as_deref() == Some(expected.as_str())
    });
    s.launch_landed(&rt, cx);
    assert_eq!(fake.asked(), 2);
    assert_eq!(s.up_flashes(cx), [(warning("0.0.1"), true)]);
}

// ---- Install and take over the terminal app --------------------------------

/// An installer the test steers: each call waits until the test lets it go,
/// so the "installing…" row can be seen, then gives `answer`.
struct FakeInstaller {
    answer: Result<OwnedDone, String>,
    gate: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    modes: std::sync::Mutex<Vec<OwnedMode>>,
}

impl FakeInstaller {
    fn answering(answer: Result<OwnedDone, String>) -> (Arc<Self>, std::sync::mpsc::Sender<()>) {
        let (release, gate) = std::sync::mpsc::channel();
        let fake = Arc::new(Self {
            answer,
            gate: std::sync::Mutex::new(gate),
            modes: Default::default(),
        });
        (fake, release)
    }

    fn modes(&self) -> Vec<OwnedMode> {
        self.modes.lock().unwrap().clone()
    }
}

impl TerminalAppInstaller for FakeInstaller {
    fn install(&self, mode: OwnedMode) -> Result<OwnedDone, String> {
        self.modes.lock().unwrap().push(mode);
        let _ = self.gate.lock().unwrap().recv();
        self.answer.clone()
    }
}

/// An installer no test lets run: the row and the warning offer what the
/// lookup allows.
fn idle_installer() -> Arc<FakeInstaller> {
    FakeInstaller::answering(Ok(done())).0
}

const SCRIPT_PATH: &str = "/home/me/.local/bin/kimun";

fn owned(version: &str) -> TerminalApp {
    TerminalApp::Installed {
        version: version.into(),
        path: SCRIPT_PATH.into(),
        channel: InstallChannel::Desktop,
    }
}

fn done() -> OwnedDone {
    OwnedDone {
        path: PathBuf::from(SCRIPT_PATH),
        version: CURRENT_VERSION.into(),
    }
}

/// [`with_terminal_app`] with `installer` too.
fn with_installer(
    cx: &mut TestAppContext,
    rt: &Runtime,
    fake: &Arc<FakeTerminalApp>,
    installer: &Arc<FakeInstaller>,
) -> (TestVault, Started) {
    let (v, s) = with_terminal_app(cx, rt, fake);
    let installer = installer.clone() as Arc<dyn TerminalAppInstaller>;
    s.up_on_window(cx, |w, _, _| w.set_terminal_app_installer(installer));
    (v, s)
}

/// Preferences > Display open, the lookup let through and landed on `text`.
fn row_landed(
    s: &Started,
    rt: &Runtime,
    release: &std::sync::mpsc::Sender<()>,
    text: &str,
    cx: &mut TestAppContext,
) {
    open_display(s, rt, cx);
    release.send(()).unwrap();
    drive(rt, cx, |cx| {
        s.up_label(TERMINAL_APP_ID, cx).as_deref() == Some(text)
    });
}

/// Whether the open alert dialog holds an element named `words`.
fn alert_says(s: &Started, words: &str, cx: &mut TestAppContext) -> bool {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        !window.find_all_by_label(words).is_empty()
    })
    .unwrap()
}

fn alert_open(s: &Started, cx: &mut TestAppContext) -> bool {
    cx.update_window(s.handle, |_, window, cx| {
        window.render_frame(cx);
        window.find_all_by_role(gpui_kit::Role::AlertDialog).len() == 1
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_row_offers_an_install_when_no_terminal_app_is_found(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::updating(vec![TerminalApp::NotInstalled]);
    let (_v, s) = with_installer(cx, &rt, &fake, &idle_installer());
    row_landed(&s, &rt, &release, "Terminal app: not installed", cx);
    assert_eq!(
        s.up_label(TERMINAL_APP_BUTTON_ID, cx).as_deref(),
        Some(rules::INSTALL_TERMINAL_APP_LABEL)
    );
}

#[gpui_kit::test]
fn the_row_offers_a_takeover_for_an_older_script_install(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::updating(vec![installed("0.0.1")]);
    let (_v, s) = with_installer(cx, &rt, &fake, &idle_installer());
    let text = rules::terminal_app_text(&installed("0.0.1"), CURRENT_VERSION);
    row_landed(&s, &rt, &release, &text, cx);
    assert_eq!(
        s.up_label(TERMINAL_APP_BUTTON_ID, cx).as_deref(),
        Some(rules::TAKE_OVER_LABEL)
    );
}

#[gpui_kit::test]
fn the_row_shows_an_owned_terminal_app_without_a_button(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::updating(vec![owned(CURRENT_VERSION)]);
    let (_v, s) = with_terminal_app(cx, &rt, &fake);
    row_landed(&s, &rt, &release, &rules::owned_text(CURRENT_VERSION), cx);
    assert_eq!(s.up_label(TERMINAL_APP_BUTTON_ID, cx), None);
}

/// A desktop app that cannot update itself only reports: no button.
#[gpui_kit::test]
fn a_desktop_app_that_cannot_update_itself_offers_no_install(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![TerminalApp::NotInstalled]);
    let (_v, s) = with_terminal_app(cx, &rt, &fake);
    row_landed(&s, &rt, &release, "Terminal app: not installed", cx);
    assert_eq!(s.up_label(TERMINAL_APP_BUTTON_ID, cx), None);
}

#[gpui_kit::test]
fn the_install_button_installs_and_shows_the_new_version(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) =
        FakeTerminalApp::updating(vec![TerminalApp::NotInstalled, owned(CURRENT_VERSION)]);
    let (installer, let_install) = FakeInstaller::answering(Ok(done()));
    let (_v, s) = with_installer(cx, &rt, &fake, &installer);
    row_landed(&s, &rt, &release, "Terminal app: not installed", cx);

    s.up_click(TERMINAL_APP_BUTTON_ID, cx);
    assert_eq!(
        s.up_label(TERMINAL_APP_ID, cx).as_deref(),
        Some(rules::TERMINAL_APP_INSTALLING_TEXT)
    );
    assert_eq!(
        s.up_label(TERMINAL_APP_BUTTON_ID, cx),
        None,
        "no second request"
    );
    let installing = (rules::TERMINAL_APP_INSTALLING_TEXT.to_string(), false);
    assert_eq!(
        s.up_flashes(cx),
        std::slice::from_ref(&installing),
        "the install says it runs"
    );
    // A second request (the launch toast's takeover) says so again and does
    // not start a second install.
    s.up_on_window(cx, |w, _, cx| w.start_owned_install(OwnedMode::Install, cx));
    assert_eq!(s.up_flashes(cx), [installing.clone(), installing]);
    drive(&rt, cx, |_| !installer.modes().is_empty());
    assert_eq!(installer.modes(), [OwnedMode::Install]);

    let_install.send(()).unwrap();
    let installed_text = rules::owned_installed_text(CURRENT_VERSION, SCRIPT_PATH.as_ref());
    drive(&rt, cx, |cx| {
        s.up_flashes(cx).contains(&(installed_text.clone(), false))
    });
    // Preferences are open: the row looks again.
    release.send(()).unwrap();
    let owned_text = rules::owned_text(CURRENT_VERSION);
    drive(&rt, cx, |cx| {
        s.up_label(TERMINAL_APP_ID, cx).as_deref() == Some(owned_text.as_str())
    });
    assert_eq!(installer.modes(), [OwnedMode::Install]);
    assert_eq!(fake.asked(), 2);
}

#[gpui_kit::test]
fn a_failed_install_shows_the_reason(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) =
        FakeTerminalApp::updating(vec![TerminalApp::NotInstalled, TerminalApp::NotInstalled]);
    let (installer, let_install) = FakeInstaller::answering(Err("disk full".into()));
    let (_v, s) = with_installer(cx, &rt, &fake, &installer);
    row_landed(&s, &rt, &release, "Terminal app: not installed", cx);
    s.up_click(TERMINAL_APP_BUTTON_ID, cx);
    let_install.send(()).unwrap();
    let failed = (rules::owned_failed_text("disk full"), true);
    drive(&rt, cx, |cx| s.up_flashes(cx).contains(&failed));
    // The row looks again, so it is right whatever it showed before: the
    // user can try again.
    release.send(()).unwrap();
    drive(&rt, cx, |cx| {
        s.up_label(TERMINAL_APP_ID, cx).as_deref() == Some("Terminal app: not installed")
    });
    assert_eq!(fake.asked(), 2);
    assert_eq!(
        s.up_label(TERMINAL_APP_BUTTON_ID, cx).as_deref(),
        Some(rules::INSTALL_TERMINAL_APP_LABEL)
    );
}

#[gpui_kit::test]
fn the_takeover_asks_first_and_cancel_changes_nothing(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) =
        FakeTerminalApp::updating(vec![installed("0.0.1"), owned(CURRENT_VERSION)]);
    let (installer, let_install) = FakeInstaller::answering(Ok(done()));
    let (_v, s) = with_installer(cx, &rt, &fake, &installer);
    let text = rules::terminal_app_text(&installed("0.0.1"), CURRENT_VERSION);
    row_landed(&s, &rt, &release, &text, cx);

    s.up_click(TERMINAL_APP_BUTTON_ID, cx);
    assert!(alert_open(&s, cx), "the takeover asks first");
    let text = rules::takeover_text(SCRIPT_PATH.as_ref(), CURRENT_VERSION);
    for words in [rules::takeover_title(), text.as_str(), "Update", "Cancel"] {
        assert!(alert_says(&s, words, cx), "the dialog says {words:?}");
    }
    s.up_press("escape", cx);
    assert!(!alert_open(&s, cx));
    assert!(installer.modes().is_empty(), "cancel changes nothing");
    assert!(s.pf_is_open(cx), "Preferences stay open");

    s.up_click(TERMINAL_APP_BUTTON_ID, cx);
    assert!(alert_open(&s, cx));
    let_install.send(()).unwrap();
    s.up_press("enter", cx);
    drive(&rt, cx, |_| !installer.modes().is_empty());
    assert_eq!(
        installer.modes(),
        [OwnedMode::Takeover {
            found: PathBuf::from(SCRIPT_PATH)
        }]
    );
}

#[gpui_kit::test]
fn the_launch_warning_offers_the_takeover_before_the_dismissal(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::updating(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    let (_v, s) = launch(cx, &rt, fake, Arc::new(MemoryStore::default()));
    s.launch_landed(&rt, cx);
    assert_eq!(s.up_toasts(cx), [warning("0.0.1")]);
    assert_eq!(
        s.up_label(TOAST_ACTION_ID, cx).as_deref(),
        Some(rules::MISMATCH_TAKE_OVER_LABEL)
    );
    assert_eq!(
        s.up_label(TOAST_SECOND_ACTION_ID, cx).as_deref(),
        Some(rules::MISMATCH_DISMISS_LABEL)
    );
    // The first button opens the takeover dialog.
    s.up_click(TOAST_ACTION_ID, cx);
    assert!(alert_open(&s, cx));
}

#[gpui_kit::test]
fn the_launch_warning_without_a_takeover_keeps_one_button(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::new(vec![installed("0.0.1")]);
    release.send(()).unwrap();
    let (_v, s) = launch(cx, &rt, fake, Arc::new(MemoryStore::default()));
    s.launch_landed(&rt, cx);
    assert_eq!(
        s.up_label(TOAST_ACTION_ID, cx).as_deref(),
        Some(rules::MISMATCH_DISMISS_LABEL)
    );
    assert_eq!(s.up_label(TOAST_SECOND_ACTION_ID, cx), None);
}

/// While the desktop app's own update installs, and after it until the
/// restart, the running desktop app is the old version: the install and the
/// takeover say to restart first and start nothing.
#[gpui_kit::test]
fn the_install_waits_for_the_desktop_update_restart(cx: &mut TestAppContext) {
    use kimun_notes::logic::update::UpdateOffer;
    use kimun_notes::update::{InstallRoute, UpdateStatus};
    let rt = runtime();
    let _guard = rt.enter();
    let (fake, release) = FakeTerminalApp::updating(vec![TerminalApp::NotInstalled]);
    let (installer, _let_install) = FakeInstaller::answering(Ok(done()));
    let (_v, s) = with_installer(cx, &rt, &fake, &installer);
    row_landed(&s, &rt, &release, "Terminal app: not installed", cx);
    let refused = (rules::TERMINAL_APP_WAITS_FOR_UPDATE_TEXT.to_string(), true);

    // The update installs.
    s.up_on_window(cx, |w, _, _| {
        let machine = &mut w.updates.machine;
        machine.begin_check(true);
        machine.check_landed(Ok(Some(UpdateStatus {
            current: CURRENT_VERSION.into(),
            latest: "999.0.0".into(),
            route: InstallRoute::ReplaceBinary,
            update_available: true,
            dismissed: false,
        })));
        assert!(machine.begin_install(&UpdateOffer::Install).is_some());
    });
    s.up_click(TERMINAL_APP_BUTTON_ID, cx);
    assert_eq!(s.up_flashes(cx), std::slice::from_ref(&refused));

    // The update is installed and waits for the restart: the takeover too.
    s.up_on_window(cx, |w, _, _| {
        w.updates.machine.install_landed(Ok("999.0.0".into()));
    });
    s.up_on_window(cx, |w, _, cx| {
        w.start_owned_install(
            OwnedMode::Takeover {
                found: SCRIPT_PATH.into(),
            },
            cx,
        )
    });
    assert_eq!(s.up_flashes(cx), [refused.clone(), refused]);
    cx.run_until_parked();
    assert!(installer.modes().is_empty(), "no install started");
    assert_eq!(
        s.up_label(TERMINAL_APP_BUTTON_ID, cx).as_deref(),
        Some(rules::INSTALL_TERMINAL_APP_LABEL),
        "the row still offers the install"
    );
}
