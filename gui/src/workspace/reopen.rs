//! The **vault change at runtime** (M8b): leave the vault the window is on
//! (or none) and enter the one the settings name now (or none), with nothing
//! of the old one left. What the TUI does by rebuilding the app on
//! `OnboardingFinished`, `PreferencesSaved` and `WorkspaceSwitched`.
//!
//! **The flow** ([`Workspace::reopen`]):
//!
//! 1. The open note is flushed, as before any other note opens. A flush that
//!    fails keeps the window on the vault it is on, every part of it still
//!    working, with an error flash. A change still being written, a note
//!    still opening or the window closing refuse the change the same way.
//!    Edits that can never be written (a read-only vault) are not kept, as a
//!    note switch does not keep them.
//! 2. The new vault is opened off the UI thread, from the settings as they
//!    are then (`try_open_vault`, then the startup's decision table, never
//!    with the command line's note: the first note is the restore).
//! 3. Everything of the old vault goes ([`Workspace::leave_vault`]), the
//!    window gets a fresh app channel, and the new vault is entered as at
//!    startup ([`Workspace::enter`]): indexed in the background, the session
//!    restored, the drawer views rebuilt over it, Ask worked out again from
//!    `llm.toml`, the window title renamed. The layout, the
//!    theme, the keymap and the focus handles stay. The tabs and groups do
//!    not: the old workspace's are written to its session file first, the
//!    region starts again from one empty group, and the new workspace's
//!    session file restores its own ([`super::session`]).
//!
//! **No stale messages.** Each vault entry gets its own app channel: the
//! listener of the old one is dropped with the messages still queued on it,
//! and every background job of the old vault holds a sender nobody reads.
//! The editor's sender moves to the new channel. The window's own tasks over
//! the old vault are dropped (cancelled) with it; the two detached ones that
//! call back into the window (today's journal, a saved search's delete)
//! check that their vault is still the window's ([`Workspace::is_vault`]).
//!
//! **The settings write** ([`Workspace::persist_settings`]): the one way the
//! window writes the shared settings (not its `[gui]` table, which the
//! layout store owns). Off the UI thread, one write at a time, each writing
//! the settings as they are when it runs (every write before it included,
//! [`write_settings`]); the `[gui]` table on disk is kept and a config that
//! does not parse is never overwritten. A failure is an error flash.

use std::sync::{Arc, Mutex};

use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, AppContext as _, Context, Entity, Window};
use kimun_core::NoteVault;
use kimun_core::workspace::{RegistryError, WorkspaceRegistry};
use kimun_notes::logic::ask_flow::AskFlow;
use kimun_notes::logic::editor_region::EditorRegion;
use kimun_notes::logic::layout_tree::GroupId;
use kimun_notes::logic::session::FlushResult;
use kimun_notes::logic::startup::{VaultOpen, try_open_vault};
use kimun_notes::logic::view_registry::Caps;
use kimun_notes::settings::{AppSettings, RegistryUpdateError, SharedSettings};
use tokio::task::JoinError;

use super::note::Closing;
use super::note_flush::FlushBlock;
use super::{LayoutStore, Workspace};
use crate::editor_view::EditorView;
use crate::remote_image::RemoteImages;
use crate::startup;
use crate::status_row::Status;

/// What a [`write_registry`] resolves to: the change's answer, or the reason
/// the write failed.
pub(super) type RegistryWrite<T> = Result<Result<T, RegistryError>, String>;

/// One settings write at a time, process-wide: each reads the settings as
/// they are when it runs and puts its change in them before the next one
/// runs ([`write_settings`]), so the last one to run writes the newest.
pub(super) static SETTINGS_WRITE: Mutex<()> = Mutex::new(());

impl Workspace {
    /// Whether a vault change is under way.
    pub(crate) fn reopen_running(&self) -> bool {
        self.reopening.is_some()
    }

    /// Whether `vault` is the one the window is on: a task started over
    /// another vault has nothing to apply here.
    pub(crate) fn is_vault(&self, vault: &Arc<NoteVault>) -> bool {
        self.vault().is_some_and(|v| Arc::ptr_eq(&v, vault))
    }

    /// Why the window cannot change vault now, if it cannot: the reason in
    /// a sentence's middle.
    fn reopen_block(&self, cx: &gpui_kit::App) -> Option<&'static str> {
        if self.closing != Closing::Open {
            return Some(FlushBlock::Closing.reason());
        }
        // Every group's note: edits that can never be written do not hold
        // the window on a vault (a read-only one would keep it there for
        // good).
        self.group_ids_active_first().into_iter().find_map(|group| {
            match self.flush_block_in(group, cx) {
                None | Some(FlushBlock::Unsaveable) => None,
                Some(block) => Some(block.reason()),
            }
        })
    }

    /// `WorkspaceSwitched(name)`, the workspace switcher: enter `name`
    /// ([`Self::reopen`]), making it the current workspace in the shared
    /// settings and persisting them, as the TUI does. Refused, with nothing
    /// changed, while the window cannot change vault; the settings change
    /// only once the open note is flushed, so a flush that fails leaves them
    /// naming the workspace the window stays on.
    pub(crate) fn switch_workspace(&mut self, name: String, cx: &mut Context<Self>) {
        if !self.reopen_running()
            && let Some(reason) = self.reopen_block(cx)
        {
            self.flash_error(format!("Couldn't switch to {name}: {reason}."), cx);
            return;
        }
        if self.settings.is_none() {
            return;
        }
        self.switch_to = Some(name);
        self.reopen(cx);
        // Refused at once (another save running): nothing changes.
        if !self.reopen_running() {
            self.switch_to = None;
        }
    }

    /// A switch asked for: its workspace becomes the current one, on disk
    /// and then in memory ([`write_registry`]). Runs once the flush is done,
    /// and the vault opens once the returned write is done. Its name comes
    /// back with it, for the log.
    fn apply_switch(
        &mut self,
    ) -> Option<(
        String,
        impl std::future::Future<Output = RegistryWrite<()>> + use<>,
    )> {
        let (Some(name), Some(settings)) = (self.switch_to.take(), self.settings.clone()) else {
            return None;
        };
        let target = name.clone();
        let write = write_switch(self.store.clone(), settings, target);
        Some((name, write))
    }

    /// Persist the shared settings ([module docs](self)): off the UI
    /// thread, a failure flashed. Must run with the tokio runtime entered.
    pub(crate) fn persist_settings(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        // The change is already in memory: the write puts it on disk.
        let write = write_settings(self.store.clone(), settings, |_| ());
        cx.spawn(async move |this, cx| {
            let Err(error) = write.await else {
                return;
            };
            tracing::warn!("could not save the settings: {error}");
            this.update(cx, |workspace, cx| {
                workspace.flash_error(format!("Couldn't save the settings: {error}"), cx)
            })
            .ok();
        })
        .detach();
    }

    /// Hand the store of remote images the allowed hosts of the settings.
    /// Called when the settings load and after each change of the list.
    pub(crate) fn sync_remote_hosts(&self, cx: &mut gpui_kit::App) {
        if let Some(settings) = &self.settings {
            sync_remote_hosts(settings, cx);
        }
    }

    /// "Always load from" `host` on a placeholder: write the host to the
    /// allowed hosts through the settings writer, then hand the store the
    /// new list, then run `load`, which loads the one image in the surface
    /// that showed the button (an editor, a facet chunk, a preview). The
    /// other embeds of the host on screen then load on their own. A failed
    /// write flashes and still loads this one image, which the reader asked
    /// for. Must run with the tokio runtime entered.
    pub(crate) fn always_load_from(
        &mut self,
        host: String,
        load: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings.clone() else {
            load(cx);
            return;
        };
        let write = write_settings(self.store.clone(), settings, move |settings| {
            settings.allow_host(&host);
        });
        cx.spawn(async move |this, cx| {
            let result = write.await;
            this.update(cx, |workspace, cx| {
                if let Err(error) = result {
                    tracing::warn!("could not save the allowed host: {error}");
                    workspace.flash_error(format!("Couldn't save the settings: {error}"), cx);
                }
                workspace.sync_remote_hosts(cx);
                load(cx);
            })
            .ok();
        })
        .detach();
    }

    /// [`Self::always_load_from`] for a placeholder in `editor` (a note
    /// editor or a facet chunk): it loads `url` there.
    pub(crate) fn always_load_in_editor(
        &mut self,
        editor: Entity<EditorView>,
        host: String,
        url: String,
        cx: &mut Context<Self>,
    ) {
        self.always_load_from(
            host,
            move |cx| editor.update(cx, |view, cx| view.load_remote(&url, cx)),
            cx,
        );
    }

    /// Leave the vault the window is on (or none) for the one the shared
    /// settings name now (or none): see the [module docs](self). A change
    /// asked for while one runs makes that one open the vault again from
    /// the settings as they are then. Must run with the tokio runtime
    /// entered.
    pub(crate) fn reopen(&mut self, cx: &mut Context<Self>) {
        if self.reopen_running() {
            self.reopen_again = true;
            return;
        }
        if let Some(reason) = self.reopen_block(cx) {
            self.flash_error(format!("Couldn't change the workspace: {reason}."), cx);
            return;
        }
        let (Some(settings), Some(handle)) = (self.settings.clone(), self.window) else {
            return;
        };
        // Every group's note is flushed (all at once); edits that can
        // never be written are said and not kept, as a note switch does.
        let mut flushes = Vec::new();
        for group in self.group_ids_active_first() {
            if self.can_save_in(group) {
                // No tick from here: the flush is the note's last write.
                match self.begin_note_flush_in(group, cx) {
                    Some(flush) => flushes.push((group, flush)),
                    None => {
                        for (begun, flush) in flushes {
                            self.give_back_flush_in(begun, flush);
                            self.restart_tick_unless_read_only_in(begun);
                        }
                        for any in self.group_ids() {
                            self.block_input_in(any, false, cx);
                        }
                        self.flash_error(
                            "Couldn't change the workspace: another save is still running.",
                            cx,
                        );
                        return;
                    }
                }
                continue;
            }
            let has_notes = self.state(group).is_some_and(|s| s.notes.is_some());
            if has_notes && self.editor_dirty_in(group, cx) {
                let text = format!("{} They were not kept.", self.unsaveable_in(group));
                self.flash_error(text, cx);
            }
            if let Some(host) = self.host_in_mut(group) {
                host.session.stop_autosave();
            }
            // Nothing typed now could be kept.
            self.block_input_in(group, true, cx);
        }
        self.reopening = Some(cx.spawn(async move |this, cx| {
            if !flushes.is_empty() {
                let flushed = super::file_ops::run_all(flushes).await;
                let go = this
                    .update(cx, |workspace, cx| workspace.reopen_flushed(flushed, cx))
                    .unwrap_or(false);
                if !go {
                    return;
                }
            }
            loop {
                let switch = this
                    .update(cx, |workspace, _| workspace.apply_switch())
                    .ok()
                    .flatten();
                if let Some((name, write)) = switch {
                    // A failure changes nothing in memory. The window keeps
                    // its own current workspace, and that vault opens again.
                    let failed = match write.await {
                        Ok(Ok(())) => None,
                        Ok(Err(e)) => Some(e.to_string()),
                        Err(e) => Some(e),
                    };
                    if let Some(e) = failed {
                        tracing::warn!("could not switch to '{name}': {e}");
                        this.update(cx, |workspace, cx| {
                            workspace.flash_error(format!("Couldn't switch to {name}: {e}"), cx)
                        })
                        .ok();
                    }
                }
                let settings = settings.clone();
                let opened = tokio::spawn(async move {
                    let name = settings
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .current_workspace_name();
                    (try_open_vault(&settings).await, name)
                })
                .await;
                let again = this
                    .update(cx, |workspace, _| {
                        std::mem::take(&mut workspace.reopen_again)
                    })
                    .unwrap_or(false);
                if again {
                    continue;
                }
                let (open, name) = match opened {
                    Ok(opened) => opened,
                    Err(e) => (VaultOpen::Failed(e.to_string()), None),
                };
                let start = startup::decide(open, name, None, None);
                cx.update_window(handle, |_, window, cx| {
                    this.update(cx, |workspace, cx| {
                        workspace.reopen_landed(start, window, cx)
                    })
                    .ok();
                })
                .ok();
                return;
            }
        }));
        cx.notify();
    }

    /// The flushes before a vault change ended: go on (true), or stay on
    /// this vault with every note, its edits and its tick, and say why.
    fn reopen_flushed(
        &mut self,
        flushed: Vec<(GroupId, Result<FlushResult, JoinError>)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let groups: Vec<GroupId> = flushed.iter().map(|(group, _)| *group).collect();
        let mut failure = None;
        for (group, result) in flushed {
            let outcome = self.apply_flush(group, result, cx);
            if failure.is_none()
                && let Some(problem) = self.flush_failure_in(group, &outcome, cx)
            {
                failure = Some((group, problem));
            }
        }
        let Some((group, failure)) = failure else {
            // Typing stays blocked until the new vault is in.
            return true;
        };
        self.reopening = None;
        self.reopen_again = false;
        self.switch_to = None;
        for flushed in groups {
            self.restart_tick_unless_read_only_in(flushed);
        }
        // Typing comes back everywhere, the groups that wrote nothing too.
        for any in self.group_ids() {
            self.block_input_in(any, false, cx);
        }
        let note = self
            .host_in(group)
            .and_then(|h| h.note.clone())
            .map_or_else(|| "the note".to_string(), |n| n.to_string());
        // A save conflict asks in the modal instead.
        if let Some(problem) = self.problem_unless_conflict(group, failure, cx) {
            self.flash_error(
                format!("Couldn't save {note}: {problem}. The workspace was not changed."),
                cx,
            );
        }
        // An open that waited for the flush goes now.
        self.file_op_ended(cx);
        false
    }

    /// The new vault is open (or the settings name none): leave the old one
    /// and enter `start` on a fresh app channel.
    fn reopen_landed(
        &mut self,
        start: startup::Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The old workspace's arrangement, under the old workspace, before
        // anything of it goes; the next starts from one empty group and
        // its own record.
        self.write_session_now(cx);
        self.leave_vault(window, cx);
        self.replace_region(EditorRegion::new(), cx);
        // The editor engine the settings name now (the setup or the
        // preferences may have changed it): a fresh, empty one of that kind.
        if let Some(settings) = self.settings.as_ref() {
            let vim = crate::uses_vim(
                settings
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .editor_backend,
            );
            for state in self.groups.values() {
                state.editor.update(cx, |view, cx| view.set_vim(vim, cx));
            }
        }
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.set_channel(tx, rx, cx);
        self.enter(start, window, cx);
        self.apply_focus(window, cx);
        cx.notify();
    }

    /// Let go of everything that belongs to the vault the window is on: the
    /// note session and the editor's text, every drawer view over the vault
    /// and the Thread, the attachment,
    /// every task under way, the modals, a pending leader sequence and the
    /// Footer's state. Kept: the layout (the views' places and the slots'
    /// sizes), the theme, the keymap, the focus handles, the window.
    pub(super) fn leave_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Preferences over the old vault: their draft goes, and the theme
        // they were previewing with it.
        if let Some(view) = self.preferences.clone() {
            let original = view.read(cx).original_theme().clone();
            self.drop_preferences();
            self.apply_theme(original, cx);
        }
        // The modals show the old vault's data; the leader would run its
        // route there.
        if super::modal::dialog_open(window, cx) {
            window.close_all_dialogs(cx);
        }
        self.reset_modal_state(cx);
        // A group's drag: its group is about to go.
        self.end_group_drag(window, cx);
        self.file_status = None;
        // `Back to Ask` is for this session's vault only.
        self.zoom_return = None;
        // The old workspace's git state is not the next one's.
        self.status.git = None;
        self.cancel_leader(cx);
        // Every group's note (already flushed): no tick, no path, an empty
        // clean buffer, no search emphasis or find bar from the old text.
        // The groups stay, empty, for the next vault.
        for group in self.group_ids() {
            self.release_note_in(group, cx);
            let Some(state) = self.state_mut(group) else {
                continue;
            };
            state.editor.update(cx, |view, cx| {
                view.editor.close_find();
                view.editor.set_search_needles(Vec::new());
                // The old vault's notes and tags are not the next one's.
                view.set_suggestions(None);
                cx.notify();
            });
            if let Some(host) = state.notes.as_mut() {
                host.session.stop_autosave();
                host.session.abort_autosave();
            }
            state.notes = None;
            state.attachment_loading = None;
            state.attachment_flushing = None;
            state.attachment_wanted = None;
            // The attachment view, with its subscription.
            state.attachment = None;
            state._attachment_events = None;
            // The facet view's reads (the view went with the note).
            state.facet_loading = None;
            state.collection_pending = None;
            state.facet_flushing = None;
            state.facet_reading = None;
            state.collection_reading.clear();
        }
        // Every task over the old vault: dropped, so none lands here.
        self.reopening = None;
        self.reopen_again = false;
        self.switch_to = None;
        self.following = None;
        self.file_task = None;
        self.note_task = None;
        self.save_task = None;
        self.search_flush = None;
        self.properties_opening = None;
        self.property_write = None;
        self.note_reload.clear();
        self.ask_agent = Default::default();
        self.ask_saving = None;
        // The views over the vault, with their subscriptions.
        self.files = None;
        self._files_events = None;
        self.links = None;
        self.outline = None;
        self.find = None;
        self.tags = None;
        self.ask = None;
        self._ask_events = None;
        self.ask_sources = None;
        self._views_events.clear();
        self.ask_flow = AskFlow::new();
        // Ask is worked out again for the next vault (the rail drops ASK
        // meanwhile).
        let cursor = self.rail_cursor_view();
        self.caps = Caps::default();
        self.place_rail_cursor(cursor);
        // What the editor Panel and the Footer said about the old vault.
        self.empty = None;
        self.note_gone = None;
        self.restore_pending = false;
        self.first_open_pending = false;
        // Nothing more is recorded for the old workspace.
        self.end_session();
        self.status = Status::default();
        self.closing = Closing::Open;
    }
}

/// A registry change ([module docs](self)) to `store`: `change` applied to
/// the registry of the config file, read again from disk, and written
/// ([`kimun_notes::settings::update_registry_at`]). Then the shared
/// `settings` take the registry as written, keeping the workspace the window
/// has open ([`AppSettings::take_written_registry`]). Off the UI thread, in the
/// write's turn ([`SETTINGS_WRITE`]), so it never runs between the read and
/// the write of [`write_settings`].
///
/// Resolves to the change's answer, or to the reason the write failed. A
/// refused change or a failed write changes nothing, on disk or in memory.
///
/// Must be called with the tokio runtime entered (the write starts at once).
pub(super) fn write_registry<T: Send + 'static>(
    store: LayoutStore,
    settings: SharedSettings,
    change: impl FnOnce(&mut WorkspaceRegistry) -> Result<T, RegistryError> + Send + 'static,
) -> impl std::future::Future<Output = RegistryWrite<T>> + 'static {
    write_registry_as(store, settings, change, false)
}

/// [`write_registry`] for a switch to `name`. The window then takes `name`
/// as its own current workspace, also when the disk pointed there already
/// ([`kimun_notes::settings::WrittenRegistry::as_switch`]).
pub(super) fn write_switch(
    store: LayoutStore,
    settings: SharedSettings,
    name: String,
) -> impl std::future::Future<Output = RegistryWrite<()>> + 'static {
    write_registry_as(store, settings, move |r| r.switch(&name), true)
}

/// [`write_registry`], with `switch` set when the change is a switch that
/// this window made.
fn write_registry_as<T: Send + 'static>(
    store: LayoutStore,
    settings: SharedSettings,
    change: impl FnOnce(&mut WorkspaceRegistry) -> Result<T, RegistryError> + Send + 'static,
    switch: bool,
) -> impl std::future::Future<Output = RegistryWrite<T>> + 'static {
    let write = crate::tasks::blocking(move || {
        let _one_at_a_time = SETTINGS_WRITE.lock().unwrap_or_else(|e| e.into_inner());
        let current = settings.read().unwrap_or_else(|e| e.into_inner()).clone();
        match store.update_registry(&current, change) {
            Ok((value, written)) => {
                let written = if switch { written.as_switch() } else { written };
                settings
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .take_written_registry(written);
                Ok(Ok(value))
            }
            Err(RegistryUpdateError::Registry(e)) => Ok(Err(e)),
            Err(RegistryUpdateError::Settings(e)) => Err(e.to_string()),
        }
    });
    async move { write.await.and_then(|result| result) }
}

/// Hand the store of remote images the allowed hosts of `settings`. The
/// workspace calls it through [`Workspace::sync_remote_hosts`]. Preferences
/// call it after a host is removed.
pub(super) fn sync_remote_hosts(settings: &SharedSettings, cx: &mut App) {
    let hosts = settings
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .remote_image_hosts
        .clone();
    cx.default_global::<RemoteImages>()
        .clone()
        .set_allowed_hosts(&hosts);
}

/// The settings write ([module docs](self)) to `store`: `change` applied to
/// the shared `settings`, on disk first, then in memory. Off the UI thread,
/// when the write's turn comes ([`SETTINGS_WRITE`]):
///
/// 1. a candidate is the shared settings as they are then, with `change`
///    applied, and it is written;
/// 2. written, `change` is applied to the shared settings themselves, still
///    in its turn, and its answer is what the write resolves to.
///
/// So every write starts from the settings with each write before it
/// already in them, landed or not yet heard of on the UI thread: a write
/// queued behind another never puts an older copy back on disk. `change`
/// runs twice (candidate, then memory) rather than the candidate replacing
/// memory, so a change the UI thread made to memory meanwhile (a switch's
/// workspace, `report_indexed`) is not undone. A failed write leaves memory
/// as it was (and the disk: an unparsable config is never replaced, the
/// `[gui]` table on disk is kept but for the keys `change` itself set,
/// such as Preferences' `reduce_motion`), so the next write does not carry
/// it.
/// Callers must not apply the change to memory themselves.
///
/// Must be called with the tokio runtime entered (the write starts at once).
pub(super) fn write_settings<R: Send + 'static>(
    store: LayoutStore,
    settings: SharedSettings,
    change: impl Fn(&mut AppSettings) -> R + Send + 'static,
) -> impl std::future::Future<Output = Result<R, String>> + 'static {
    // The write blocks: off the UI thread, and off the runtime's own
    // thread too (`blocking` starts it at once).
    let write = crate::tasks::blocking(move || {
        let _one_at_a_time = SETTINGS_WRITE.lock().unwrap_or_else(|e| e.into_inner());
        let mut candidate = settings.read().unwrap_or_else(|e| e.into_inner()).clone();
        let gui_before = candidate.gui.clone();
        change(&mut candidate);
        store.save_settings(&candidate, &gui_before)?;
        Ok(change(
            &mut settings.write().unwrap_or_else(|e| e.into_inner()),
        ))
    });
    async move { write.await.and_then(|result| result) }
}
