//! UI integration tests for Preferences (M9b-1, [`preferences`]): a real
//! `Workspace` over a real temp vault whose config file is the one saved
//! to, driven by keys and clicks.
//!
//! Like the startup tests, each test owns a current-thread tokio runtime and
//! drives it between GPUI's `run_until_parked` (`start_tests::drive`): the
//! model, the settings write and a reopen run on tokio.
//!
//! [`preferences`]: super::preferences
#![cfg(test)]

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{
    AppContext, Context, Entity, EntityId, Focusable as _, TestAppContext, Window, WindowOptions,
};
use kimun_notes::keys::leader::LeaderAction;
use kimun_notes::logic::layout::{Panel, Side};
use kimun_notes::logic::leader_route::LeaderRoute;
use kimun_notes::logic::message::AppMessage;
use kimun_notes::logic::preferences::{PreferencesModel, SortSlot};
use kimun_notes::logic::sort::{SortField, SortOrder};
use kimun_notes::settings::gui::{GuiSettings, ReduceMotion};
use kimun_notes::settings::themes::Theme;
use kimun_notes::settings::{AppSettings, EditorBackendSetting, SharedSettings, SortOrderSetting};
use tokio::runtime::Runtime;

use super::modal::ModalKind;
use super::palette::PaletteRun;
use super::preferences::{
    AUTOSAVE_ID, BACKEND_KEPT_ID, CANCEL_ID, DELAY_HELP, DELAY_HELP_ID, DELAY_ID, DISCARD_ID,
    DISPLAY_BEHAVIOR_GROUP_ID, DISPLAY_FONT_GROUP_ID, DISPLAY_GROUPS, DISPLAY_MOTION_GROUP_ID,
    DisplaySetting, FONT_DEFAULT_LABEL, FONT_FAMILY_ID, FONT_HELP, FONT_HELP_ID, FONT_LOADING_HELP,
    FONT_LOADING_HELP_ID, FONT_SIZE_ID, KEEP_EDITING_ID, MESSAGE_ID, PREFERENCES_ID,
    PreferencesView, RAIL_HELP, RAIL_HELP_ID, RAIL_ID, REDUCE_MOTION_HELP, REDUCE_MOTION_HELP_ID,
    REDUCE_MOTION_ID, SAVE_ID, SECTIONS_ID, Section, UPDATE_CHECK_HELP, UPDATE_CHECK_HELP_ID,
    UPDATE_CHECK_ID, UPDATE_CHECK_LABEL, needs_reopen, section_id, stepper_down_id, stepper_up_id,
    theme_row_id,
};
use super::start_tests::{Started, drive, runtime};
use super::{LayoutStore, Workspace};
use crate::editor_font::{self, EditorFontSetting};
use crate::editor_view::{self, EditorView};
use crate::keymap::{self, Keymap, Platform};
use crate::mono_families::{self, MonoFamilies};
use crate::startup::{FirstNote, Start, VaultStart};
use crate::test_vault::{NAME, TestVault, test_vault};
use crate::theme;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::select::SelectEvent;

/// The window as `main` builds it, on `start`, saving to `store`.
pub(super) fn open(
    cx: &mut TestAppContext,
    start: Start,
    settings: SharedSettings,
    store: LayoutStore,
) -> Started {
    cx.update(|cx| {
        gpui_kit::init(cx);
        editor_view::init(cx);
        crate::workspace::init_facet_keys(cx);
        keymap::init(cx, Keymap::defaults(Platform::LinuxWindows));
    });
    let layout =
        crate::shell_tree::restore(&GuiSettings::default(), crate::shell_tree::RESTORE_CAPS);
    let (handle, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                let editor = cx.new(|cx| EditorView::on_channel(false, tx.clone(), cx));
                let workspace = cx.new(|cx| {
                    let mut workspace =
                        Workspace::new(editor, Theme::default(), layout, store, window, cx);
                    workspace.start(start, settings, tx, rx, window, cx);
                    workspace
                });
                workspace.update(cx, |w, cx| {
                    w.apply_focus(window, cx);
                    w.guard_close(window, cx);
                });
                workspace
            })
        })
        .expect("open test window");
    Started { handle, workspace }
}

/// The config file `v`'s settings came from (and are saved to).
pub(super) fn config(v: &TestVault) -> PathBuf {
    v.settings.read().unwrap().config_file.clone().unwrap()
}

/// The settings as they are on disk now.
pub(super) fn on_disk(v: &TestVault) -> AppSettings {
    AppSettings::load_from_file(config(v)).expect("the config on disk loads")
}

/// A vault with `a.md` ("# A") open, the window saving to its config.
/// Its theme is named (the window's), so going back to it is clean.
pub(super) fn vault(rt: &Runtime) -> TestVault {
    let v = rt.block_on(test_vault(&[("a.md", "# A"), ("b.md", "# B")], &["a.md"]));
    v.settings.write().unwrap().theme = Theme::default().name;
    v
}

/// The window on `v`, indexed, `a.md` restored.
pub(super) fn on_vault(cx: &mut TestAppContext, rt: &Runtime, v: &TestVault) -> Started {
    let start = Start::Vault(VaultStart {
        vault: v.vault.clone(),
        name: NAME.into(),
        first: FirstNote::Restore,
    });
    let s = open(cx, start, v.settings.clone(), LayoutStore::File(config(v)));
    drive(rt, cx, |cx| !s.indexing(cx) && s.text(cx) == "# A");
    s
}

/// The window on `v` with Preferences open (the leader route), the draft
/// read.
fn with_prefs(cx: &mut TestAppContext, rt: &Runtime, v: &TestVault) -> Started {
    let s = on_vault(cx, rt, v);
    s.pf_route(cx);
    s.pf_loaded(rt, cx);
    s
}

/// Let the vault's background work land while the runtime is still up.
pub(super) fn settle(rt: &Runtime, cx: &mut TestAppContext) {
    let mut rounds = 0;
    drive(rt, cx, |_| {
        rounds += 1;
        rounds >= 40
    });
}

impl Started {
    fn pf_view(&self, cx: &TestAppContext) -> Entity<PreferencesView> {
        cx.read(|cx| self.workspace.read(cx).preferences.clone())
            .expect("Preferences are open")
    }

    pub(super) fn pf_is_open(&self, cx: &TestAppContext) -> bool {
        cx.read(|cx| self.workspace.read(cx).preferences.is_some())
    }

    pub(super) fn pf_read<R>(
        &self,
        cx: &TestAppContext,
        f: impl FnOnce(&PreferencesView) -> R,
    ) -> R {
        let view = self.pf_view(cx);
        cx.read(|cx| f(view.read(cx)))
    }

    pub(super) fn pf_model<R>(
        &self,
        cx: &TestAppContext,
        f: impl FnOnce(&PreferencesModel) -> R,
    ) -> R {
        self.pf_read(cx, |v| f(v.model().expect("the draft is read")))
    }

    pub(super) fn pf_with_view(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut PreferencesView, &mut Window, &mut Context<PreferencesView>),
    ) {
        let view = self.pf_view(cx);
        cx.update_window(self.handle, |_, window, cx| {
            view.update(cx, |v, cx| f(v, window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    }

    pub(super) fn pf_on_window<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R,
    ) -> R {
        let workspace = self.workspace.clone();
        let r = cx
            .update_window(self.handle, |_, window, cx| {
                workspace.update(cx, |w, cx| f(w, window, cx))
            })
            .unwrap();
        cx.run_until_parked();
        r
    }

    /// Open Preferences through the leader route (`v p`).
    pub(super) fn pf_route(&self, cx: &mut TestAppContext) {
        self.pf_on_window(cx, |w, window, cx| {
            assert_eq!(
                w.route_block(&LeaderRoute::OpenPreferences, Panel::Editor, cx),
                None
            );
            w.perform_route(LeaderRoute::OpenPreferences, window, cx)
        });
    }

    pub(super) fn pf_loaded(&self, rt: &Runtime, cx: &mut TestAppContext) {
        drive(rt, cx, |cx| self.pf_read(cx, |v| v.model().is_some()));
    }

    pub(super) fn pf_press(&self, key: &str, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, cx| window.press(key, cx))
            .unwrap();
        cx.run_until_parked();
    }

    pub(super) fn pf_typed(&self, text: &str, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, cx| window.input(text, cx))
            .unwrap();
        cx.run_until_parked();
    }

    pub(super) fn pf_click(&self, id: impl Into<gpui_kit::ElementId>, cx: &mut TestAppContext) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx)
        })
        .unwrap();
        cx.run_until_parked();
    }

    pub(super) fn pf_disabled(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).disabled() == Some(true)
        })
        .unwrap()
    }

    pub(super) fn pf_shows(
        &self,
        id: impl Into<gpui_kit::ElementId>,
        cx: &mut TestAppContext,
    ) -> bool {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some_and(|e| e.visible())
        })
        .unwrap()
    }

    /// Whether the handle `ix` of [`PreferencesView::handles`] has the
    /// keyboard.
    fn pf_focused(&self, ix: usize, cx: &mut TestAppContext) -> bool {
        let handle = self.pf_read(cx, |v| v.handles()[ix].clone());
        cx.update_window(self.handle, |_, window, _| handle.is_focused(window))
            .unwrap()
    }

    pub(super) fn pf_section(&self, cx: &mut TestAppContext, section: Section) {
        self.pf_click(section_id(section), cx);
        assert_eq!(self.pf_read(cx, |v| v.section()), section);
    }

    /// Select the next theme with the theme list's Down key; its name.
    fn pf_pick_next_theme(&self, cx: &mut TestAppContext) -> String {
        let next = next_theme(self, cx);
        self.pf_section(cx, Section::Appearance);
        self.pf_with_view(cx, |v, window, cx| {
            let handle = v.handles()[1].clone();
            window.focus(&handle, cx);
        });
        self.pf_press("down", cx);
        assert_eq!(self.pf_model(cx, |m| m.theme_name.clone()), next);
        next
    }

    fn pf_window_theme(&self, cx: &TestAppContext) -> String {
        cx.read(|cx| crate::theme::current(cx).name.clone())
    }

    /// Save, and wait until Preferences are gone and the window is calm.
    pub(super) fn pf_save(&self, rt: &Runtime, cx: &mut TestAppContext) {
        assert!(!self.pf_disabled(SAVE_ID, cx), "Save is enabled");
        self.pf_click(SAVE_ID, cx);
        drive(rt, cx, |cx| {
            cx.read(|cx| {
                let w = self.workspace.read(cx);
                w.preferences.is_none() && !w.reopen_running() && !w.status.indexing
            })
        });
    }

    /// The FILES entity: a reopen builds a new one.
    fn files_id(&self, cx: &TestAppContext) -> EntityId {
        cx.read(|cx| self.workspace.read(cx).files.clone().unwrap().entity_id())
    }

    fn autosave_interval(&self, cx: &TestAppContext) -> Option<u64> {
        cx.read(|cx| {
            self.workspace
                .read(cx)
                .active_state()
                .notes
                .as_ref()
                .and_then(|h| h.session.autosave_interval())
        })
    }
}

/// The index of the theme after the selected one (the list wraps).
fn next_theme(s: &Started, cx: &TestAppContext) -> String {
    s.pf_model(cx, |m| {
        m.themes[(m.theme_idx + 1) % m.themes.len()].name.clone()
    })
}

// ── entry ───────────────────────────────────────────────────────────────────

/// The leader route, F4, Ctrl+, and the palette each open Preferences over
/// the whole window, the section list holding the keyboard; a clean Esc
/// closes them.
#[gpui_kit::test]
fn opens_from_the_route_the_chords_and_the_palette(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    assert!(s.shows(PREFERENCES_ID, cx));
    assert!(!s.shows("rail", cx) && !s.shows("editor-panel", cx));
    assert!(s.pf_focused(0, cx), "the section list has the keyboard");
    assert_eq!(
        s.pf_read(cx, |v| v.section()),
        Section::Workspaces,
        "they open on Workspaces, as the TUI's"
    );
    assert!(s.pf_disabled(SAVE_ID, cx), "nothing to save yet");
    s.pf_press("escape", cx);
    assert!(!s.pf_is_open(cx), "clean: Esc closes at once");
    assert!(s.shows("rail", cx));

    for chord in ["f4", "ctrl-,"] {
        s.pf_press(chord, cx);
        assert!(s.pf_is_open(cx), "{chord} opens them");
        s.pf_loaded(&rt, cx);
        s.pf_click(CANCEL_ID, cx);
        assert!(!s.pf_is_open(cx));
    }

    let entry = cx.read(|cx| {
        s.workspace
            .read(cx)
            .palette_entries(Panel::Editor, cx)
            .into_iter()
            .find(|e| *e.run() == PaletteRun::Leaf(LeaderAction::VaultPreferences))
            .expect("the leaf is listed")
    });
    assert_eq!(entry.blocked(), None);
    assert_eq!(entry.label(), "+vault · preferences");
    s.pf_on_window(cx, |w, window, cx| {
        w.run_palette_row(PaletteRun::Leaf(LeaderAction::VaultPreferences), window, cx)
    });
    assert!(s.pf_is_open(cx));
    s.pf_loaded(&rt, cx);
    settle(&rt, cx);
}

/// Without a vault (a workspace that would not open) they open too.
#[gpui_kit::test]
fn opens_with_no_vault(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = open(
        cx,
        Start::OpenFailed("no vault in this test".into()),
        v.settings.clone(),
        LayoutStore::File(config(&v)),
    );
    cx.run_until_parked();
    s.pf_press("f4", cx);
    s.pf_loaded(&rt, cx);
    assert!(s.shows(PREFERENCES_ID, cx));
    s.pf_press("down", cx);
    s.pf_press("right", cx);
    s.pf_on_window(cx, |_, _, _| ());
}

/// Under the palette or the setup assistant they do not open.
#[gpui_kit::test]
fn refused_over_a_modal_or_the_setup_assistant(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = on_vault(cx, &rt, &v);
    s.pf_press("ctrl-shift-p", cx);
    assert_eq!(s.shown_modal(cx), Some(ModalKind::Palette));
    s.pf_press("f4", cx);
    s.pf_on_window(cx, |w, window, cx| w.open_preferences(window, cx));
    assert!(!s.pf_is_open(cx));
    assert_eq!(s.shown_modal(cx), Some(ModalKind::Palette));
    s.pf_press("escape", cx);
    s.settle_dialog(cx);

    s.pf_on_window(cx, |w, window, cx| w.open_onboarding(window, cx));
    assert!(cx.read(|cx| s.workspace.read(cx).onboarding_open()));
    s.pf_press("f4", cx);
    s.pf_on_window(cx, |w, window, cx| w.open_preferences(window, cx));
    assert!(!s.pf_is_open(cx));
    settle(&rt, cx);
}

/// While they show, the window's chords do nothing, and a leader leaf sent
/// on the channel is dropped.
#[gpui_kit::test]
fn shell_chords_are_inert_while_they_show(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    let left = |cx: &TestAppContext| cx.read(|cx| s.workspace.read(cx).side_drawn(Side::Left));
    let before = left(cx);
    s.pf_press("alt-l", cx);
    assert_eq!(left(cx), before, "the side toggle is inert");
    s.pf_press("ctrl-shift-p", cx);
    assert_eq!(s.shown_modal(cx), None, "no palette");
    s.pf_press("ctrl-shift-b", cx);
    assert!(cx.read(|cx| !s.workspace.read(cx).leader.is_pending()));
    s.pf_press("f5", cx);
    assert_eq!(s.shown_modal(cx), None, "no switcher");
    super::start_tests::send(
        &s,
        AppMessage::ExecuteLeaderAction(LeaderAction::VaultSwitch),
        cx,
    );
    cx.run_until_parked();
    assert_eq!(s.shown_modal(cx), None, "the leaf is dropped");
    assert!(s.pf_is_open(cx));
    settle(&rt, cx);
}

// ── editing ─────────────────────────────────────────────────────────────────

/// Up / Down walk the sections from the section list; a click shows one.
#[gpui_kit::test]
fn the_sections_walk_with_keys_and_clicks(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    let mut seen = vec![s.pf_read(cx, |v| v.section())];
    for _ in 0..10 {
        s.pf_press("down", cx);
        seen.push(s.pf_read(cx, |v| v.section()));
    }
    assert_eq!(
        seen,
        [
            Section::Workspaces,
            Section::Appearance,
            Section::Display,
            Section::Sorting,
            Section::Indexing,
            Section::Editor,
            Section::Llm,
            Section::Wiki,
            Section::RemoteImages,
            Section::Keyboard,
            Section::Keyboard,
        ]
    );
    for section in Section::ALL {
        assert!(s.pf_shows(section_id(section), cx), "{section:?} is listed");
    }
    s.pf_press("up", cx);
    assert_eq!(s.pf_read(cx, |v| v.section()), Section::RemoteImages);
    s.pf_section(cx, Section::Display);
    assert!(s.pf_shows(UPDATE_CHECK_ID, cx));
    assert!(
        s.pf_focused(0, cx),
        "a click leaves the keyboard on the list"
    );
    settle(&rt, cx);
}

/// Every section edits the draft only: the shared settings and the file stay
/// as they were until Save, which is enabled once the draft differs.
#[gpui_kit::test]
fn each_section_edits_the_draft_only(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let before = v.settings.read().unwrap().clone();
    let file = std::fs::read_to_string(config(&v)).unwrap();
    let s = with_prefs(cx, &rt, &v);

    // Appearance: Tab to the theme list, Down selects the next theme.
    let next = next_theme(&s, cx);
    s.pf_section(cx, Section::Appearance);
    s.pf_with_view(cx, |v, window, cx| {
        let handle = v.handles()[1].clone();
        window.focus(&handle, cx);
    });
    s.pf_press("down", cx);
    assert_eq!(s.pf_model(cx, |m| m.theme_name.clone()), next);
    assert!(!s.pf_disabled(SAVE_ID, cx), "a change enables Save");
    s.pf_press("up", cx);
    assert!(s.pf_disabled(SAVE_ID, cx), "back to clean: disabled again");

    // Display: the update check (a click), the which-key delay (keys and
    // buttons).
    s.pf_section(cx, Section::Display);
    let checked = s.pf_model(cx, |m| m.update_check);
    s.pf_click(UPDATE_CHECK_ID, cx);
    assert_eq!(s.pf_model(cx, |m| m.update_check), !checked);
    let delay = s.pf_model(cx, |m| m.leader_timeout_ms);
    s.pf_click(DELAY_ID, cx);
    s.pf_press("right", cx);
    s.pf_press("right", cx);
    assert_eq!(s.pf_model(cx, |m| m.leader_timeout_ms), delay + 100);
    s.pf_click(stepper_down_id(DELAY_ID), cx);
    assert_eq!(s.pf_model(cx, |m| m.leader_timeout_ms), delay + 50);

    // Sorting: the choices, as the radios set them.
    s.pf_section(cx, Section::Sorting);
    s.pf_with_view(cx, |v, _, cx| {
        v.set_sort(SortSlot::DefaultOrder, 1, cx);
        v.set_sort(SortSlot::JournalField, 1, cx);
    });
    assert_eq!(
        s.pf_model(cx, |m| (
            m.default_sort_order,
            m.sort_label(SortSlot::JournalField)
        )),
        (SortOrderSetting::Descending, "Title")
    );

    // Editor: the autosave stepper, the backend.
    s.pf_section(cx, Section::Editor);
    let autosave = s.pf_model(cx, |m| m.autosave_interval_secs);
    s.pf_click(AUTOSAVE_ID, cx);
    s.pf_press("right", cx);
    s.pf_press("right", cx);
    s.pf_press("left", cx);
    assert_eq!(s.pf_model(cx, |m| m.autosave_interval_secs), autosave + 5);
    s.pf_click(stepper_up_id(AUTOSAVE_ID), cx);
    assert_eq!(s.pf_model(cx, |m| m.autosave_interval_secs), autosave + 10);
    s.pf_with_view(cx, |v, _, cx| v.select_backend(1, cx));
    assert_eq!(
        s.pf_model(cx, |m| m.editor_backend),
        EditorBackendSetting::Vim
    );

    assert!(!s.pf_disabled(SAVE_ID, cx));
    assert_eq!(*v.settings.read().unwrap(), before, "memory untouched");
    assert_eq!(std::fs::read_to_string(config(&v)).unwrap(), file);
    settle(&rt, cx);
}

// ── leaving ─────────────────────────────────────────────────────────────────

/// A theme previews on the whole window at once. Esc asks, Esc again keeps
/// editing; Cancel asks, Discard puts the theme back. Nothing is saved.
#[gpui_kit::test]
fn the_theme_previews_live_and_cancel_restores_it(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let before = v.settings.read().unwrap().clone();
    let file = std::fs::read_to_string(config(&v)).unwrap();
    let s = with_prefs(cx, &rt, &v);
    let original = s.pf_window_theme(cx);
    let next = s.pf_pick_next_theme(cx);
    assert_eq!(s.pf_window_theme(cx), next, "the window shows it");
    let picked = s.pf_model(cx, |m| m.selected_theme().clone());
    cx.read(|cx| {
        let kit = gpui_kit::component::Theme::global(cx);
        let want: gpui_kit::Hsla = theme::panel_background(&picked).into();
        assert_eq!(kit.background, want, "the kit's components too");
    });

    // A click on a row previews too: back on the window's own theme (clean).
    s.pf_click(theme_row_id(&original), cx);
    assert_eq!(s.pf_window_theme(cx), original);
    assert!(s.pf_disabled(SAVE_ID, cx));
    s.pf_press("down", cx);
    assert_eq!(s.pf_window_theme(cx), next);
    s.pf_press("escape", cx);
    assert!(s.pf_read(cx, |v| v.confirm()).is_some(), "dirty: it asks");
    assert!(s.pf_shows(DISCARD_ID, cx));
    s.pf_press("escape", cx);
    assert!(
        s.pf_read(cx, |v| v.confirm()).is_none(),
        "Esc: keep editing"
    );
    assert!(s.pf_is_open(cx));
    s.pf_click(CANCEL_ID, cx);
    assert!(s.pf_read(cx, |v| v.confirm()).is_some());
    s.pf_click(KEEP_EDITING_ID, cx);
    assert!(s.pf_read(cx, |v| v.confirm()).is_none());
    assert_eq!(s.pf_window_theme(cx), next, "still previewing");
    s.pf_click(CANCEL_ID, cx);
    s.pf_click(DISCARD_ID, cx);
    assert!(!s.pf_is_open(cx));
    assert_eq!(s.pf_window_theme(cx), original, "the theme is back");
    cx.read(|cx| {
        let kit = gpui_kit::component::Theme::global(cx);
        let want: gpui_kit::Hsla = theme::panel_background(&Theme::default()).into();
        assert_eq!(kit.background, want);
    });
    settle(&rt, cx);
    assert_eq!(*v.settings.read().unwrap(), before, "Esc never saves");
    assert_eq!(std::fs::read_to_string(config(&v)).unwrap(), file);
}

/// With no theme configured, picking a theme enables Save and going back
/// to the one in effect disables it again: the draft is clean (M10d).
#[gpui_kit::test]
fn an_unset_theme_picked_and_put_back_is_clean(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    v.settings.write().unwrap().theme = String::new();
    let s = with_prefs(cx, &rt, &v);
    let original = s.pf_window_theme(cx);
    assert_eq!(original, Theme::default().name, "unset: the default");
    assert!(s.pf_disabled(SAVE_ID, cx));
    let next = s.pf_pick_next_theme(cx);
    assert_ne!(next, original);
    assert!(!s.pf_disabled(SAVE_ID, cx), "another theme: Save");
    s.pf_click(theme_row_id(&original), cx);
    assert_eq!(s.pf_model(cx, |m| m.theme_name.clone()), original);
    assert!(
        s.pf_disabled(SAVE_ID, cx),
        "back on the effective theme: clean"
    );
    // Clean: Esc closes without asking.
    s.pf_press("escape", cx);
    assert!(!s.pf_is_open(cx));
    settle(&rt, cx);
    assert_eq!(v.settings.read().unwrap().theme, "", "still unset");
}

/// Enter on the question discards.
#[gpui_kit::test]
fn enter_on_the_question_discards(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    s.pf_click(UPDATE_CHECK_ID, cx);
    s.pf_press("escape", cx);
    s.pf_press("enter", cx);
    assert!(!s.pf_is_open(cx));
    assert!(v.settings.read().unwrap().update_check(), "nothing applied");
    settle(&rt, cx);
}

/// The window's close with a changed draft asks first and keeps the window;
/// Discard then closes it. With a clean draft it closes as usual.
#[gpui_kit::test]
fn the_window_close_asks_when_dirty(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    assert!(
        s.pf_on_window(cx, |w, _, cx| w.preferences_allow_close(cx)),
        "clean: nothing to ask"
    );
    s.pf_section(cx, Section::Display);
    s.pf_click(UPDATE_CHECK_ID, cx);
    assert!(!s.pf_on_window(cx, |w, _, cx| w.should_close(cx)));
    assert_eq!(
        s.pf_read(cx, |v| v.confirm()).map(|c| c.close_window),
        Some(true)
    );
    assert!(s.pf_is_open(cx));
    s.pf_click(DISCARD_ID, cx);
    drive(&rt, cx, |cx| {
        cx.update_window(s.handle, |_, _, _| ()).is_err()
    });
}

/// `is_dirty` is cached between frames: every edit of the draft, and the
/// edit that undoes it, is seen at once.
#[gpui_kit::test]
fn the_dirty_answer_follows_every_edit(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    assert!(!s.pf_read(cx, |v| v.is_dirty()));
    assert!(!s.pf_read(cx, |v| v.is_dirty()), "the cached answer agrees");
    s.pf_section(cx, Section::Display);
    s.pf_click(UPDATE_CHECK_ID, cx);
    assert!(s.pf_read(cx, |v| v.is_dirty()));
    s.pf_click(UPDATE_CHECK_ID, cx);
    assert!(!s.pf_read(cx, |v| v.is_dirty()), "undone");
    s.pf_section(cx, Section::Sorting);
    s.pf_with_view(cx, |v, _, cx| v.set_sort(SortSlot::DefaultOrder, 1, cx));
    assert!(s.pf_read(cx, |v| v.is_dirty()));
}

// ── saving ──────────────────────────────────────────────────────────────────

/// Save writes every field to the file and applies it at once, without
/// entering the vault again: theme (window, editor, FILES), which-key delay
/// (the next leader sequence), autosave interval (the running tick), the
/// FILES sort default, the update check (stored).
#[gpui_kit::test]
fn save_persists_and_applies_without_a_reopen(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    let editor = cx.read(|cx| s.workspace.read(cx).active_state().editor.entity_id());
    let updates = s.pf_model(cx, |m| m.update_check);
    let autosave = s.autosave_interval(cx).expect("the tick runs");
    let next = s.pf_pick_next_theme(cx);

    s.pf_section(cx, Section::Display);
    s.pf_click(UPDATE_CHECK_ID, cx);
    s.pf_click(DELAY_ID, cx);
    for _ in 0..40 {
        s.pf_press("left", cx);
    }
    assert_eq!(s.pf_model(cx, |m| m.leader_timeout_ms), 0);

    s.pf_section(cx, Section::Sorting);
    s.pf_with_view(cx, |v, _, cx| v.set_sort(SortSlot::DefaultOrder, 1, cx));

    s.pf_section(cx, Section::Editor);
    s.pf_click(AUTOSAVE_ID, cx);
    s.pf_press("right", cx);
    s.pf_press("ctrl-s", cx);
    drive(&rt, cx, |cx| !s.pf_is_open(cx));

    // Memory and disk.
    for settings in [v.settings.read().unwrap().clone(), on_disk(&v)] {
        assert_eq!(settings.theme, next);
        assert_eq!(settings.update_check(), !updates);
        assert_eq!(settings.leader_timeout_ms, 0);
        assert_eq!(settings.default_sort_order, SortOrderSetting::Descending);
        assert_eq!(settings.autosave_interval_secs, autosave + 5);
    }
    // No reopen: the same views, the same note.
    assert_eq!(s.files_id(cx), files, "FILES was not rebuilt");
    assert!(!cx.read(|cx| s.workspace.read(cx).reopen_running()));
    assert_eq!(
        cx.read(|cx| s.workspace.read(cx).active_state().editor.entity_id()),
        editor
    );
    assert_eq!(s.text(cx), "# A");
    // Live: theme, autosave, sort, leader delay.
    assert_eq!(s.pf_window_theme(cx), next);
    assert_eq!(s.autosave_interval(cx), Some(autosave + 5));
    let sort = cx.read(|cx| {
        let files = s.workspace.read(cx).files.clone().unwrap();
        files.read(cx).model().current_sort()
    });
    assert_eq!(sort, (SortField::Name, SortOrder::Descending));
    // Save rebuilds the keymap for the host (`rebuild_keymap`), so the
    // leader chord is the host's, not the Linux table the window opened on.
    let leader = if cfg!(target_os = "macos") {
        "cmd-shift-b"
    } else {
        "ctrl-shift-b"
    };
    s.pf_press(leader, cx);
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert!(
        cx.read(|cx| s.workspace.read(cx).leader.which_key().is_some()),
        "a zero delay shows the which-key at once"
    );
    s.pf_press("escape", cx);
    settle(&rt, cx);
}

/// Plain → vim: the vault is entered again (the note flushed and restored)
/// and the editor runs vim.
#[gpui_kit::test]
fn an_engine_change_reopens_on_the_new_engine(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    s.pf_section(cx, Section::Editor);
    s.pf_with_view(cx, |v, _, cx| v.select_backend(1, cx));
    s.pf_save(&rt, cx);
    drive(&rt, cx, |cx| s.text(cx) == "# A");
    assert_ne!(s.files_id(cx), files, "reopened");
    let vim = cx.read(|cx| {
        let editor = s.workspace.read(cx).active_state().editor.clone();
        editor.read(cx).editor.is_vim()
    });
    assert!(vim);
    assert_eq!(on_disk(&v).editor_backend, EditorBackendSetting::Vim);
    settle(&rt, cx);
}

/// A config written while Kimün had a companion server keeps its server
/// keys. The window still starts on it, a save still writes it (the file
/// parses), and the save drops the keys.
#[gpui_kit::test]
fn a_config_with_the_old_server_address_still_starts_and_saves(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let path = config(&v);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("[global]"), "{text}");
    let old = text.replacen(
        "[global]\n",
        "[global]\nkimun_server_url = \"http://localhost:7573\"\nkimun_server_token = \"t\"\n",
        1,
    );
    std::fs::write(&path, &old).unwrap();
    // The window starts on the settings read from that file.
    let mut loaded = on_disk(&v);
    loaded.theme = Theme::default().name;
    assert!(loaded.update_check());
    *v.settings.write().unwrap() = loaded;
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    s.pf_click(UPDATE_CHECK_ID, cx);
    s.pf_save(&rt, cx);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("kimun_server"), "{saved}");
    assert!(!on_disk(&v).update_check(), "the save went through");
    settle(&rt, cx);
}

/// The reopen rule itself.
#[test]
fn only_the_engine_needs_a_reopen() {
    let before = AppSettings::default();
    let mut after = before.clone();
    after.theme = "Other".into();
    after.leader_timeout_ms = 0;
    after.autosave_interval_secs = 120;
    after.default_sort_order = SortOrderSetting::Descending;
    assert!(!needs_reopen(&before, &after));
    after.editor_backend = EditorBackendSetting::Nvim;
    assert!(!needs_reopen(&before, &after), "nvim runs the plain editor");
    after.editor_backend = EditorBackendSetting::Vim;
    assert!(needs_reopen(&before, &after));
}

/// A configured nvim is shown as kept and survives a save untouched; so do
/// Nerd Fonts and mouse capture, which the desktop app does not show.
#[gpui_kit::test]
fn nvim_nerd_fonts_and_mouse_survive_a_save(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    {
        let mut settings = v.settings.write().unwrap();
        settings.editor_backend = EditorBackendSetting::Nvim;
        settings.use_nerd_fonts = !settings.use_nerd_fonts;
        let config = settings.workspace_config.get_or_insert_with(
            kimun_notes::settings::workspace_config::WorkspaceConfig::new_empty,
        );
        config.global.mouse = !config.global.mouse;
    }
    let fonts = v.settings.read().unwrap().use_nerd_fonts;
    let mouse = v.settings.read().unwrap().mouse();
    let s = with_prefs(cx, &rt, &v);
    assert_eq!(s.pf_model(cx, |m| m.backends().len()), 2, "plain and vim");
    s.pf_section(cx, Section::Editor);
    assert!(s.pf_shows(BACKEND_KEPT_ID, cx), "nvim is shown as kept");
    let next = s.pf_pick_next_theme(cx);
    s.pf_save(&rt, cx);
    for settings in [v.settings.read().unwrap().clone(), on_disk(&v)] {
        assert_eq!(settings.editor_backend, EditorBackendSetting::Nvim);
        assert_eq!(settings.use_nerd_fonts, fonts);
        assert_eq!(settings.mouse(), mouse);
        assert_eq!(settings.theme, next);
    }
    settle(&rt, cx);
}

/// Display > Reduce motion: part of the draft (dirty enables Save, choosing
/// the saved value again is clean), saved as `[gui] reduce_motion` with the
/// rest of `[gui]` kept (System removes the key), and applied to GPUI's
/// switch at once, without a restart or reopen.
#[gpui_kit::test]
fn reduce_motion_is_a_draft_setting_applied_on_save(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    // Another `[gui]` key, on disk and in memory: kept by the save.
    let system = kimun_notes::settings::gui::WindowDecorations::System;
    AppSettings::update_gui_at(config(&v), |gui| gui.set_window_decorations(system)).unwrap();
    v.settings
        .write()
        .unwrap()
        .gui
        .set_window_decorations(system);
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    assert!(!cx.read(|cx| cx.reduce_motion()));
    s.pf_section(cx, Section::Display);
    assert!(s.pf_shows(REDUCE_MOTION_HELP_ID, cx));
    assert!(REDUCE_MOTION_HELP.contains("System follows"));
    assert!(s.pf_disabled(SAVE_ID, cx), "clean: Save is off");
    assert_eq!(s.pf_model(cx, |m| m.reduce_motion), ReduceMotion::System);

    s.pf_with_view(cx, |v, _, cx| v.set_reduce_motion(ReduceMotion::Reduce, cx));
    assert_eq!(s.pf_model(cx, |m| m.reduce_motion), ReduceMotion::Reduce);
    assert!(!s.pf_disabled(SAVE_ID, cx), "dirty: Save is on");
    assert!(!cx.read(|cx| cx.reduce_motion()), "not applied before Save");
    s.pf_with_view(cx, |v, _, cx| v.set_reduce_motion(ReduceMotion::System, cx));
    assert!(s.pf_disabled(SAVE_ID, cx), "chosen back: clean");

    s.pf_with_view(cx, |v, _, cx| v.set_reduce_motion(ReduceMotion::Reduce, cx));
    s.pf_save(&rt, cx);
    for settings in [v.settings.read().unwrap().clone(), on_disk(&v)] {
        assert_eq!(settings.gui.reduce_motion(), ReduceMotion::Reduce);
        assert_eq!(
            settings.gui.window_decorations(),
            system,
            "the rest of [gui] is kept"
        );
    }
    assert!(cx.read(|cx| cx.reduce_motion()), "applied at once");
    assert_eq!(s.files_id(cx), files, "no reopen");

    settle(&rt, cx);
}

/// `Allow` is saved as an explicit `false` and plays motion even where the
/// switch was on; choosing `System` removes the key again.
#[gpui_kit::test]
fn reduce_motion_allow_is_saved_and_system_removes_the_key(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    AppSettings::update_gui_at(config(&v), |gui| {
        gui.set_reduce_motion(ReduceMotion::Reduce)
    })
    .unwrap();
    v.settings
        .write()
        .unwrap()
        .gui
        .set_reduce_motion(ReduceMotion::Reduce);
    cx.update(|cx| cx.set_reduce_motion(true));
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    s.pf_with_view(cx, |v, _, cx| v.set_reduce_motion(ReduceMotion::Allow, cx));
    s.pf_save(&rt, cx);
    assert_eq!(on_disk(&v).gui.reduce_motion(), ReduceMotion::Allow);
    let text = std::fs::read_to_string(config(&v)).unwrap();
    assert!(text.contains("reduce_motion = false"), "{text}");
    assert!(!cx.read(|cx| cx.reduce_motion()), "motion plays again");
    settle(&rt, cx);

    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    s.pf_with_view(cx, |v, _, cx| v.set_reduce_motion(ReduceMotion::System, cx));
    s.pf_save(&rt, cx);
    assert_eq!(on_disk(&v).gui.reduce_motion(), ReduceMotion::System);
    let text = std::fs::read_to_string(config(&v)).unwrap();
    assert!(!text.contains("reduce_motion"), "{text}");
    settle(&rt, cx);
}

// ── Display > layout ────────────────────────────────────────────────────────

impl Started {
    /// The top edge of element `id` in the last frame.
    fn pf_top(&self, id: &'static str, cx: &mut TestAppContext) -> f32 {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            f32::from(window.find(id).bounds().origin.y)
        })
        .unwrap()
    }

    /// The accessible label and role of element `id`.
    fn pf_named(
        &self,
        id: &'static str,
        cx: &mut TestAppContext,
    ) -> (Option<String>, Option<gpui_kit::Role>) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let e = window.find(id);
            (e.label().map(str::to_string), e.role())
        })
        .unwrap()
    }
}

/// Display reads as three groups, each headed the same way, in this order:
/// Editor font (family, size, then the help both share), Window and motion
/// (reduce motion, rail position), Behavior (which-key delay, update check).
#[gpui_kit::test]
fn display_shows_its_groups_and_settings_in_order(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    let order = [
        DISPLAY_FONT_GROUP_ID,
        FONT_FAMILY_ID,
        FONT_SIZE_ID,
        FONT_HELP_ID,
        DISPLAY_MOTION_GROUP_ID,
        REDUCE_MOTION_HELP_ID,
        RAIL_HELP_ID,
        DISPLAY_BEHAVIOR_GROUP_ID,
        DELAY_ID,
        DELAY_HELP_ID,
        UPDATE_CHECK_ID,
        UPDATE_CHECK_HELP_ID,
    ];
    let tops: Vec<f32> = order.iter().map(|id| s.pf_top(id, cx)).collect();
    for (pair, ids) in tops.windows(2).zip(order.windows(2)) {
        assert!(pair[0] < pair[1], "{} above {}: {tops:?}", ids[0], ids[1]);
    }
    for (id, title) in [
        (DISPLAY_FONT_GROUP_ID, "Editor font"),
        (DISPLAY_MOTION_GROUP_ID, "Window and motion"),
        (DISPLAY_BEHAVIOR_GROUP_ID, "Behavior"),
    ] {
        assert_eq!(
            s.pf_named(id, cx),
            (Some(title.to_string()), Some(gpui_kit::Role::Heading))
        );
    }
    for (id, name) in [
        (FONT_FAMILY_ID, "Editor font family"),
        (FONT_SIZE_ID, "Editor font size"),
    ] {
        assert_eq!(
            s.pf_named(id, cx).0.as_deref(),
            Some(name),
            "the accessible name matches the visible words"
        );
    }
    // The checkbox draws its label and sets no accessible name of its own,
    // so the kit names it by that label: the same words twice.
    assert_eq!(UPDATE_CHECK_LABEL, "Check for updates on startup");
    assert_eq!(
        s.pf_named(UPDATE_CHECK_ID, cx).0.as_deref(),
        Some(UPDATE_CHECK_LABEL),
        "the accessible name is the visible label"
    );
    settle(&rt, cx);
}

/// Every Display help line has its own element, read as a label.
#[gpui_kit::test]
fn every_display_help_line_is_a_labelled_element(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    for (id, text) in [
        (FONT_HELP_ID, FONT_HELP),
        (REDUCE_MOTION_HELP_ID, REDUCE_MOTION_HELP),
        (RAIL_HELP_ID, RAIL_HELP),
        (DELAY_HELP_ID, DELAY_HELP),
        (UPDATE_CHECK_HELP_ID, UPDATE_CHECK_HELP),
    ] {
        assert_eq!(
            s.pf_named(id, cx),
            (Some(text.to_string()), Some(gpui_kit::Role::Label)),
            "{id}"
        );
    }
    settle(&rt, cx);
}

/// "Loading installed fonts..." shows only while the families are being
/// read (`Loading`): not while the probe is `Idle` (not started yet, or reset
/// after a panic), and not once the list is `Ready`.
#[gpui_kit::test]
fn the_font_loading_line_shows_only_while_loading(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    // Loading first, so opening Display starts no probe of its own.
    cx.update(|cx| cx.set_global(MonoFamilies::Loading));
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    assert_eq!(
        s.pf_named(FONT_LOADING_HELP_ID, cx),
        (
            Some(FONT_LOADING_HELP.to_string()),
            Some(gpui_kit::Role::Label)
        ),
        "shown while loading"
    );
    cx.update(|cx| cx.set_global(MonoFamilies::Idle));
    cx.run_until_parked();
    assert!(!s.pf_shows(FONT_LOADING_HELP_ID, cx), "not while idle");
    cx.update(|cx| cx.set_global(MonoFamilies::Loading));
    cx.run_until_parked();
    assert!(s.pf_shows(FONT_LOADING_HELP_ID, cx), "back while loading");
    families_ready(cx, &["Alpha Mono"]);
    cx.run_until_parked();
    assert!(!s.pf_shows(FONT_LOADING_HELP_ID, cx), "gone once ready");
    settle(&rt, cx);
}

/// The element that holds each Display setting's keyboard stop: Tab has
/// landed on the setting when the focused element is this one or inside it.
/// The rail's radios are tab stops of their own (the kit's `Radio`), one per
/// position, so the rail is a run of stops inside [`RAIL_ID`].
fn display_stop(setting: DisplaySetting) -> &'static str {
    match setting {
        DisplaySetting::FontFamily => FONT_FAMILY_ID,
        DisplaySetting::FontSize => FONT_SIZE_ID,
        DisplaySetting::ReduceMotion => REDUCE_MOTION_ID,
        DisplaySetting::RailPosition => RAIL_ID,
        DisplaySetting::WhichKeyDelay => DELAY_ID,
        DisplaySetting::UpdateCheck => UPDATE_CHECK_ID,
    }
}

/// Tab walks Display in the order it reads: from the section list, every
/// setting's stop in [`DISPLAY_GROUPS`] order. Font family, then size,
/// reduce motion, the rail radios, which-key delay, the update check.
#[gpui_kit::test]
fn tab_walks_display_in_reading_order(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    let expected: Vec<&'static str> = DISPLAY_GROUPS
        .iter()
        .flat_map(|g| g.settings.iter().map(|setting| display_stop(*setting)))
        .collect();
    // The setting whose stop has the keyboard, if any.
    let at = |s: &Started, cx: &mut TestAppContext| -> Option<&'static str> {
        cx.update_window(s.handle, |_, window, cx| {
            window.render_frame(cx);
            let focused: Vec<_> = window
                .elements()
                .into_iter()
                .filter(|e| e.focused() == Some(true))
                .collect();
            expected.iter().copied().find(|id| {
                let id = gpui_kit::ElementId::from(*id);
                focused.iter().any(|e| e.path().contains(&id))
            })
        })
        .unwrap()
    };
    let sections_focused = cx
        .update_window(s.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find(SECTIONS_ID).focused() == Some(true)
        })
        .unwrap();
    assert!(sections_focused, "the section list has the keyboard");
    // Each setting once, in the order Tab first reaches it (the rail's
    // radios are consecutive stops of one setting).
    let mut reached: Vec<&'static str> = Vec::new();
    for _ in 0..16 {
        s.pf_press("tab", cx);
        if let Some(id) = at(&s, cx)
            && reached.last() != Some(&id)
        {
            reached.push(id);
        }
        if reached.len() >= expected.len() {
            break;
        }
    }
    let missing = expected.iter().find(|id| !reached.contains(id));
    assert!(
        missing.is_none(),
        "Tab never reached {missing:?} within 16 presses; reached {reached:?}"
    );
    assert_eq!(reached, expected, "Tab follows DISPLAY_GROUPS");
    settle(&rt, cx);
}

/// Re-picking the saved family in the installed spelling ("fira code"
/// saved, "Fira Code" picked) is no change: Save stays off.
#[gpui_kit::test]
fn re_picking_the_saved_family_in_another_case_is_clean(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    saved_family(&v, "fira code");
    families_ready(cx, &["Fira Code"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    s.pf_with_view(cx, |v, _, cx| {
        v.set_editor_font_family(Some("Fira Code".into()), cx)
    });
    assert!(
        s.pf_disabled(SAVE_ID, cx),
        "a case-only difference is clean"
    );
    settle(&rt, cx);
}

// ── Display > Font ──────────────────────────────────────────────────────────

/// The theme's monospace size, rounded to whole pixels (the stepper's start).
fn theme_font_size(cx: &TestAppContext) -> u8 {
    cx.read(|cx| f32::from(cx.theme().mono_font_size).round() as u8)
}

/// The family list as the probe would leave it.
fn families_ready(cx: &mut TestAppContext, names: &[&str]) {
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    cx.update(|cx| cx.set_global(MonoFamilies::Ready(names.into())));
}

/// `family` saved as `[gui] editor_font_family`, in memory and on disk.
fn saved_family(v: &TestVault, family: &str) {
    AppSettings::update_gui_at(config(v), |gui| gui.set_editor_font_family(Some(family))).unwrap();
    v.settings
        .write()
        .unwrap()
        .gui
        .set_editor_font_family(Some(family));
}

impl Started {
    /// The family dropdown's item labels and its selected label.
    fn pf_font_choices(&self, cx: &TestAppContext) -> (Vec<String>, Option<String>) {
        let view = self.pf_view(cx);
        cx.read(|cx| view.read(cx).font_choices(cx))
    }
}

/// Stepping the size dirties the draft; Save writes `editor_font_size`.
#[gpui_kit::test]
fn stepping_the_font_size_makes_the_draft_dirty_and_save_writes_it(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    let default = theme_font_size(cx);
    s.pf_section(cx, Section::Display);
    assert!(s.pf_disabled(SAVE_ID, cx), "clean");
    s.pf_click(stepper_up_id(FONT_SIZE_ID), cx);
    assert_eq!(s.pf_model(cx, |m| m.editor_font_size), Some(default + 1));
    assert!(!s.pf_disabled(SAVE_ID, cx), "dirty: Save is on");
    s.pf_save(&rt, cx);
    for settings in [v.settings.read().unwrap().clone(), on_disk(&v)] {
        assert_eq!(settings.gui.editor_font_size(), Some(default + 1));
    }
    settle(&rt, cx);
}

/// The size stepper takes the arrow keys, as the other steppers do.
#[gpui_kit::test]
fn the_font_size_stepper_takes_the_arrows(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    families_ready(cx, &[]);
    let s = with_prefs(cx, &rt, &v);
    let default = theme_font_size(cx);
    s.pf_section(cx, Section::Display);
    s.pf_click(FONT_SIZE_ID, cx);
    s.pf_press("left", cx);
    assert_eq!(s.pf_model(cx, |m| m.editor_font_size), Some(default - 1));
    settle(&rt, cx);
}

/// A family chosen in the dropdown is the draft's, and Save writes it.
#[gpui_kit::test]
fn choosing_a_family_is_written_on_save(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    families_ready(cx, &["Alpha Mono", "X"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    // Through the dropdown's own event, as a pick in the menu sends it.
    let select = s.pf_read(cx, |v| v.font_select().clone());
    cx.update(|cx| {
        select.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some(Some("Alpha Mono".to_string()))))
        })
    });
    cx.run_until_parked();
    assert_eq!(
        s.pf_model(cx, |m| m.editor_font_family.clone()).as_deref(),
        Some("Alpha Mono")
    );
    s.pf_with_view(cx, |v, _, cx| {
        v.set_editor_font_family(Some("X".into()), cx)
    });
    assert_eq!(s.pf_font_choices(cx).1.as_deref(), Some("X"));
    s.pf_save(&rt, cx);
    for settings in [v.settings.read().unwrap().clone(), on_disk(&v)] {
        assert_eq!(settings.gui.editor_font_family().as_deref(), Some("X"));
    }
    settle(&rt, cx);
}

/// "Default (theme)" is `None`: Save removes the key.
#[gpui_kit::test]
fn choosing_default_removes_the_family_key(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    saved_family(&v, "Alpha Mono");
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    assert_eq!(s.pf_font_choices(cx).1.as_deref(), Some("Alpha Mono"));
    s.pf_with_view(cx, |v, _, cx| v.set_editor_font_family(None, cx));
    assert_eq!(s.pf_font_choices(cx).1.as_deref(), Some(FONT_DEFAULT_LABEL));
    s.pf_save(&rt, cx);
    for settings in [v.settings.read().unwrap().clone(), on_disk(&v)] {
        assert_eq!(settings.gui.editor_font_family(), None);
    }
    assert!(
        !std::fs::read_to_string(config(&v))
            .unwrap()
            .contains("editor_font_family")
    );
    settle(&rt, cx);
}

/// A saved family the system no longer has is shown, labelled, selected; a
/// save of something else keeps it.
#[gpui_kit::test]
fn a_saved_family_that_is_not_installed_is_labeled_and_kept(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    saved_family(&v, "Gone");
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    let (labels, selected) = s.pf_font_choices(cx);
    assert_eq!(
        labels,
        [FONT_DEFAULT_LABEL, "Gone (not installed)", "Alpha Mono"]
    );
    assert_eq!(selected.as_deref(), Some("Gone (not installed)"));
    assert!(s.pf_disabled(SAVE_ID, cx), "nothing changed");
    // Away and back: the entry stays, and choosing it again is clean.
    s.pf_with_view(cx, |v, _, cx| v.set_editor_font_family(None, cx));
    assert!(
        s.pf_font_choices(cx)
            .0
            .contains(&"Gone (not installed)".to_string())
    );
    s.pf_with_view(cx, |v, _, cx| {
        v.set_editor_font_family(Some("Gone".into()), cx)
    });
    assert!(s.pf_disabled(SAVE_ID, cx), "back to the saved value");
    s.pf_click(UPDATE_CHECK_ID, cx);
    s.pf_save(&rt, cx);
    for settings in [v.settings.read().unwrap().clone(), on_disk(&v)] {
        assert_eq!(settings.gui.editor_font_family().as_deref(), Some("Gone"));
    }
    settle(&rt, cx);
}

/// While the list is being read the dropdown holds the default and the
/// saved family; once it is ready, the dropdown takes the whole list.
#[gpui_kit::test]
fn the_family_list_fills_in_when_it_is_ready(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    saved_family(&v, "Fira Code");
    // The probe is under way: opening Display starts no other.
    cx.update(|cx| cx.set_global(MonoFamilies::Loading));
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    let (labels, selected) = s.pf_font_choices(cx);
    assert_eq!(labels, [FONT_DEFAULT_LABEL, "Fira Code"]);
    assert_eq!(selected.as_deref(), Some("Fira Code"), "never blank");
    families_ready(cx, &["Alpha Mono", "Fira Code"]);
    cx.run_until_parked();
    let (labels, selected) = s.pf_font_choices(cx);
    assert_eq!(labels, [FONT_DEFAULT_LABEL, "Alpha Mono", "Fira Code"]);
    assert_eq!(selected.as_deref(), Some("Fira Code"));
    settle(&rt, cx);
}

/// The saved family is read from the settings once, when the view loads,
/// not on every frame (a wrong-typed value would log a warning per frame):
/// the settings changed behind the view's back leave the dropdown as it was.
#[gpui_kit::test]
fn the_saved_family_is_read_once_not_per_frame(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    saved_family(&v, "Gone");
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    let before = s.pf_font_choices(cx);
    assert!(before.0.contains(&"Gone (not installed)".to_string()));
    s.pf_with_view(cx, |v, _, cx| {
        if let Some(opened) = v.opened_mut() {
            opened.gui.set_editor_font_family(Some("Elsewhere"));
        }
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(s.pf_font_choices(cx), before);
    settle(&rt, cx);
}

/// A save that lands reads the saved family again: the old saved family's
/// "(not installed)" entry goes, though the view entity is still alive.
#[gpui_kit::test]
fn a_save_refreshes_the_saved_family(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    saved_family(&v, "Gone");
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    let view = s.pf_view(cx);
    assert!(
        s.pf_font_choices(cx)
            .0
            .contains(&"Gone (not installed)".to_string())
    );
    s.pf_with_view(cx, |v, _, cx| {
        v.set_editor_font_family(Some("Alpha Mono".into()), cx)
    });
    s.pf_save(&rt, cx);
    let (labels, selected) = cx.read(|cx| view.read(cx).font_choices(cx));
    assert_eq!(labels, [FONT_DEFAULT_LABEL, "Alpha Mono"]);
    assert_eq!(selected.as_deref(), Some("Alpha Mono"));
    settle(&rt, cx);
}

/// A saved family matches an installed one whatever its capital letters:
/// "fira code" selects the "Fira Code" entry, with no "(not installed)"
/// entry, and the file keeps the user's spelling.
#[gpui_kit::test]
fn a_saved_family_matches_the_installed_one_ignoring_case(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    saved_family(&v, "fira code");
    families_ready(cx, &["Alpha Mono", "Fira Code"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    let (labels, selected) = s.pf_font_choices(cx);
    assert_eq!(labels, [FONT_DEFAULT_LABEL, "Alpha Mono", "Fira Code"]);
    assert_eq!(selected.as_deref(), Some("Fira Code"));
    assert!(s.pf_disabled(SAVE_ID, cx), "nothing changed");
    s.pf_click(UPDATE_CHECK_ID, cx);
    s.pf_save(&rt, cx);
    for settings in [v.settings.read().unwrap().clone(), on_disk(&v)] {
        assert_eq!(
            settings.gui.editor_font_family().as_deref(),
            Some("fira code")
        );
    }
    settle(&rt, cx);
}

/// Picking a family that already has an entry moves the selection only:
/// the entries are not rebuilt (the same `Rc`, so `set_items` was not
/// called).
#[gpui_kit::test]
fn picking_a_listed_family_does_not_rebuild_the_entries(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    families_ready(cx, &["Alpha Mono", "Beta Mono"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    let before = s.pf_read(cx, |v| v.font_items());
    for family in ["Alpha Mono", "Beta Mono"] {
        s.pf_with_view(cx, |v, _, cx| {
            v.set_editor_font_family(Some(family.into()), cx)
        });
        assert_eq!(s.pf_font_choices(cx).1.as_deref(), Some(family));
    }
    s.pf_with_view(cx, |v, _, cx| v.set_editor_font_family(None, cx));
    assert_eq!(s.pf_font_choices(cx).1.as_deref(), Some(FONT_DEFAULT_LABEL));
    let after = s.pf_read(cx, |v| v.font_items());
    assert!(std::rc::Rc::ptr_eq(&before, &after), "not rebuilt");
    // A draft with no entry yet is the one case that rebuilds.
    s.pf_with_view(cx, |v, _, cx| {
        v.set_editor_font_family(Some("Gone".into()), cx)
    });
    assert_eq!(
        s.pf_font_choices(cx).1.as_deref(),
        Some("Gone (not installed)")
    );
    settle(&rt, cx);
}

/// Opening Display starts the family probe.
#[gpui_kit::test]
fn opening_display_loads_the_family_list(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    assert!(matches!(cx.read(mono_families::state), MonoFamilies::Idle));
    s.pf_section(cx, Section::Display);
    assert!(!matches!(cx.read(mono_families::state), MonoFamilies::Idle));
    settle(&rt, cx);
}

/// Cancel and Discard: no font key is written, the editor font unchanged.
#[gpui_kit::test]
fn cancel_discards_the_font_draft(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    let before = cx.read(|cx| cx.try_global::<EditorFontSetting>().cloned());
    s.pf_section(cx, Section::Display);
    s.pf_click(stepper_up_id(FONT_SIZE_ID), cx);
    s.pf_with_view(cx, |v, _, cx| {
        v.set_editor_font_family(Some("Alpha Mono".into()), cx)
    });
    s.pf_click(CANCEL_ID, cx);
    s.pf_click(DISCARD_ID, cx);
    assert!(!s.pf_is_open(cx));
    for settings in [v.settings.read().unwrap().clone(), on_disk(&v)] {
        assert_eq!(settings.gui.editor_font_family(), None);
        assert_eq!(settings.gui.editor_font_size(), None);
    }
    assert_eq!(
        cx.read(|cx| cx.try_global::<EditorFontSetting>().cloned()),
        before
    );
    settle(&rt, cx);
}

/// Save hands the new font to the Edit surface at once.
#[gpui_kit::test]
fn saving_applies_the_font_without_a_restart(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    let default = theme_font_size(cx);
    s.pf_section(cx, Section::Display);
    s.pf_click(stepper_up_id(FONT_SIZE_ID), cx);
    s.pf_with_view(cx, |v, _, cx| {
        v.set_editor_font_family(Some("Alpha Mono".into()), cx)
    });
    s.pf_save(&rt, cx);
    let family = cx.read(editor_font::face_inputs).preferred;
    assert_eq!(family.as_deref(), Some("Alpha Mono"));
    let size = cx.read(editor_font::font_size);
    assert_eq!(size, gpui_kit::px(f32::from(default + 1)));
    settle(&rt, cx);
}

/// A save that leaves the font alone writes neither key.
#[gpui_kit::test]
fn an_untouched_save_never_adds_the_keys(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    families_ready(cx, &["Alpha Mono"]);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Display);
    s.pf_click(UPDATE_CHECK_ID, cx);
    s.pf_save(&rt, cx);
    let text = std::fs::read_to_string(config(&v)).unwrap();
    assert!(!text.contains("editor_font"), "{text}");
    let settings = v.settings.read().unwrap().clone();
    assert_eq!(settings.gui.editor_font_family(), None);
    assert_eq!(settings.gui.editor_font_size(), None);
    settle(&rt, cx);
}

/// Display > Rail position: part of the draft like Reduce motion, saved as
/// `[gui] rail` with the rest of `[gui]` kept, and applied to the open window
/// at once, without a reopen.
#[gpui_kit::test]
fn the_rail_position_is_a_draft_setting_applied_on_save(cx: &mut TestAppContext) {
    use kimun_notes::logic::layout_tree::RailPosition;
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let system = kimun_notes::settings::gui::WindowDecorations::System;
    AppSettings::update_gui_at(config(&v), |gui| gui.set_window_decorations(system)).unwrap();
    v.settings
        .write()
        .unwrap()
        .gui
        .set_window_decorations(system);
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    s.pf_section(cx, Section::Display);
    assert!(s.pf_disabled(SAVE_ID, cx), "clean: Save is off");

    s.pf_with_view(cx, |v, _, cx| v.set_rail_position(RailPosition::Top, cx));
    assert_eq!(s.pf_model(cx, |m| m.rail), RailPosition::Top);
    assert!(!s.pf_disabled(SAVE_ID, cx), "dirty: Save is on");
    assert_eq!(
        cx.read(|cx| s.workspace.read(cx).rail),
        RailPosition::Left,
        "not applied before Save"
    );
    s.pf_with_view(cx, |v, _, cx| v.set_rail_position(RailPosition::Left, cx));
    assert!(s.pf_disabled(SAVE_ID, cx), "picked back: clean");

    s.pf_with_view(cx, |v, _, cx| v.set_rail_position(RailPosition::Top, cx));
    s.pf_save(&rt, cx);
    for settings in [v.settings.read().unwrap().clone(), on_disk(&v)] {
        assert_eq!(settings.gui.rail(), RailPosition::Top);
        assert_eq!(
            settings.gui.window_decorations(),
            system,
            "the rest of [gui] is kept"
        );
    }
    assert_eq!(
        cx.read(|cx| s.workspace.read(cx).rail),
        RailPosition::Top,
        "applied at once"
    );
    assert_eq!(s.files_id(cx), files, "no reopen");
    settle(&rt, cx);
}

/// The rail moved from the palette or a preset before Preferences opened:
/// Preferences start from that position, and saving another setting leaves
/// the rail where it is (the shared settings follow every rail change).
#[gpui_kit::test]
fn a_rail_move_before_preferences_is_not_undone_by_saving_them(cx: &mut TestAppContext) {
    use kimun_notes::logic::layout_tree::RailPosition;
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = on_vault(cx, &rt, &v);
    s.pf_on_window(cx, |w, _, cx| w.set_rail(RailPosition::Top, cx));
    s.pf_route(cx);
    s.pf_loaded(&rt, cx);
    assert_eq!(s.pf_model(cx, |m| m.rail), RailPosition::Top);
    s.pf_section(cx, Section::Display);
    s.pf_with_view(cx, |v, _, cx| v.set_reduce_motion(ReduceMotion::Reduce, cx));
    s.pf_save(&rt, cx);
    assert_eq!(cx.read(|cx| s.workspace.read(cx).rail), RailPosition::Top);
    assert_eq!(on_disk(&v).gui.rail(), RailPosition::Top);
    settle(&rt, cx);
}

/// A write that fails (the config on disk no longer parses) keeps the view
/// open with the reason, and the settings as they were.
#[gpui_kit::test]
fn a_failed_write_keeps_the_view_open(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let before = v.settings.read().unwrap().clone();
    let s = with_prefs(cx, &rt, &v);
    std::fs::write(config(&v), "this is [not toml").unwrap();
    s.pf_section(cx, Section::Display);
    s.pf_click(UPDATE_CHECK_ID, cx);
    s.pf_click(SAVE_ID, cx);
    drive(&rt, cx, |cx| !s.pf_read(cx, |v| v.saving()));
    assert!(s.pf_is_open(cx), "the view stays");
    let message = s.pf_read(cx, |v| v.message().map(str::to_string)).unwrap();
    assert!(
        message.contains("Couldn't save the preferences"),
        "{message}"
    );
    assert!(s.pf_shows(MESSAGE_ID, cx));
    assert_eq!(*v.settings.read().unwrap(), before, "nothing applied");
    assert_eq!(
        std::fs::read_to_string(config(&v)).unwrap(),
        "this is [not toml",
        "the unreadable config is left alone"
    );
    assert!(!s.pf_disabled(SAVE_ID, cx), "it can be tried again");
    settle(&rt, cx);
}

/// Tab moves the keyboard from the section list to the next control.
#[gpui_kit::test]
fn tab_leaves_the_section_list(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    assert!(s.pf_focused(0, cx));
    s.pf_press("tab", cx);
    assert!(!s.pf_focused(0, cx), "Tab moved on");
    assert!(
        s.pf_focused(4, cx),
        "to the workspace list (Workspaces shows)"
    );
    s.pf_section(cx, Section::Appearance);
    s.pf_press("tab", cx);
    assert!(s.pf_focused(1, cx), "to the theme list");
    s.pf_press("down", cx);
    assert!(!s.pf_disabled(SAVE_ID, cx), "its arrows work there");
    settle(&rt, cx);
}

// ── AI provider ─────────────────────────────────────────────────────────────

impl Started {
    /// Point the AI provider section at `path` (read again from it).
    fn pf_llm_at(&self, path: &std::path::Path, cx: &mut TestAppContext) {
        let path = kimun_core::system::SystemPath::try_absolute(path).unwrap();
        self.pf_with_view(cx, |v, window, cx| v.set_llm_path(path, window, cx));
    }

    /// Give the model field the keyboard and replace its text by typing.
    fn pf_type_llm_model(&self, text: &str, cx: &mut TestAppContext) {
        let input = self.pf_read(cx, |v| v.llm_model_input().clone());
        self.pf_type_into(input, text, cx);
    }

    /// Give the key field the keyboard and replace its text by typing.
    fn pf_type_llm_key(&self, text: &str, cx: &mut TestAppContext) {
        let input = self.pf_read(cx, |v| v.llm_key_input().clone());
        self.pf_type_into(input, text, cx);
    }

    /// Give `input` of the AI provider section the keyboard and replace its
    /// text by typing.
    fn pf_type_into(
        &self,
        input: Entity<gpui_kit::component::input::InputState>,
        text: &str,
        cx: &mut TestAppContext,
    ) {
        self.pf_section(cx, Section::Llm);
        cx.update_window(self.handle, |_, window, cx| {
            input.update(cx, |i, cx| i.set_value("", window, cx));
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        })
        .unwrap();
        cx.run_until_parked();
        self.pf_typed(text, cx);
    }
}

/// The section follows Editor and shows where the key comes from. The key
/// itself is never there. The base URL field is there for openai only.
#[gpui_kit::test]
fn the_ai_provider_section_shows_where_the_key_comes_from(cx: &mut TestAppContext) {
    use super::preferences::llm::{LLM_BASE_URL_ID, LLM_KEY_ID, LLM_MODEL_ID, LLM_PROVIDER_ID};
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    std::fs::write(
        &file,
        "provider = \"anthropic\"\nmodel = \"m1\"\napi_key = \"s3cr3t\"\n",
    )
    .unwrap();
    let s = with_prefs(cx, &rt, &v);
    let ix = |sec| Section::ALL.iter().position(|x| *x == sec).unwrap();
    assert_eq!(ix(Section::Llm), ix(Section::Editor) + 1);
    s.pf_llm_at(&file, cx);
    s.pf_section(cx, Section::Llm);
    assert!(s.pf_shows(LLM_PROVIDER_ID, cx));
    assert!(s.pf_shows(LLM_MODEL_ID, cx));
    assert!(
        !s.pf_shows(LLM_BASE_URL_ID, cx),
        "anthropic has no base URL"
    );
    let (label, _) = s.pf_named(LLM_KEY_ID, cx);
    let label = label.unwrap();
    assert!(
        label.contains("key: from file") || label.contains("key: from ANTHROPIC_API_KEY"),
        "{label}"
    );
    assert!(!label.contains("s3cr3t"));
    assert!(s.pf_disabled(SAVE_ID, cx), "nothing changed yet");
    // openai shows the base URL field.
    s.pf_with_view(cx, |v, window, cx| {
        let select = v.llm_provider_select().clone();
        select.update(cx, |sel, cx| {
            sel.set_selected_value(&kimun_notes::agent::llm::Provider::OpenAi, window, cx);
            cx.emit(SelectEvent::Confirm(Some(
                kimun_notes::agent::llm::Provider::OpenAi,
            )));
        });
    });
    assert!(s.pf_shows(LLM_BASE_URL_ID, cx));
    assert!(!s.pf_disabled(SAVE_ID, cx), "a new provider can be saved");
    settle(&rt, cx);
}

/// A new model is written to `llm.toml` with the key kept, and the save
/// reopens the workspace so Ask reads the file again.
#[gpui_kit::test]
fn an_ai_provider_change_writes_llm_toml_and_reopens(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    std::fs::write(
        &file,
        "provider = \"mistral\"\nmodel = \"old\"\napi_key = \"s3cr3t\"\n",
    )
    .unwrap();
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    s.pf_llm_at(&file, cx);
    s.pf_type_llm_model("new-model", cx);
    assert!(s.pf_read(cx, |v| v.llm_draft().unwrap().dirty()));
    s.pf_save(&rt, cx);
    assert_ne!(s.files_id(cx), files, "an AI provider change reopens");
    let raw = std::fs::read_to_string(&file).unwrap();
    assert!(raw.contains("model = \"new-model\""), "{raw}");
    assert!(raw.contains("provider = \"mistral\""), "{raw}");
    assert!(raw.contains("s3cr3t"), "the key is kept: {raw}");
    drive(&rt, cx, |cx| s.text(cx) == "# A");
    settle(&rt, cx);
}

/// An unchanged AI provider counts for nothing: Esc closes at once.
#[gpui_kit::test]
fn an_untouched_ai_provider_leaves_the_draft_clean(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Llm);
    assert!(!s.pf_read(cx, |v| v.llm_draft().unwrap().dirty()));
    assert!(s.pf_disabled(SAVE_ID, cx));
    s.pf_press("escape", cx);
    assert!(!s.pf_is_open(cx));
    settle(&rt, cx);
}

/// The text in the key field.
fn key_text(s: &Started, cx: &TestAppContext) -> String {
    let input = s.pf_read(cx, |v| v.llm_key_input().clone());
    cx.read(|cx| input.read(cx).value().to_string())
}

/// Wait until the AI provider section has read the card switch.
fn until_cards_read(s: &Started, rt: &Runtime, cx: &mut TestAppContext) {
    drive(rt, cx, |cx| s.pf_read(cx, |v| v.llm_retrieval().is_some()));
}

/// The key field is a password field named "API key". What the user types
/// (or pastes) reaches the draft, but never the field's accessible name or
/// value, nor the key line. A key typed before a model does not count yet:
/// the hint asks for a model.
#[gpui_kit::test]
fn a_typed_key_never_reaches_the_accessibility_tree(cx: &mut TestAppContext) {
    use super::preferences::llm::{LLM_KEY_HINT_ID, LLM_KEY_ID, LLM_KEY_INPUT_ID};
    use kimun_notes::logic::preferences::{KEY_HINT_NEEDS_MODEL, KEY_LABEL};
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    let s = with_prefs(cx, &rt, &v);
    s.pf_llm_at(&file, cx);
    s.pf_type_llm_key("sk-typed-secret", cx);
    assert_eq!(
        key_text(&s, cx),
        "sk-typed-secret",
        "the field took the typed key"
    );
    let (label, role) = s.pf_named(LLM_KEY_INPUT_ID, cx);
    assert_eq!(label.as_deref(), Some(KEY_LABEL));
    assert_eq!(role, Some(gpui_kit::Role::PasswordInput));
    let value = cx
        .update_window(s.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find(LLM_KEY_INPUT_ID).value().map(str::to_string)
        })
        .unwrap();
    assert_eq!(value, None, "a masked field reports no value");
    let (line, _) = s.pf_named(LLM_KEY_ID, cx);
    assert!(!line.unwrap().contains("sk-typed-secret"));
    // No model yet: the key alone is not saved, and the hint says why.
    assert!(s.pf_disabled(SAVE_ID, cx));
    let (hint, _) = s.pf_named(LLM_KEY_HINT_ID, cx);
    assert_eq!(hint.as_deref(), Some(KEY_HINT_NEEDS_MODEL));
    // A paste replaces it the same way.
    s.pf_with_view(cx, |v, window, cx| {
        let input = v.llm_key_input().clone();
        input.update(cx, |i, cx| i.set_value("", window, cx));
    });
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("sk-pasted".into()));
    // The kit binds paste to the host's chord.
    let paste = if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    };
    s.pf_press(paste, cx);
    assert_eq!(key_text(&s, cx), "sk-pasted");
    let (label, _) = s.pf_named(LLM_KEY_INPUT_ID, cx);
    assert_eq!(label.as_deref(), Some(KEY_LABEL));
    settle(&rt, cx);
}

/// A first-time user types a model and a key and presses Save once: both go
/// into one write of `llm.toml`, and the save reopens the workspace.
#[gpui_kit::test]
fn a_typed_key_with_a_model_is_saved_to_llm_toml(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    s.pf_llm_at(&file, cx);
    s.pf_type_llm_model("m1", cx);
    s.pf_type_llm_key("  sk-new  ", cx);
    assert!(s.pf_read(cx, |v| v.is_dirty()));
    s.pf_save(&rt, cx);
    assert_ne!(s.files_id(cx), files, "a key change reopens");
    let raw = std::fs::read_to_string(&file).unwrap();
    assert!(raw.contains("model = \"m1\""), "{raw}");
    assert!(raw.contains("api_key = \"sk-new\""), "trimmed: {raw}");
    drive(&rt, cx, |cx| s.text(cx) == "# A");
    settle(&rt, cx);
}

/// A save whose `llm.toml` write worked clears the key field, and the
/// placeholder then says a key is saved. Here the settings write after it
/// fails, so the view stays to show it. Nothing is left to save, but the
/// workspace still owes the reopen: closing the view gives it, so Ask reads
/// the new key.
#[gpui_kit::test]
fn a_saved_key_leaves_the_field(cx: &mut TestAppContext) {
    use kimun_notes::logic::preferences::KEY_PLACEHOLDER_SAVED;
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    std::fs::write(&file, "provider = \"mistral\"\nmodel = \"m1\"\n").unwrap();
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    s.pf_llm_at(&file, cx);
    s.pf_type_llm_key("sk-new", cx);
    let good_config = std::fs::read_to_string(config(&v)).unwrap();
    std::fs::write(config(&v), "this is [not toml").unwrap();
    s.pf_click(SAVE_ID, cx);
    drive(&rt, cx, |cx| s.pf_read(cx, |v| v.message().is_some()));
    assert!(s.pf_is_open(cx), "the view stays");
    let raw = std::fs::read_to_string(&file).unwrap();
    assert!(raw.contains("api_key = \"sk-new\""), "{raw}");
    let placeholder = s.pf_read(cx, |v| v.llm_draft().unwrap().key_placeholder());
    assert_eq!(placeholder, KEY_PLACEHOLDER_SAVED);
    assert_eq!(key_text(&s, cx), "", "the field is empty");
    assert!(!s.pf_read(cx, |v| v.llm_draft().unwrap().dirty()));
    // Nothing is dirty, so Esc closes at once, and the window enters the
    // workspace again.
    std::fs::write(config(&v), good_config).unwrap();
    assert!(!s.pf_read(cx, |v| v.is_dirty()));
    s.pf_press("escape", cx);
    s.until_reopened(&rt, files, cx);
    drive(&rt, cx, |cx| s.text(cx) == "# A");
    settle(&rt, cx);
}

impl Started {
    /// Wait until Preferences are gone and the window entered the vault
    /// again (FILES is not `files` any more).
    fn until_reopened(&self, rt: &Runtime, files: EntityId, cx: &mut TestAppContext) {
        drive(rt, cx, |cx| {
            cx.read(|cx| {
                let w = self.workspace.read(cx);
                w.preferences.is_none()
                    && !w.reopen_running()
                    && !w.status.indexing
                    && w.files.as_ref().is_some_and(|f| f.entity_id() != files)
            })
        });
    }
}

/// Make the card switch's write fail: a folder sits where
/// `.kimun/retrieval.toml` goes, so core cannot read or replace it. The
/// returned path is the folder, to remove for a retry.
fn block_card_write(v: &TestVault) -> PathBuf {
    let blocker = v.workspace.as_path().join(".kimun").join("retrieval.toml");
    std::fs::create_dir_all(&blocker).unwrap();
    blocker
}

/// A Save that writes `llm.toml` and then fails on the card switch shows the
/// error, keeps the view open and writes no settings. The typed key is saved,
/// so its field is cleared. The card change stays, and a retried Save writes
/// it and reopens the workspace that the key change owes.
#[gpui_kit::test]
fn a_failed_card_write_after_the_key_keeps_the_reopen(cx: &mut TestAppContext) {
    use super::preferences::llm::LLM_CARDS_ID;
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    std::fs::write(&file, "provider = \"mistral\"\nmodel = \"m1\"\n").unwrap();
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    let config_before = std::fs::read_to_string(config(&v)).unwrap();
    // A settings change too, to see that it is not written.
    s.pf_section(cx, Section::Display);
    s.pf_click(UPDATE_CHECK_ID, cx);
    s.pf_llm_at(&file, cx);
    s.pf_type_llm_key("sk-new", cx);
    until_cards_read(&s, &rt, cx);
    s.pf_click(LLM_CARDS_ID, cx);
    let blocker = block_card_write(&v);
    s.pf_click(SAVE_ID, cx);
    drive(&rt, cx, |cx| !s.pf_read(cx, |v| v.saving()));
    assert!(s.pf_is_open(cx), "the view stays");
    let message = s.pf_read(cx, |v| v.message().map(str::to_string)).unwrap();
    assert!(
        message.contains("Couldn't save the preferences"),
        "{message}"
    );
    assert!(s.pf_shows(MESSAGE_ID, cx));
    assert_eq!(
        std::fs::read_to_string(config(&v)).unwrap(),
        config_before,
        "the settings are not written"
    );
    let raw = std::fs::read_to_string(&file).unwrap();
    assert!(raw.contains("api_key = \"sk-new\""), "{raw}");
    assert_eq!(key_text(&s, cx), "", "the saved key left the field");
    assert!(
        s.pf_read(cx, |v| v.llm_retrieval().unwrap().dirty()),
        "the card change stays"
    );
    assert_eq!(s.files_id(cx), files, "no reopen yet");
    // The retry has no `llm.toml` to write, but still reopens.
    std::fs::remove_dir(&blocker).unwrap();
    s.pf_save(&rt, cx);
    assert_ne!(s.files_id(cx), files, "the key change reopens");
    let settings = kimun_core::read_retrieval_settings_blocking(&v.workspace).unwrap();
    assert!(!settings.write_cards);
    assert_ne!(
        std::fs::read_to_string(config(&v)).unwrap(),
        config_before,
        "the settings are written now"
    );
    drive(&rt, cx, |cx| s.text(cx) == "# A");
    settle(&rt, cx);
}

/// The same failure, then Discard: the view closes and the workspace is
/// entered again, since the key was saved.
#[gpui_kit::test]
fn discard_after_a_failed_card_write_still_reopens(cx: &mut TestAppContext) {
    use super::preferences::llm::LLM_CARDS_ID;
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    std::fs::write(&file, "provider = \"mistral\"\nmodel = \"m1\"\n").unwrap();
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    s.pf_llm_at(&file, cx);
    s.pf_type_llm_key("sk-new", cx);
    until_cards_read(&s, &rt, cx);
    s.pf_click(LLM_CARDS_ID, cx);
    let _blocker = block_card_write(&v);
    s.pf_click(SAVE_ID, cx);
    drive(&rt, cx, |cx| !s.pf_read(cx, |v| v.saving()));
    assert!(s.pf_is_open(cx));
    // The card change is still a change: Esc asks first.
    s.pf_press("escape", cx);
    s.pf_click(DISCARD_ID, cx);
    s.until_reopened(&rt, files, cx);
    drive(&rt, cx, |cx| s.text(cx) == "# A");
    settle(&rt, cx);
}

/// "Remove key" shows only with a saved key. It marks the key for removal
/// (the key line says so, the button reads "Undo remove"), and Save takes
/// the key out of `llm.toml`.
#[gpui_kit::test]
fn remove_key_marks_the_key_and_save_removes_it(cx: &mut TestAppContext) {
    use super::preferences::llm::{LLM_KEY_ID, LLM_REMOVE_KEY_ID};
    use kimun_notes::logic::preferences::{
        KEY_LINE_REMOVED, REMOVE_KEY_LABEL, UNDO_REMOVE_KEY_LABEL,
    };
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    let s = with_prefs(cx, &rt, &v);
    s.pf_llm_at(&file, cx);
    s.pf_section(cx, Section::Llm);
    assert!(
        !s.pf_shows(LLM_REMOVE_KEY_ID, cx),
        "no key, nothing to remove"
    );
    std::fs::write(
        &file,
        "provider = \"mistral\"\nmodel = \"m1\"\napi_key = \"s3cr3t\"\n",
    )
    .unwrap();
    s.pf_llm_at(&file, cx);
    let (label, _) = s.pf_named(LLM_REMOVE_KEY_ID, cx);
    assert_eq!(label.as_deref(), Some(REMOVE_KEY_LABEL));
    s.pf_click(LLM_REMOVE_KEY_ID, cx);
    let (label, _) = s.pf_named(LLM_REMOVE_KEY_ID, cx);
    assert_eq!(label.as_deref(), Some(UNDO_REMOVE_KEY_LABEL));
    let (line, _) = s.pf_named(LLM_KEY_ID, cx);
    assert_eq!(line.as_deref(), Some(KEY_LINE_REMOVED));
    assert_eq!(
        key_placeholder(&s, cx),
        kimun_notes::logic::preferences::KEY_PLACEHOLDER_REMOVING,
        "the empty field matches the removal"
    );
    // Undo takes the mark back, and the draft is clean again.
    s.pf_click(LLM_REMOVE_KEY_ID, cx);
    assert!(s.pf_disabled(SAVE_ID, cx));
    s.pf_click(LLM_REMOVE_KEY_ID, cx);
    s.pf_save(&rt, cx);
    let raw = std::fs::read_to_string(&file).unwrap();
    assert!(!raw.contains("s3cr3t"), "{raw}");
    assert!(raw.contains("model = \"m1\""), "{raw}");
    drive(&rt, cx, |cx| s.text(cx) == "# A");
    settle(&rt, cx);
}

/// The card checkbox starts checked (no file). Clearing it makes the draft
/// dirty, and Save writes `write_cards = false` into the vault's
/// `.kimun/retrieval.toml` without reopening the workspace.
#[gpui_kit::test]
fn the_card_checkbox_writes_the_vaults_retrieval_toml(cx: &mut TestAppContext) {
    use super::preferences::llm::{LLM_CARDS_HINT_ID, LLM_CARDS_ID, LLM_CARDS_REASON_ID};
    use kimun_notes::logic::preferences::WRITE_CARDS_HINT;
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    s.pf_section(cx, Section::Llm);
    until_cards_read(&s, &rt, cx);
    assert!(s.pf_read(cx, |v| v.llm_retrieval().unwrap().write_cards()));
    assert!(!s.pf_disabled(LLM_CARDS_ID, cx));
    assert!(!s.pf_shows(LLM_CARDS_REASON_ID, cx));
    let (hint, _) = s.pf_named(LLM_CARDS_HINT_ID, cx);
    assert_eq!(hint.as_deref(), Some(WRITE_CARDS_HINT));
    assert!(s.pf_disabled(SAVE_ID, cx));
    s.pf_click(LLM_CARDS_ID, cx);
    assert!(!s.pf_read(cx, |v| v.llm_retrieval().unwrap().write_cards()));
    assert!(s.pf_read(cx, |v| v.is_dirty()));
    s.pf_save(&rt, cx);
    let settings = kimun_core::read_retrieval_settings_blocking(&v.workspace).unwrap();
    assert!(!settings.write_cards);
    assert_eq!(s.files_id(cx), files, "the switch alone does not reopen");
    settle(&rt, cx);
}

/// With no workspace open the checkbox is disabled and says why.
#[gpui_kit::test]
fn without_a_workspace_the_card_checkbox_is_disabled(cx: &mut TestAppContext) {
    use super::preferences::llm::{LLM_CARDS_ID, LLM_CARDS_REASON_ID};
    use kimun_notes::logic::preferences::WRITE_CARDS_NO_WORKSPACE;
    let rt = runtime();
    let _guard = rt.enter();
    let (s, _settings, _root, _dir) = super::preferences_workspaces_tests::no_workspace(cx);
    s.pf_press("f4", cx);
    s.pf_loaded(&rt, cx);
    s.pf_section(cx, Section::Llm);
    until_cards_read(&s, &rt, cx);
    assert!(s.pf_disabled(LLM_CARDS_ID, cx));
    let (reason, _) = s.pf_named(LLM_CARDS_REASON_ID, cx);
    assert_eq!(reason.as_deref(), Some(WRITE_CARDS_NO_WORKSPACE));
    s.pf_click(LLM_CARDS_ID, cx);
    assert!(s.pf_disabled(SAVE_ID, cx), "a click changes nothing");
    settle(&rt, cx);
}

/// When the window names another vault, the section reads that vault's
/// switch. A read that lands for the old vault is dropped.
#[gpui_kit::test]
fn the_card_switch_follows_the_vault_the_window_names(cx: &mut TestAppContext) {
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Llm);
    until_cards_read(&s, &rt, cx);
    let other = tempfile::TempDir::new().unwrap();
    let other_path = kimun_core::system::SystemPath::try_absolute(other.path()).unwrap();
    kimun_core::write_write_cards(&other_path, false).unwrap();
    {
        let mut settings = v.settings.write().unwrap();
        let wc = settings.workspace_config.as_mut().unwrap();
        wc.add_workspace("other".to_string(), other.path().to_path_buf())
            .unwrap();
        wc.global.current_workspace = "other".to_string();
    }
    // The next frame sees the new vault and reads it.
    s.pf_shows(SAVE_ID, cx);
    until_cards_read(&s, &rt, cx);
    assert!(
        !s.pf_read(cx, |v| v.llm_retrieval().unwrap().write_cards()),
        "the other vault's switch"
    );
    // A late read of the old vault changes nothing.
    let old = v.workspace.clone();
    s.pf_with_view(cx, |view, _, cx| {
        let draft = kimun_notes::logic::preferences::RetrievalDraft::load_for(Some(&old));
        view.llm_retrieval_loaded((Some(old), draft), cx);
    });
    assert!(!s.pf_read(cx, |v| v.llm_retrieval().unwrap().write_cards()));
    settle(&rt, cx);
}

/// A model, a key and a card change go out in one Save: `llm.toml` takes
/// the key, the vault takes the switch, and the key change reopens.
#[gpui_kit::test]
fn a_key_and_a_card_change_save_together(cx: &mut TestAppContext) {
    use super::preferences::llm::LLM_CARDS_ID;
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    let s = with_prefs(cx, &rt, &v);
    let files = s.files_id(cx);
    s.pf_llm_at(&file, cx);
    s.pf_type_llm_model("m1", cx);
    s.pf_type_llm_key("sk-new", cx);
    until_cards_read(&s, &rt, cx);
    s.pf_click(LLM_CARDS_ID, cx);
    s.pf_save(&rt, cx);
    assert_ne!(s.files_id(cx), files, "the key change reopens");
    let raw = std::fs::read_to_string(&file).unwrap();
    assert!(raw.contains("api_key = \"sk-new\""), "{raw}");
    let settings = kimun_core::read_retrieval_settings_blocking(&v.workspace).unwrap();
    assert!(!settings.write_cards);
    drive(&rt, cx, |cx| s.text(cx) == "# A");
    settle(&rt, cx);
}

/// The placeholder the key field shows.
fn key_placeholder(s: &Started, cx: &TestAppContext) -> String {
    let input = s.pf_read(cx, |v| v.llm_key_input().clone());
    cx.read(|cx| input.read(cx).presentation().placeholder().to_string())
}

/// The key field itself (not only the draft) says whether a key is saved,
/// and a provider change, which drops the saved key, says to type a new one.
#[gpui_kit::test]
fn the_key_fields_placeholder_follows_the_draft(cx: &mut TestAppContext) {
    use kimun_notes::logic::preferences::{KEY_PLACEHOLDER_NEW, KEY_PLACEHOLDER_SAVED};
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    std::fs::write(
        &file,
        "provider = \"mistral\"\nmodel = \"m1\"\napi_key = \"s3cr3t\"\n",
    )
    .unwrap();
    let s = with_prefs(cx, &rt, &v);
    s.pf_llm_at(&file, cx);
    s.pf_section(cx, Section::Llm);
    assert_eq!(key_placeholder(&s, cx), KEY_PLACEHOLDER_SAVED);
    s.pf_with_view(cx, |v, window, cx| {
        let select = v.llm_provider_select().clone();
        select.update(cx, |sel, cx| {
            sel.set_selected_value(&kimun_notes::agent::llm::Provider::Gemini, window, cx);
            cx.emit(SelectEvent::Confirm(Some(
                kimun_notes::agent::llm::Provider::Gemini,
            )));
        });
    });
    // The next frame gives the field the new placeholder.
    s.pf_shows(SAVE_ID, cx);
    assert_eq!(key_placeholder(&s, cx), KEY_PLACEHOLDER_NEW);
    settle(&rt, cx);
}

/// A Save whose card draft belongs to a vault the window no longer names
/// writes the switch to neither vault. In the turn of the vault change, no
/// frame has run, so the section still holds the old vault's dirty draft:
/// the save job's own check drops it. A Save then runs (the vault moved,
/// so it reindexes first), and neither vault gets the file.
#[gpui_kit::test]
fn a_save_never_writes_the_card_switch_of_another_vault(cx: &mut TestAppContext) {
    use super::preferences::llm::LLM_CARDS_ID;
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Llm);
    until_cards_read(&s, &rt, cx);
    s.pf_click(LLM_CARDS_ID, cx);
    assert!(s.pf_read(cx, |v| v.llm_retrieval().unwrap().dirty()));
    let other = tempfile::TempDir::new().unwrap();
    let other_path = kimun_core::system::SystemPath::try_absolute(other.path()).unwrap();
    let settings = v.settings.clone();
    let other_dir = other.path().to_path_buf();
    s.pf_with_view(cx, move |view, window, cx| {
        {
            let mut settings = settings.write().unwrap();
            let wc = settings.workspace_config.as_mut().unwrap();
            wc.add_workspace("other".to_string(), other_dir).unwrap();
            wc.global.current_workspace = "other".to_string();
        }
        assert!(
            view.llm_retrieval().unwrap().dirty(),
            "the old draft is still there"
        );
        assert!(
            view.llm_cards_save_job().is_none(),
            "the save job drops another vault's draft"
        );
        view.save(window, cx);
    });
    drive(&rt, cx, |cx| {
        cx.read(|cx| {
            let w = s.workspace.read(cx);
            w.preferences.is_none() && !w.reopen_running() && !w.status.indexing
        })
    });
    assert!(
        !v.workspace
            .as_path()
            .join(".kimun")
            .join("retrieval.toml")
            .exists(),
        "the old vault's switch is not written"
    );
    assert!(
        !other_path
            .as_path()
            .join(".kimun")
            .join("retrieval.toml")
            .exists(),
        "nor the new vault's"
    );
    settle(&rt, cx);
}

/// A broken `llm.toml` shows its error, and the card checkbox below it
/// still works.
#[gpui_kit::test]
fn a_broken_llm_toml_keeps_a_working_card_checkbox(cx: &mut TestAppContext) {
    use super::preferences::llm::{LLM_CARDS_ID, LLM_ERROR_ID};
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    std::fs::write(&file, "this is [not toml").unwrap();
    let s = with_prefs(cx, &rt, &v);
    s.pf_llm_at(&file, cx);
    s.pf_section(cx, Section::Llm);
    until_cards_read(&s, &rt, cx);
    assert!(s.pf_shows(LLM_ERROR_ID, cx));
    assert!(!s.pf_disabled(LLM_CARDS_ID, cx));
    s.pf_click(LLM_CARDS_ID, cx);
    assert!(s.pf_read(cx, |v| v.llm_retrieval().unwrap().dirty()));
    assert!(!s.pf_disabled(SAVE_ID, cx), "the card change can be saved");
    settle(&rt, cx);
}

/// A broken `.kimun/retrieval.toml` disables the checkbox and shows the
/// file's error in its place.
#[gpui_kit::test]
fn a_broken_retrieval_toml_disables_the_card_checkbox(cx: &mut TestAppContext) {
    use super::preferences::llm::{LLM_CARDS_ID, LLM_CARDS_REASON_ID};
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let file = v.workspace.as_path().join(".kimun").join("retrieval.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "write_cards = 3\n").unwrap();
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Llm);
    until_cards_read(&s, &rt, cx);
    assert!(s.pf_disabled(LLM_CARDS_ID, cx));
    let (reason, _) = s.pf_named(LLM_CARDS_REASON_ID, cx);
    let reason = reason.unwrap();
    assert!(reason.contains("retrieval.toml"), "{reason}");
    s.pf_click(LLM_CARDS_ID, cx);
    assert!(s.pf_disabled(SAVE_ID, cx), "a click changes nothing");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "write_cards = 3\n");
    settle(&rt, cx);
}

/// With the provider's environment variable set, a line says it overrides
/// the saved key. Without it, the line is gone and the key comes from the
/// file.
#[gpui_kit::test]
fn the_override_line_shows_when_the_env_var_is_set(cx: &mut TestAppContext) {
    use super::preferences::llm::{LLM_KEY_ID, LLM_OVERRIDE_ID};
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("llm.toml");
    std::fs::write(
        &file,
        "provider = \"mistral\"\nmodel = \"m1\"\napi_key = \"s3cr3t\"\n",
    )
    .unwrap();
    let s = with_prefs(cx, &rt, &v);
    s.pf_llm_at(&file, cx);
    s.pf_with_view(cx, |v, _, _| {
        v.set_llm_env(|name| (name == "MISTRAL_API_KEY").then(|| "from-env".to_string()))
    });
    s.pf_section(cx, Section::Llm);
    let (line, _) = s.pf_named(LLM_OVERRIDE_ID, cx);
    let line = line.unwrap();
    assert!(line.contains("MISTRAL_API_KEY is set"), "{line}");
    assert!(!line.contains("from-env"));
    s.pf_with_view(cx, |v, _, _| v.set_llm_env(|_| None));
    assert!(!s.pf_shows(LLM_OVERRIDE_ID, cx));
    let (key_line, _) = s.pf_named(LLM_KEY_ID, cx);
    assert_eq!(key_line.as_deref(), Some("key: from file"));
    settle(&rt, cx);
}

/// A workspace whose folder does not exist disables the checkbox and says
/// why, so a Save never creates folders for it.
#[gpui_kit::test]
fn a_missing_workspace_folder_disables_the_card_checkbox(cx: &mut TestAppContext) {
    use super::preferences::llm::{LLM_CARDS_ID, LLM_CARDS_REASON_ID};
    use kimun_notes::logic::preferences::WRITE_CARDS_NO_FOLDER;
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Llm);
    until_cards_read(&s, &rt, cx);
    let dir = tempfile::TempDir::new().unwrap();
    let gone = dir.path().join("gone");
    {
        let mut settings = v.settings.write().unwrap();
        let wc = settings.workspace_config.as_mut().unwrap();
        wc.add_workspace("gone".to_string(), gone.clone()).unwrap();
        wc.global.current_workspace = "gone".to_string();
    }
    // The next frame sees the new vault and reads it.
    s.pf_shows(SAVE_ID, cx);
    until_cards_read(&s, &rt, cx);
    assert!(s.pf_disabled(LLM_CARDS_ID, cx));
    let (reason, _) = s.pf_named(LLM_CARDS_REASON_ID, cx);
    assert_eq!(reason.as_deref(), Some(WRITE_CARDS_NO_FOLDER));
    s.pf_click(LLM_CARDS_ID, cx);
    assert!(!s.pf_read(cx, |v| v.llm_retrieval().unwrap().dirty()));
    assert!(!gone.exists(), "no folder is created");
    settle(&rt, cx);
}

/// A card change made for one vault is dropped when the window names
/// another vault before Save, and the checkbox says so. The next change of
/// the switch takes the notice away.
#[gpui_kit::test]
fn a_dropped_card_change_says_so(cx: &mut TestAppContext) {
    use super::preferences::llm::{LLM_CARDS_ID, LLM_CARDS_NOTICE_ID};
    use kimun_notes::logic::preferences::WRITE_CARDS_DROPPED;
    let rt = runtime();
    let _guard = rt.enter();
    let v = vault(&rt);
    let s = with_prefs(cx, &rt, &v);
    s.pf_section(cx, Section::Llm);
    until_cards_read(&s, &rt, cx);
    s.pf_click(LLM_CARDS_ID, cx);
    assert!(!s.pf_shows(LLM_CARDS_NOTICE_ID, cx));
    let other = tempfile::TempDir::new().unwrap();
    {
        let mut settings = v.settings.write().unwrap();
        let wc = settings.workspace_config.as_mut().unwrap();
        wc.add_workspace("other".to_string(), other.path().to_path_buf())
            .unwrap();
        wc.global.current_workspace = "other".to_string();
    }
    s.pf_shows(SAVE_ID, cx);
    until_cards_read(&s, &rt, cx);
    assert!(!s.pf_read(cx, |v| v.llm_retrieval().unwrap().dirty()));
    let (notice, _) = s.pf_named(LLM_CARDS_NOTICE_ID, cx);
    assert_eq!(notice.as_deref(), Some(WRITE_CARDS_DROPPED));
    s.pf_click(LLM_CARDS_ID, cx);
    assert!(
        !s.pf_shows(LLM_CARDS_NOTICE_ID, cx),
        "a new change clears it"
    );
    settle(&rt, cx);
}
