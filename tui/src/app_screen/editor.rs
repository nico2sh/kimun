use std::sync::Arc;

use async_trait::async_trait;
use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;
use kimun_core::toolkit::scan::LinkSpanKind;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::widgets::Paragraph;

use crate::app_screen::ask::AskCoordinator;
use crate::app_screen::editor_input::{
    Classification, CycleDir, EditorIntent, EditorOp, InputCtx, OverlayOpen, PanelFallback,
    classify,
};
use crate::app_screen::overlay_host::OverlayHost;
use crate::app_screen::panel_set::PanelSet;
use crate::app_screen::{AppScreen, ScreenKind};
use crate::ask::availability::{self, AgentState};
use crate::components::ask_thread::ThreadPanel;
use crate::components::attachment_view::AttachmentView;
use crate::components::dialogs::ActiveDialog;
use crate::components::drawer::{DrawerHost, DrawerPanels};
use crate::components::drawer_views::{LinksPanel, OutlinePanel, TagsPanel};
use crate::components::event_state::EventState;
use crate::components::events::InputEvent;
use crate::components::file_list::FileListEntry;
use crate::components::footer_bar::{FooterBar, FooterTarget};
use crate::components::note_browser::file_finder_provider::FileFinderProvider;
use crate::components::note_browser::search_provider::resolving_search_source;
use crate::components::note_browser::{BrowserScope, NoteBrowserModal};
use crate::components::overlay::{Overlay, OverlayKind};
use crate::components::panel::PanelKind;
use crate::components::query_panel::QueryPanel;
use crate::components::saved_searches_modal::SavedSearchesModal;
use crate::components::sidebar::SidebarComponent;
use crate::components::sortable::SortableList;
use crate::components::text_editor::TextEditorComponent;
use crate::keys::KeyBindings;
use crate::keys::action_shortcuts::ActionShortcuts;
use crate::keys::leader::{LeaderAction, LeaderEngine, LeaderOutcome};
use crate::logic::editor::request::EditorRequest;
use crate::logic::file_ops::{self, NewEntryKind};
use crate::logic::leader_route::{
    self, AskStep, LayoutStep, LeaderJob, LeaderRoute, RouteFacts, jobs,
};
use crate::logic::message::{
    AppMessage, AppTx, FileOp, OverlayData, SaveSource, SavedSearchFlow, ScreenEvent, SortTarget,
    UpdateFlow,
};
use crate::logic::nav::DrawerView;
use crate::logic::preferences::reindex_target;
use crate::logic::session::{
    ConflictChoice, NoteSession, OpenKind, OpenOutcome, ReloadOutcome, RemovedOutcome,
    RenameOutcome, ResolveOutcome, SaveCompleted, SaveConflict, SaveOutcome,
};
use crate::logic::sort::SortField;
use crate::logic::sort::SortState;
use crate::logic::text_action::TextAction;
use crate::logic::view_registry::Caps;
use crate::logic::wiki_settings::{self, PaletteOutcome};
use crate::settings::SharedSettings;
use crate::settings::icons::Icons;
use crate::settings::themes::Theme;

pub struct EditorScreen {
    vault: Arc<NoteVault>,
    settings: SharedSettings,
    icons: Icons,
    theme: Theme,
    /// The persistent panels (sidebar, editor, Query panel) plus their order,
    /// visibility, and focus. The host reaches a specific panel through the
    /// typed accessors (`panels.editor_mut()`, …) for panel-specific calls.
    panels: PanelSet,
    /// The open note's lifecycle: its path (`session.path()`), saving,
    /// autosave, and following renames/deletes/disk changes. Returns outcomes;
    /// this screen performs them (see `logic::session`).
    session: NoteSession,
    footer: FooterBar,
    /// Clickable title-bar targets from the last render.
    title_targets: Vec<(Rect, TitleTarget)>,
    /// Last known mouse position — where the hover highlight goes
    /// (`components::clickable`). Updated by every mouse event, motion
    /// included.
    pointer: Option<ratatui::layout::Position>,
    /// Async document/status state: backlink count, git summary, link
    /// affordance cache, pending emphasis needles (see `doc_meta.rs`).
    doc_meta: crate::logic::doc_meta::DocMeta,
    /// App-global update notice, seeded by `AppMessage::Update(UpdateFlow::Available)`. Drives
    /// the footer indicator; `None` when up to date or the check found nothing.
    update: Option<crate::update::UpdateStatus>,
    /// The Ask workspace's coordination layer: Thread↔Sources sync, capability
    /// refresh, AskData routing, and show/stash transitions (see `ask.rs`).
    ask: AskCoordinator,
    /// The leader-key sequence state machine (Ctrl-B gateway by default).
    leader: LeaderEngine,
    /// The mouse presses currently forming one gesture, so a double-click in
    /// the editor can follow a link (see `click_run`). Fed before each
    /// classification; its answer reaches the classifier as `InputCtx`.
    clicks: crate::app_screen::click_run::ClickRun,
    /// App event sender, captured on enter — render-side async kicks (the
    /// link-affordance backlink fetch) need it where no `tx` is threaded.
    app_tx: Option<AppTx>,
    /// The active overlay, if any. An open overlay intercepts input ahead of
    /// the panels; closing it restores focus to the panel that opened it.
    overlays: OverlayHost<PanelKind>,
    /// A Set up wiki job is running; a second press does nothing.
    wiki_setup_running: bool,
    /// What `llm.toml` said about the in-app agent at the last
    /// [`availability::resolve`] (the screen opening, then each route into
    /// Ask): a ready agent makes Ask available; a broken file makes it
    /// unavailable with the file's error.
    ask_agent: AgentState,
}

/// What an install says when no update is known: it installs only the version
/// the user saw.
const NO_KNOWN_UPDATE_TEXT: &str = "Update failed: no update is known. Check for updates again.";

impl EditorScreen {
    pub fn new(vault: Arc<NoteVault>, path: VaultPath, settings: SharedSettings) -> Self {
        let s = settings.read().expect("settings lock poisoned");
        let kb = s.key_bindings.clone();
        let theme = s.get_theme();
        let footer = FooterBar::new();
        let icons = s.icons();
        let sidebar = SidebarComponent::from_settings(vault.clone(), &s);
        let query_panel = QueryPanel::new(vault.clone(), kb.clone(), icons.clone());
        let tags = TagsPanel::new(vault.clone(), s.icons(), s.yank_combos());
        let links = LinksPanel::new(vault.clone(), s.icons(), s.yank_combos());
        let outline = OutlinePanel::new(s.icons(), s.yank_combos());
        let drawer = DrawerHost::new(
            vault.clone(),
            &kb,
            DrawerPanels {
                sidebar,
                query: query_panel,
                tags,
                links,
                outline,
            },
        );
        let rail_kb = kb.clone();
        let mut editor = TextEditorComponent::new(kb, &s);
        editor.set_vault(vault.clone());
        let leader_engine = LeaderEngine::with_tree(s.leader_tree());
        drop(s);
        let rail_icons = icons.clone();
        let ask = AskCoordinator::new(settings.clone(), vault.clone());
        let session = NoteSession::new(vault.clone(), settings.clone(), path);
        let panels = PanelSet::from_panels(drawer, editor, rail_icons, rail_kb, Caps::default());
        // With `llm.toml` set up, ASK is there from the start: the first
        // refresh resolves it and builds the rail once.
        let mut screen = Self {
            settings,
            icons,
            theme,
            panels,
            doc_meta: crate::logic::doc_meta::DocMeta::new(vault.clone()),
            update: None,
            ask,
            session,
            vault,
            footer,
            title_targets: Vec::new(),
            pointer: None,
            leader: leader_engine,
            clicks: Default::default(),
            app_tx: None,
            overlays: OverlayHost::new(),
            wiki_setup_running: false,
            ask_agent: AgentState::default(),
        };
        screen.refresh_ask();
        screen
    }
}

impl EditorScreen {
    /// Work out again who answers Ask from `llm.toml` as it is now, and
    /// rebuild the rail when the ASK entry comes or goes (an active view
    /// stays put when its capability drops: only the rail entry goes).
    fn refresh_ask(&mut self) {
        let was = Caps::from_agent(self.ask_agent);
        self.ask_agent = self.ask.refresh_capability(&mut self.panels);
        let now = Caps::from_agent(self.ask_agent);
        if was != now {
            let (kb, icons) = {
                let s = self.settings.read().unwrap();
                (s.key_bindings.clone(), s.icons())
            };
            self.panels.rebuild_rail(kb, icons, now);
        }
    }
}

impl EditorScreen {
    /// Pulls an image off the system clipboard, encodes it to PNG, saves it as
    /// an attachment under the vault's `/assets` directory, and inserts a
    /// markdown image link (relative to the current note) at the cursor.
    ///
    /// Returns `true` if a clipboard image was found and the paste was
    /// dispatched — even if the encode/save is still in flight. Returns
    /// `false` if the clipboard contained no image, so the caller can fall
    /// through to a regular text paste.
    fn try_paste_image(&mut self, tx: &AppTx) -> bool {
        if self.panels.editor().is_none() {
            return false;
        }
        // A probe run ahead of every Ctrl+V: no image is the ordinary
        // answer, so it says nothing.
        let Some(image) = crate::clipboard::with_app_clipboard(|clip| clip.read_image()) else {
            return false;
        };
        let paste =
            match crate::logic::image_paste::prepare(&self.vault, self.session.path(), image) {
                Ok(Some(paste)) => paste,
                Ok(None) => return false,
                Err(reason) => {
                    self.footer.flash(reason, tx);
                    return true;
                }
            };
        // The selection is NOT dropped here. Both steps of the save can fail
        // (the PNG encode and the attachment save), and a cut done now would
        // destroy the user's text with nothing to replace it.
        // `insert_at_cursor`, which runs only on success, does the replacement
        // and reconciles the vim engine out of Visual in the same breath.
        let vault = self.vault.clone();
        let note = self.session.path().clone();
        let tx2 = tx.clone();
        tokio::spawn(async move {
            match crate::logic::image_paste::save(vault, paste).await {
                // The handler flashes the outcome, only on success: the
                // failure branch already reports, and this path is async,
                // so the chord echo would otherwise be the last thing the
                // user saw.
                Ok(text) => {
                    tx2.send(AppMessage::InsertAtCursor { note, text }).ok();
                }
                Err(reason) => {
                    tx2.send(AppMessage::OverlayData(OverlayData::Error(reason)))
                        .ok();
                }
            }
        });
        true
    }

    /// Persist a saved search via core. Used by the SaveSearchConfirmed handler
    /// and unit tests.
    #[cfg(test)]
    async fn persist_saved_search(
        &self,
        name: &str,
        query: &str,
    ) -> Result<(), kimun_core::error::VaultError> {
        self.vault.save_search(name, query).await
    }

    /// Follows `target` from the open note: resolve it (`logic::follow`),
    /// then act — the OS handoff for a URL or an image, open a single match,
    /// offer to create a missing note, choose between several matches.
    async fn follow_link(&mut self, target: String, kind: LinkSpanKind, tx: &AppTx) {
        use crate::logic::follow::{FollowOutcome, resolve};
        match resolve(&self.vault, self.session.path(), &target, kind).await {
            // External URL — hand off to the OS browser/handler.
            FollowOutcome::External(url) => match open::that_detached(&url) {
                Ok(()) => self.footer.flash(format!("Opening {target}"), tx),
                Err(e) => self.footer.flash(format!("Cannot open URL: {e}"), tx),
            },
            // Image or attachment — hand off to the OS default handler.
            FollowOutcome::OpenFile(os_path) => match open::that_detached(&os_path) {
                Ok(()) => self.footer.flash(format!("Opening {target}"), tx),
                Err(e) => self.footer.flash(format!("Cannot open file: {e}"), tx),
            },
            FollowOutcome::Missing(path) => {
                self.present_overlay(Box::new(ActiveDialog::create_note(
                    path,
                    self.vault.clone(),
                    None,
                )));
            }
            FollowOutcome::Note(path) => {
                self.open_path(path, None, tx).await;
            }
            FollowOutcome::Ambiguous(results) => {
                use crate::components::note_browser::link_results_provider::LinkResultsProvider;
                let provider = LinkResultsProvider::from_results(results);
                let s = self.settings.read().unwrap();
                let modal = NoteBrowserModal::new(
                    format!("Follow: {target}"),
                    BrowserScope::Files,
                    provider,
                    self.vault.clone(),
                    &s,
                    tx.clone(),
                );
                drop(s);
                self.present_overlay(Box::new(modal));
            }
            FollowOutcome::Error(e) => {
                self.footer.flash(format!("Link error: {e}"), tx);
            }
        }
    }

    pub async fn open_path(&mut self, path: VaultPath, emphasis: Option<Vec<String>>, tx: &AppTx) {
        // A non-note path is either an attachment (show it in place of the
        // editor) or a directory (browse it).
        match self.session.open_kind(&path).await {
            OpenKind::Attachment => {
                self.open_attachment(path, tx).await;
                return;
            }
            OpenKind::Directory => {
                // Leaving for Browse saves the note first; a conflict keeps
                // it open and asks.
                if !self.try_save(tx).await {
                    return;
                }
                tx.send(AppMessage::OpenScreen(ScreenEvent::OpenBrowse(
                    self.vault.clone(),
                    path,
                )))
                .ok();
                return;
            }
            OpenKind::Note => {}
        }

        // Save current note before switching. A conflict stops the switch
        // (ADR 0091, rule 11): the note stays open and the dialog asks.
        if !self.try_save(tx).await {
            return;
        }

        // The note the editor holds, so a failed open can point back at it.
        let previous = self.session.path().clone();
        let read = self.session.begin_open(path.clone());
        // Returning to a note swaps the editor area back from any attachment or
        // the Ask workspace. `clear_attachment` and `hide_ask_if_shown` each
        // only touch their own content, so both are needed to guarantee the
        // note editor is what shows (carry-forward: open note over Ask/attach).
        self.hide_ask_if_shown();
        self.panels.clear_attachment();
        // Mark this note's row in the sidebar (clears the previous one).
        self.panels.sidebar_mut().set_open_note(Some(path.clone()));
        let read = read.run().await;
        // On success the session records the history (only once the read
        // succeeded: history is what the next launch restores), loads the
        // buffer and restarts the autosave tick.
        match self.session.finish_open(read, self.panels.editor_mut(), tx) {
            OpenOutcome::Opened(_) => {
                // Vestigial: the history lives in `HistoryFile` now (written by
                // the session). Kept so TUI behaviour is unchanged.
                let mut settings_snapshot = self.settings.read().unwrap().clone();
                tokio::spawn(async move {
                    settings_snapshot.save_to_disk().ok();
                });
                self.doc_meta.note_opened(self.session.path(), tx);
                if let Some(ed) = self.panels.editor_mut() {
                    // Arrive-from-query emphasis: apply after the load so the
                    // buffer's new revision owns the needles.
                    if let Some(needles) = emphasis {
                        ed.set_search_needles(needles);
                    }
                    ed.set_notifier(crate::logic::message::redraw_callback(tx.clone()));
                }
                tx.send(AppMessage::Redraw).ok();
                // FIND / LINKS / OUTLINE reflect the open note; keep them in
                // step. Shared with `on_note_renamed` via the helper.
                self.reflect_open_note_in_drawers(tx);
            }
            // The buffer still holds the previous note: point the session
            // back at it, so its saves keep writing it and no save of the
            // missing path (a `Gone` conflict) can come from a text that was
            // never loaded (the GUI's rule). The create dialog makes the
            // note and opens it on its own.
            OpenOutcome::NotFound(missing) => {
                self.restore_after_failed_open(previous);
                self.present_overlay(Box::new(ActiveDialog::create_note(
                    missing,
                    self.vault.clone(),
                    None,
                )));
                return;
            }
            OpenOutcome::ReadFailed { parent, .. } => {
                self.restore_after_failed_open(previous);
                tx.send(AppMessage::OpenScreen(ScreenEvent::OpenBrowse(
                    self.vault.clone(),
                    parent,
                )))
                .ok();
                return;
            }
            OpenOutcome::Superseded => return,
        }

        // Load the sidebar on first open only; refreshes happen via explicit
        // create/rename/delete/move events, not on every note open.
        let note_parent = path.get_parent_path().0;
        if self.panels.sidebar().is_empty() {
            self.navigate_sidebar(note_parent, tx);
        }
    }

    /// An open failed: the session names the note the editor still holds
    /// again, and FILES marks it.
    fn restore_after_failed_open(&mut self, previous: VaultPath) {
        let marked = (!previous.is_root_or_empty()).then(|| previous.clone());
        self.session.set_path(previous);
        self.panels.sidebar_mut().set_open_note(marked);
    }

    /// Take the editor area off the Ask workspace before it's swapped to
    /// another view (a note or an attachment). `clear_attachment` and
    /// `show_attachment` both leave Ask content alone, so this is what
    /// guarantees the new view actually shows (see
    /// `AskCoordinator::hide_if_shown` for the drawer-view rules).
    fn hide_ask_if_shown(&mut self) {
        self.ask.hide_if_shown(&mut self.panels);
    }

    /// Show the attachment at `path` in the editor area's read-only attachment
    /// view. Saves and unmounts the open note first; while an
    /// attachment is shown there is no open note, so the autosave task is
    /// aborted and the sidebar's open-note marker cleared. The next periodic
    /// autosave tick no-ops because the note editor is absent.
    async fn open_attachment(&mut self, path: VaultPath, tx: &AppTx) {
        // Persist the current note before swapping the editor area away from
        // it. A conflict keeps the note open and asks.
        if !self.try_save(tx).await {
            return;
        }
        self.session.abort_autosave();

        match self.vault.get_attachment_details(&path).await {
            Ok(details) => {
                let (icons, kb) = {
                    let s = self.settings.read().unwrap();
                    (s.icons(), s.key_bindings.clone())
                };
                let view = AttachmentView::new(details, icons, kb);
                self.session.set_path(path);
                // Take the area off Ask so the attachment actually replaces it
                // (show_attachment leaves Ask content alone).
                self.hide_ask_if_shown();
                self.panels.show_attachment(view);
                self.panels.sidebar_mut().set_open_note(None);
                tx.send(AppMessage::Redraw).ok();
            }
            Err(e) => {
                self.footer
                    .flash(format!("Cannot open attachment: {e}"), tx);
            }
        }
    }

    fn navigate_sidebar(&mut self, dir: VaultPath, tx: &AppTx) {
        // The sidebar hosts a streamed `SearchList`; (re)building its engine for
        // `dir` runs `browse_vault_stream` inside the source and emits rows as they
        // arrive (with a redraw on each).
        self.panels.sidebar_mut().navigate(dir, tx);
    }

    /// Rebuild the sidebar listing only when it is currently showing `dir` —
    /// used after entry create/rename/move ops so the change appears without
    /// yanking the user away from an unrelated directory they browsed to.
    /// Deliberately the inverse of `reveal_note_dir_in_sidebar`, which
    /// navigates when the sidebar is NOT on the target dir.
    fn refresh_sidebar_if_showing(&mut self, dir: &VaultPath, tx: &AppTx) {
        self.panels.sidebar_mut().refresh_if_showing(dir, tx);
    }

    /// A note at `path` was just saved with raw title `raw_title`; update its
    /// sidebar row in place. Keyed by the saved path, not the open note, so a
    /// just-saved-then-deselected note's row updates too.
    fn note_saved(&mut self, path: &VaultPath, raw_title: String) {
        let title = FileListEntry::display_title(raw_title);
        self.panels.sidebar_mut().update_note_row(path, &title);
    }

    /// Save now (see `NoteSession::save_now`): waits out a background
    /// autosave (≤ `SAVE_TIMEOUT`, else aborts it and writes nothing), then
    /// writes a dirty buffer and retitles its sidebar row. No editor mounted
    /// (an attachment is shown) → nothing to save. `false` when a conflict
    /// refused the save: the conflict dialog is open and the caller stops
    /// what it was about to do (ADR 0091, rule 11). A failed save flashes
    /// and gives `true`; a caller that must not lose the typing checks the
    /// buffer is clean.
    async fn try_save(&mut self, tx: &AppTx) -> bool {
        let outcome = self.session.save_now(self.panels.editor_mut()).await;
        self.apply_save_outcome(outcome, tx)
    }

    /// Show a flush's result; `false` for a conflict (see [`Self::try_save`]).
    fn apply_save_outcome(&mut self, outcome: SaveOutcome, tx: &AppTx) -> bool {
        match outcome {
            SaveOutcome::Saved(saved) => self.note_saved(&saved.path, saved.title),
            SaveOutcome::Conflict(kind) => {
                self.show_conflict(kind);
                return false;
            }
            SaveOutcome::Failed(e) => self.footer.flash(format!("Save failed: {e}"), tx),
            SaveOutcome::InFlightTimedOut => self.footer.flash(
                "Save failed: the disk did not answer in time".to_string(),
                tx,
            ),
            SaveOutcome::Clean | SaveOutcome::FlushPending => {}
        }
        true
    }

    /// Open the save-conflict dialog for the open note, unless it is open
    /// already. Another overlay is parked under it and comes back when the
    /// dialog closes.
    fn show_conflict(&mut self, kind: SaveConflict) {
        if self.overlays.active_save_conflict().is_some() {
            return;
        }
        let dialog = Box::new(ActiveDialog::save_conflict(kind, self.session.path()));
        if self.overlays.is_open() {
            self.overlays.open_over(dialog);
        } else {
            self.present_overlay(dialog);
        }
    }

    /// Fire-and-forget autosave used by the periodic timer. Completion is
    /// reported back as `AppMessage::AutosaveCompleted` (see
    /// `NoteSession::spawn_autosave`). Quiet while a conflict is open: the
    /// session declines, and the tick never reopens a dismissed dialog.
    fn spawn_autosave(&mut self, tx: &AppTx) {
        self.session.spawn_autosave(self.panels.editor(), tx);
    }

    /// The person asked for a save (the Save chord, nvim's `:w`): with a
    /// conflict open, the dialog asks again; otherwise a background save.
    fn save_requested(&mut self, tx: &AppTx) {
        if let Some(kind) = self.session.conflict() {
            self.show_conflict(kind);
            return;
        }
        self.spawn_autosave(tx);
    }

    /// Run the person's answer to the open conflict, then show what it did.
    async fn resolve_conflict(&mut self, choice: ConflictChoice, tx: &AppTx) {
        if self.overlays.active_save_conflict().is_some() {
            self.dismiss_overlay();
        }
        let Some(req) = self
            .panels
            .editor()
            .and_then(|ed| self.session.begin_resolve(choice, ed))
        else {
            return;
        };
        let done = req.run().await;
        let Some(ed) = self.panels.editor_mut() else {
            return;
        };
        let outcome = self.session.finish_resolve(done, ed, tx);
        let path = self.session.path().clone();
        match outcome {
            ResolveOutcome::Reloaded | ResolveOutcome::Overwritten => {
                self.after_resolve(&path, tx);
            }
            ResolveOutcome::KeptBoth { copy } => {
                self.after_resolve(&path, tx);
                self.refresh_sidebar_if_showing(&copy.get_parent_path().0, tx);
                self.footer.flash(format!("Your text is in {copy}"), tx);
            }
            ResolveOutcome::Discarded { parent } => self.leave_closed_note(parent, tx),
            ResolveOutcome::Failed(e) => self.footer.flash(format!("Save failed: {e}"), tx),
        }
    }

    /// The screen is going away with a conflict open: write the person's
    /// text to the conflict copy, so the exit loses nothing.
    async fn keep_both_on_exit(&mut self, tx: &AppTx) {
        let Some(req) = self
            .panels
            .editor()
            .and_then(|ed| self.session.begin_resolve(ConflictChoice::KeepBoth, ed))
        else {
            return;
        };
        let done = req.run().await;
        let Some(ed) = self.panels.editor_mut() else {
            return;
        };
        if let ResolveOutcome::Failed(e) = self.session.finish_resolve(done, ed, tx) {
            tracing::error!("the conflict copy on exit failed: {e}");
        }
    }

    /// The buffer holds what is on disk now: retitle the row, and let the
    /// footer and OUTLINE follow the text.
    fn after_resolve(&mut self, path: &VaultPath, tx: &AppTx) {
        if let Some(ed) = self.panels.editor() {
            let title = kimun_core::note::NoteDetails::get_title_from_text(ed.get_text());
            self.note_saved(path, title);
        }
        self.doc_meta.refresh_properties(path, tx);
        if self.drawer_open_on(DrawerView::Outline) {
            self.panels.sync_outline(path, tx);
        }
        tx.send(AppMessage::Redraw).ok();
    }

    /// The panel to restore focus to when the active overlay closes — the
    /// panel that was focused when the overlay opened.
    fn opener_focus(&self) -> PanelKind {
        self.panels.focused()
    }

    /// Present `overlay`, recording the currently focused panel as its opener so
    /// `dismiss_overlay` can return there on close. The single way the editor
    /// opens an overlay — the focus contract lives here, not at each call site.
    fn present_overlay(&mut self, overlay: Box<dyn Overlay>) {
        // An overlay taking input must never leave a leader sequence armed —
        // its keys would be eaten by the leader intercept.
        self.leader.cancel();
        let opener = self.opener_focus();
        self.overlays.open(overlay, opener);
    }

    /// Close the active overlay and restore focus to the panel that opened it.
    /// The close-side mirror of `present_overlay`. `OverlayHost::close` returns
    /// `None` when nothing is open, so this is a no-op then — which is also why
    /// a selection that closed the overlay itself (and chose its own focus) is
    /// not re-restored by a trailing `CloseOverlay`. With an overlay parked
    /// under the active one (the sort dialog over a browser), it restores the
    /// parked overlay instead and leaves panel focus alone.
    fn dismiss_overlay(&mut self) {
        if let Some(opener) = self.overlays.close() {
            self.panels.focus(opener);
        }
    }

    /// Close every overlay, a parked one included, and restore the opener
    /// focus. For events that invalidate whatever the stack showed (a file
    /// operation, a rename): a parked browser must not come back stale.
    fn dismiss_all_overlays(&mut self) {
        if let Some(opener) = self.overlays.close_all() {
            self.panels.focus(opener);
        }
    }

    async fn on_entry_op(&mut self, from: VaultPath, tx: &AppTx) {
        self.dismiss_all_overlays();
        // `is_like` inside the session: `from` (from a sidebar/query row) is
        // index-absolute while the open path may be relative. A plain `==`
        // would miss, leaving the stale autosave to recreate a deleted/moved
        // note. The session discards the buffer with no save: the delete or
        // move dialog flushed it before the operation ran.
        match self.session.on_removed(&from, self.panels.editor_mut()) {
            RemovedOutcome::OpenNoteRemoved { parent } => self.leave_closed_note(parent, tx),
            RemovedOutcome::NotOpen { parent } => {
                self.refresh_sidebar_if_showing(&parent, tx);
            }
        }
    }

    /// The open note is closed (removed, or discarded in the conflict
    /// dialog): browse its parent. The Ask thread lives in this screen:
    /// going to Browse would drop its turns and its Undo (an Ask delete of
    /// the open note, or an undo that removed it), so with turns the screen
    /// stays.
    fn leave_closed_note(&mut self, parent: VaultPath, tx: &AppTx) {
        if self.panels.ask().thread().turns().is_empty() {
            tx.send(AppMessage::OpenScreen(ScreenEvent::OpenBrowse(
                self.vault.clone(),
                parent,
            )))
            .ok();
        } else {
            self.close_removed_note(&parent, tx);
        }
    }

    /// The open note went away while Ask holds a conversation: stay in this
    /// screen with an empty, clean editor so the thread survives. The
    /// session names no note then, so nothing typed there is saved to the
    /// removed path.
    fn close_removed_note(&mut self, parent: &VaultPath, tx: &AppTx) {
        self.session.close_note(self.panels.editor_mut());
        self.panels.sidebar_mut().set_open_note(None);
        self.refresh_sidebar_if_showing(parent, tx);
        tx.send(AppMessage::FlashMessage(
            "The open note is gone. Ask stays open.".into(),
        ))
        .ok();
    }

    /// A note was renamed. Update its sidebar row in place; if it is the note
    /// currently open, retarget the editor to the new path and reload the body
    /// from disk so any self-link rewrites from the rename land in the buffer
    /// (the in-memory text still holds the pre-rename self-links). We
    /// deliberately do NOT `try_save` — the old path no longer exists on disk.
    /// The session aborts the in-flight autosave (it bakes in the OLD path)
    /// before retargeting.
    async fn on_note_renamed(&mut self, from: VaultPath, to: VaultPath, tx: &AppTx) {
        self.dismiss_all_overlays();
        self.panels.sidebar_mut().rename_note_row(&from, &to);
        match self
            .session
            .on_renamed(&from, &to, self.panels.editor_mut(), tx)
            .await
        {
            RenameOutcome::NotOpen => self.reload_after_link_rewrite(&from, tx).await,
            RenameOutcome::Retargeted(path) => {
                self.panels.sidebar_mut().set_open_note(Some(path.clone()));
                self.doc_meta.note_opened(&path, tx);
                self.reflect_open_note_in_drawers(tx);
            }
            RenameOutcome::ReloadFailed { parent } => {
                // Couldn't load the renamed note — the session stopped the
                // timer so a dirty buffer can't clobber the on-disk rewrite.
                // Fall back to Browse on the new parent dir.
                tx.send(AppMessage::OpenScreen(ScreenEvent::OpenBrowse(
                    self.vault.clone(),
                    parent,
                )))
                .ok();
            }
        }
    }
}

/// A clickable part of the title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TitleTarget {
    /// `≡ Commands` — opens the command palette.
    Palette,
    /// The workspace badge — opens the workspace switcher.
    Workspace,
}

impl EditorScreen {
    /// A background clip ended, possibly long after it started. With a dialog
    /// open (a second clip, a quick note, a rename), leave it alone: no open,
    /// no notice, only a footer flash that lasts long enough to read.
    async fn on_clip_finished(
        &mut self,
        text: String,
        notice: bool,
        open: Option<VaultPath>,
        tx: &AppTx,
    ) {
        if self.overlays.is_open() {
            self.footer.flash_for(text, LONG_FLASH, tx);
            return;
        }
        if let Some(path) = open {
            self.try_open_path(path, None, tx).await;
        }
        if notice {
            self.present_overlay(Box::new(ActiveDialog::info(
                "Web clip",
                "Clip finished",
                text,
            )));
        } else {
            self.footer.flash(text, tx);
        }
    }

    /// Run the title-bar or status-bar target at (col,row), if any.
    fn click_chrome(&mut self, col: u16, row: u16, tx: &AppTx) -> bool {
        if let Some(target) = self.title_target_at(col, row) {
            let open = match target {
                TitleTarget::Palette => OverlayOpen::CommandPalette,
                TitleTarget::Workspace => OverlayOpen::WorkspaceSwitcher,
            };
            self.open_overlay(open, tx);
            return true;
        }
        let Some(target) = self.footer.target_at(col, row) else {
            return false;
        };
        match target {
            FooterTarget::Props => {
                if let Some(path) = self.open_note() {
                    tx.send(AppMessage::FileOp(FileOp::ShowProperties(path)))
                        .ok();
                }
            }
            FooterTarget::Update => {
                tx.send(AppMessage::Update(UpdateFlow::ShowDialog)).ok();
            }
            FooterTarget::Backlinks => {
                self.execute_leader_action(
                    LeaderAction::LinksTab(crate::logic::nav::LinksTab::Backlinks),
                    tx,
                );
            }
            FooterTarget::Link => {
                self.follow_link_at_cursor(tx);
            }
        }
        true
    }

    /// The title-bar target under (col,row) from the last render.
    fn title_target_at(&self, col: u16, row: u16) -> Option<TitleTarget> {
        crate::components::clickable::target_at(&self.title_targets, col, row)
    }

    /// Snapshot of the screen state the input classifier reads. Built per
    /// classification — cheap field reads only.
    ///
    /// `double_click` comes from [`Self::track_click`] rather than a field read
    /// because feeding the click run mutates it; a snapshot is taken from
    /// `&self` and cannot.
    fn input_ctx(&self, double_click: bool) -> InputCtx {
        InputCtx {
            overlay: self.overlays.active_kind(),
            leader_pending: self.leader.is_pending(),
            focused: self.panels.focused(),
            drawer_view: self.panels.active_drawer_view(),
            space_leads: self.panels.editor().is_some_and(|e| e.space_leads()),
            claim: self.panels.editor().map(|e| e.claim()).unwrap_or_default(),
            double_click,
            overlay_sortable: self.overlays.active_sortable().is_some(),
            overlay_query: self.overlays.active_takes_query_syntax(),
            pointer_on_editor: false,
            note_shown: self.panels.editor().is_some(),
        }
    }

    /// [`Self::input_ctx`] for a specific event: a mouse event also records
    /// whether it landed on the editor column, which the classifier cannot
    /// hit-test for itself.
    fn input_ctx_for(&self, event: &InputEvent, double_click: bool) -> InputCtx {
        InputCtx {
            pointer_on_editor: match event {
                InputEvent::Mouse(m) => self.panels.pointer_on_editor(m.column, m.row),
                _ => false,
            },
            ..self.input_ctx(double_click)
        }
    }

    /// Feed an event to the click run and report whether it completes a
    /// double-click on the note buffer.
    ///
    /// The screen answers only what a `ClickRun` cannot answer for itself:
    /// whether the event is a mouse event at all, whether an overlay is in the
    /// way, and whether the press landed on the note buffer. Which *mouse*
    /// events end a run is `ClickRun`'s policy and lives there, where it can be
    /// tested against a real event sequence.
    ///
    /// An open overlay ends the run rather than merely failing to extend it.
    /// The classifier already gives an overlay precedence, so no follow can
    /// fire *while* one is open — but a modal is drawn over the editor column,
    /// and a `SearchList` activates a row on a click-click of its own. Without
    /// ending it here, those presses stay in the run and pair with the first
    /// press that lands after the overlay closes.
    ///
    /// `now` is passed in for the same reason [`ClickRun`] takes it rather than
    /// reading a clock: a test describes a gap instead of sleeping through one.
    /// The seam matters more here than there — this half of the rule is the part
    /// that hit-tests, and the frame around the editor was counted as buffer
    /// until it could be asserted against.
    ///
    /// [`ClickRun`]: crate::app_screen::click_run::ClickRun
    fn track_click(&mut self, event: &InputEvent, now: std::time::Instant) -> bool {
        let InputEvent::Mouse(mouse) = event else {
            self.clicks.end();
            return false;
        };
        if self.overlays.is_open() {
            self.clicks.end();
            return false;
        }
        // Only a press consults the hit-test; `observe` discards the flag for
        // every other kind. Motion is the reason to care — any-event tracking
        // delivers one per cell of travel, and this would otherwise scan the
        // column rects twice for each.
        let on_buffer = matches!(
            mouse.kind,
            ratatui::crossterm::event::MouseEventKind::Down(_)
        ) && self.panels.is_note_buffer_cell(mouse.column, mouse.row);
        self.clicks.observe(mouse, on_buffer, now)
    }

    /// Apply a classification: pre-effects first (footer chord flash, leader
    /// cancel), then the intent. The classifier decides *what* an event
    /// means; everything that mutates happens here.
    fn apply_classification(
        &mut self,
        classification: Classification,
        event: &InputEvent,
        tx: &AppTx,
    ) -> EventState {
        if let Some(chord) = classification.flash {
            self.footer.flash(chord, tx);
        }
        if classification.cancel_leader {
            self.leader.cancel();
        }
        // D6: a key that the screen acts on before the editor closes the
        // footnote peek, as every other key does (spec rule 18). The follow
        // shortcut is the one key that acts on the open peek.
        if matches!(event, InputEvent::Key(_))
            && !matches!(
                classification.intent,
                EditorIntent::Panel { .. } | EditorIntent::FollowLink
            )
            && let Some(editor) = self.panels.editor_mut()
        {
            editor.close_footnote_peek();
        }
        self.execute_intent(classification.intent, event, tx)
    }

    fn execute_intent(
        &mut self,
        intent: EditorIntent,
        event: &InputEvent,
        tx: &AppTx,
    ) -> EventState {
        match intent {
            EditorIntent::Consume => EventState::Consumed,
            EditorIntent::EditorPaste => {
                if !self.try_paste_image(tx)
                    && let InputEvent::Paste(text) = event
                    && !text.is_empty()
                    && let Some(ed) = self.panels.editor_mut()
                {
                    ed.paste_text(text, tx);
                }
                EventState::Consumed
            }
            EditorIntent::ImageProbe => {
                if self.try_paste_image(tx) {
                    EventState::Consumed
                } else {
                    // No image: the rest of the ladder decides. Reclassify
                    // the tail against fresh state — any leader cancel was
                    // already applied by the probe classification, so the
                    // tail must not re-cancel (`cancel_leader = false`).
                    // A key path (Ctrl+V): no press to pair, so no double.
                    let ctx = self.input_ctx_for(event, false);
                    let classification = {
                        let s = self.settings.read().unwrap();
                        crate::app_screen::editor_input::classify_tail(
                            event,
                            &s.key_bindings,
                            &ctx,
                            false,
                        )
                    };
                    self.apply_classification(classification, event, tx)
                }
            }
            EditorIntent::FollowLink => {
                // A Ctrl+click or Alt+click has no earlier press to have placed the
                // cursor, so place it first. A double-click already did.
                let mut placed = None;
                if let InputEvent::Mouse(m) = event
                    && crate::app_screen::click_run::is_modifier_click(m)
                {
                    placed = Some(self.execute_intent(EditorIntent::Mouse, event, tx));
                }
                // A press the footnote peek already acted on (its action
                // row, a link in its body) is spent: following at the
                // cursor now would act on the same gesture twice.
                if let InputEvent::Mouse(m) = event
                    && self
                        .panels
                        .editor_mut()
                        .is_some_and(|ed| ed.footnote_peek_took_press(m.column, m.row))
                {
                    return EventState::Consumed;
                }
                // A modifier click on a task box flips it (ADR 0087). A plain
                // click only places the cursor.
                if placed.is_some()
                    && self
                        .panels
                        .editor_mut()
                        .is_some_and(|ed| ed.toggle_task_box_at_cursor())
                {
                    return EventState::Consumed;
                }
                if self.follow_link_at_cursor(tx) {
                    EventState::Consumed
                } else if matches!(event, InputEvent::Mouse(_)) {
                    // Nothing under the cursor to follow, and this arrived as a
                    // press. Swallowing it would make the second click of a
                    // double a silent no-op anywhere but on a link, and would
                    // claim the gesture buffer-wide for a follow that did not
                    // happen. Hand it back to the panels as the press it is —
                    // the same fallback-on-runtime-outcome shape `ImageProbe`
                    // uses when the clipboard turns out to hold no image.
                    placed.unwrap_or_else(|| self.execute_intent(EditorIntent::Mouse, event, tx))
                } else {
                    EventState::Consumed
                }
            }
            EditorIntent::LeaderKey(key) => self.handle_leader_key(&key, tx),
            EditorIntent::LeaderStart => {
                self.leader.start();
                self.schedule_whichkey_reveal(tx);
                EventState::Consumed
            }
            EditorIntent::Op(op) => {
                self.run_op(op, tx);
                EventState::Consumed
            }
            EditorIntent::ToggleOverlay { kind, open } => {
                if self.overlays.active_kind() == Some(kind) {
                    self.dismiss_overlay();
                } else {
                    self.open_overlay(open, tx);
                }
                EventState::Consumed
            }
            EditorIntent::OpenOverlay(open) => {
                self.open_overlay(open, tx);
                EventState::Consumed
            }
            EditorIntent::Overlay => self.overlays.handle_input(event, tx),
            EditorIntent::Mouse => {
                // The title bar and status bar sit outside the panels; a left
                // press on one of their targets is theirs.
                if let InputEvent::Mouse(m) = event
                    && crate::components::clickable::is_left_press(m)
                    && self.click_chrome(m.column, m.row, tx)
                {
                    return EventState::Consumed;
                }
                // `PanelSet` hit-tests the panel columns: a click focuses the
                // panel under the cursor (one rule for every panel) and the
                // event is forwarded to that panel for its internal behavior.
                let state = self.panels.handle_mouse(event, tx);
                // Ask clicks (turn select, citation) move the drawer's Sources.
                self.ask.sync_sources(&mut self.panels, tx);
                // A selectionless right-click in the editor asks for the
                // note's context menu — the screen owns the path, so it
                // opens it here.
                let wants_menu = self
                    .panels
                    .editor_mut()
                    .is_some_and(|e| e.take_requests().contains(&EditorRequest::ContextMenu));
                if wants_menu {
                    tx.send(AppMessage::FileOp(FileOp::ShowMenu(
                        self.session.path().clone(),
                    )))
                    .ok();
                }
                state
            }
            EditorIntent::Panel { fallback } => {
                let state = self.panels.handle_input(event, tx);
                // Ask keys (j/k select, i/composer, submit) move the drawer's
                // Sources in step with the thread's selected turn.
                self.ask.sync_sources(&mut self.panels, tx);
                if state == EventState::NotConsumed {
                    match fallback {
                        PanelFallback::None => state,
                        PanelFallback::FocusCycle(CycleDir::Right) => {
                            self.focus_right(tx);
                            EventState::Consumed
                        }
                        PanelFallback::FocusCycle(CycleDir::Left) => {
                            self.focus_left(tx);
                            EventState::Consumed
                        }
                        PanelFallback::FocusEditor => {
                            self.focus_editor();
                            EventState::Consumed
                        }
                    }
                } else {
                    state
                }
            }
        }
    }

    /// The directory a new note or directory goes into: the one FILES shows
    /// while it is open, else the open note's directory, else the root.
    fn new_entry_base(&self) -> VaultPath {
        let browsed = self
            .drawer_open_on(DrawerView::Files)
            .then(|| self.panels.sidebar().current_dir());
        let note = self.session.path();
        file_ops::new_entry_base(browsed, (!note.is_root_or_empty()).then_some(note))
    }

    /// Open the new-note dialog on [`Self::new_entry_base`].
    fn request_new_note(&self, initial: Option<String>, tx: &AppTx) {
        tx.send(AppMessage::FileOp(FileOp::ShowNewNote {
            base: self.new_entry_base(),
            initial,
        }))
        .ok();
    }

    /// Open the note-or-directory menu on [`Self::new_entry_base`].
    fn request_new_menu(&self, tx: &AppTx) {
        tx.send(AppMessage::FileOp(FileOp::ShowNewMenu {
            base: self.new_entry_base(),
        }))
        .ok();
    }

    /// Open the clip web page dialog on [`Self::new_entry_base`].
    fn request_clip(&self, tx: &AppTx) {
        tx.send(AppMessage::FileOp(FileOp::ShowClip {
            base: self.new_entry_base(),
        }))
        .ok();
    }

    /// Open the new-directory dialog on [`Self::new_entry_base`].
    fn request_new_directory(&self, tx: &AppTx) {
        tx.send(AppMessage::FileOp(FileOp::ShowNewDirectory {
            base: self.new_entry_base(),
        }))
        .ok();
    }

    fn run_op(&mut self, op: EditorOp, tx: &AppTx) {
        match op {
            EditorOp::ToggleDrawer => self.toggle_drawer(tx),
            EditorOp::FocusLeft => self.focus_left(tx),
            EditorOp::FocusRight => self.focus_right(tx),
            EditorOp::OpenJournal => {
                tx.send(AppMessage::OpenJournal).ok();
            }
            EditorOp::NewNote => self.request_new_note(None, tx),
            EditorOp::NewEntry => self.request_new_menu(tx),
            EditorOp::NewDirectory => self.request_new_directory(tx),
            EditorOp::SaveNote => self.save_requested(tx),
            EditorOp::ShowFileOps => {
                tx.send(AppMessage::FileOp(FileOp::ShowMenu(
                    self.session.path().clone(),
                )))
                .ok();
            }
            EditorOp::ToggleQueryPanel => self.toggle_backlinks(tx),
            EditorOp::OpenFileBrowserReveal => {
                self.open_drawer_view(DrawerView::Files, tx);
                self.reveal_note_dir_in_sidebar(tx);
            }
            EditorOp::SaveCurrentQuery => {
                if let Some((query, provenance, source)) = self.save_query_source() {
                    // Opening the save dialog replaces the note browser (if
                    // any); the chained-open guard preserves the original
                    // opener focus.
                    self.present_overlay(Box::new(ActiveDialog::save_search(
                        query,
                        provenance,
                        source,
                        self.vault.clone(),
                        tx,
                    )));
                }
            }
            EditorOp::FindInBuffer => {
                if let Some(ed) = self.panels.editor_mut() {
                    ed.open_or_advance_search();
                }
            }
            EditorOp::ReplaceInBuffer => {
                if let Some(ed) = self.panels.editor_mut() {
                    ed.open_replace();
                }
            }
            EditorOp::ApplyText(text_action) => {
                if let Some(ed) = self.panels.editor_mut() {
                    ed.apply_text_action(text_action);
                }
            }
            EditorOp::OpenAsk => self.open_ask_workspace(tx),
        }
    }

    /// The one door for every overlay the screen can open: guard (no overlay
    /// over an open overlay), build the recipe, present it. Opens that need
    /// more than construction (the Ask workspace's capability gate, drawer
    /// views) are not overlays and keep their own methods.
    ///
    /// The exception is [`OverlayOpen::SortBrowser`], which only opens *over*
    /// an open sortable note browser (the Ctrl+K search browser or the Ctrl+O
    /// file finder): it parks the browser (`OverlayHost::open_over`) so
    /// closing the dialog brings it back with focus unchanged.
    fn open_overlay(&mut self, open: OverlayOpen, tx: &AppTx) {
        let stacks = open.stacks();
        if self.overlays.is_open() != stacks {
            return;
        }
        let Some(overlay) = self.build_overlay(open, tx) else {
            return;
        };
        if stacks {
            self.leader.cancel();
            self.overlays.open_over(overlay);
        } else {
            self.present_overlay(overlay);
        }
    }

    /// The list a sort for `target` reads from. `None` only for the browser
    /// target when the open overlay is not a sortable browser.
    fn sortable(&self, target: SortTarget) -> Option<&dyn SortableList> {
        match target {
            SortTarget::Sidebar => Some(self.panels.sidebar()),
            SortTarget::Query => Some(self.panels.query()),
            SortTarget::Browser => self.overlays.active_sortable(),
        }
    }

    /// The list a sort for `target` lands on. The browser target is the
    /// overlay parked under the sort dialog.
    fn sortable_mut(&mut self, target: SortTarget) -> Option<&mut dyn SortableList> {
        match target {
            SortTarget::Sidebar => Some(self.panels.sidebar_mut()),
            SortTarget::Query => Some(self.panels.query_mut()),
            SortTarget::Browser => self.overlays.parked_sortable_mut(),
        }
    }

    /// The sort dialog for `target`, opened on that list's sort state. Every
    /// target builds it the same way; property keys load only for lists that
    /// can sort by a property.
    fn sort_dialog(&self, target: SortTarget, tx: &AppTx) -> Option<Box<dyn Overlay>> {
        let list = self.sortable(target)?;
        let allows_property = list.allows_property();
        Some(Box::new(ActiveDialog::sort(
            target,
            list.sort_state(),
            list.is_unsorted(),
            allows_property,
            allows_property.then(|| self.vault.clone()),
            tx,
        )))
    }

    /// The facts a **Leader route** reads from this screen.
    fn route_facts(&self) -> RouteFacts {
        RouteFacts::new(self.session.path().clone(), self.panels.is_showing_ask())
    }

    /// The note the editor area is showing, if any — the one definition of
    /// "this note" ([`RouteFacts::open_note`]).
    fn open_note(&self) -> Option<VaultPath> {
        self.route_facts().open_note().cloned()
    }

    /// Apply a sort dialog selection to `target` — the one path every sort
    /// target goes through. A browser sort with no browser parked (stale)
    /// is dropped.
    fn apply_sort(&mut self, target: SortTarget, state: &SortState, tx: &AppTx) {
        if let Some(list) = self.sortable_mut(target) {
            list.apply_sort(state, tx);
        }
    }

    /// The sidebar's "save as default": record the already-applied sort as
    /// the in-session default for the active context and write it to the
    /// settings file. `is_current_journal()` is the single source of truth
    /// for which context this save targets.
    fn persist_sidebar_sort(&mut self, state: &SortState) {
        let is_journal = self.panels.sidebar().is_current_journal();
        self.panels
            .sidebar_mut()
            .remember_default(state.field.clone(), state.order);
        // The rule the desktop app shares (`logic::files`).
        crate::logic::files::save_sort_default(
            &mut self.settings.write().unwrap(),
            state,
            is_journal,
        );
        let mut snapshot = self.settings.read().unwrap().clone();
        tokio::spawn(async move {
            snapshot.save_to_disk().ok();
        });
    }

    /// Construction recipes for [`OverlayOpen`] — the single site answering
    /// "what overlays exist and how is each built". Reads screen state (vault,
    /// settings, open note, panel sort/order seeds) but never mutates it;
    /// presentation and the open-guard live in [`Self::open_overlay`].
    fn build_overlay(&self, open: OverlayOpen, tx: &AppTx) -> Option<Box<dyn Overlay>> {
        let s = self.settings.read().unwrap();
        let overlay: Box<dyn Overlay> = match open {
            // The note-browser modal over the full-text search provider
            // (Ctrl-K and the leader's find paths).
            OverlayOpen::SearchBrowser => {
                let provider = resolving_search_source(
                    self.vault.clone(),
                    s.current_last_paths(),
                    Some(self.session.path().clone()),
                );
                Box::new(NoteBrowserModal::new(
                    "Note Browser",
                    BrowserScope::Query,
                    provider,
                    self.vault.clone(),
                    &s,
                    tx.clone(),
                ))
            }
            // The note-browser modal over the fuzzy file finder (Ctrl-O and
            // the leader's `f f`).
            OverlayOpen::FileFinder => {
                let current_dir = self.session.path().get_parent_path().0;
                let provider = FileFinderProvider::new(self.vault.clone(), current_dir);
                Box::new(
                    NoteBrowserModal::new(
                        "Find Note",
                        BrowserScope::Files,
                        provider,
                        self.vault.clone(),
                        &s,
                        tx.clone(),
                    )
                    .with_row_sort(),
                )
            }
            // F3 and leader `f s`.
            OverlayOpen::SavedSearches => Box::new(SavedSearchesModal::new(
                self.vault.clone(),
                s.key_bindings.clone(),
                s.icons(),
                tx.clone(),
            )),
            // Ctrl+Shift+P and leader `p`.
            OverlayOpen::CommandPalette => {
                let gateway = s
                    .key_bindings
                    .first_combo_for(&ActionShortcuts::Leader)
                    .unwrap_or_else(|| "leader".to_string());
                Box::new(
                    crate::components::command_palette::CommandPaletteModal::new(
                        &s.leader_tree(),
                        &gateway,
                        s.icons(),
                        tx.clone(),
                    ),
                )
            }
            // SwitchWorkspace action and leader `v s`.
            OverlayOpen::WorkspaceSwitcher => Box::new(ActiveDialog::workspace_switcher(&s)),
            // Leader `v t` and inside CFG via `t`; the full settings screen
            // stays on the OpenSettings binding.
            OverlayOpen::ThemePicker => Box::new(ActiveDialog::theme_picker(&s)),
            OverlayOpen::Help => Box::new(ActiveDialog::help(&s.key_bindings, &s.leader_tree())),
            OverlayOpen::QueryHelp | OverlayOpen::QueryHelpOverBrowser => {
                Box::new(ActiveDialog::query_syntax())
            }
            OverlayOpen::Cheatsheet => Box::new(ActiveDialog::cheatsheet(&s)),
            OverlayOpen::SortQuery => return self.sort_dialog(SortTarget::Query, tx),
            OverlayOpen::SortSidebar => return self.sort_dialog(SortTarget::Sidebar, tx),
            OverlayOpen::SortBrowser => return self.sort_dialog(SortTarget::Browser, tx),
            OverlayOpen::QuickNote => Box::new(ActiveDialog::quick_note(self.vault.clone())),
            // Leader `f p`.
            OverlayOpen::PinnedNotes => {
                Box::new(ActiveDialog::pinned_notes(self.vault.clone(), tx))
            }
        };
        Some(overlay)
    }

    /// One owner for the self-update lifecycle's display half; the
    /// app-global half (persisting dismissals, seeding later screens) lives
    /// in the App loop (`app::handle_app_message`).
    fn handle_update(&mut self, flow: UpdateFlow, tx: &AppTx) {
        match flow {
            UpdateFlow::Available(status) => {
                self.update = Some(status);
            }
            UpdateFlow::ShowDialog => {
                if let Some(status) = self.update.clone() {
                    self.present_overlay(Box::new(ActiveDialog::update(&status)));
                }
            }
            UpdateFlow::Dismiss(_) => {
                // Persistence happens in main; here we just drop the indicator.
                self.update = None;
            }
            UpdateFlow::Applied => {
                // Installed — drop the notice so the footer/dialog stop offering
                // the version we just wrote (restart still required to run it).
                self.update = None;
            }
            UpdateFlow::Apply => {
                // The version the user saw: a release that came out since the
                // check does not change the install.
                let Some(version) = self.update.as_ref().map(|s| s.latest.clone()) else {
                    tx.send(AppMessage::FlashMessage(NO_KNOWN_UPDATE_TEXT.into()))
                        .ok();
                    return;
                };
                let tx2 = tx.clone();
                tx.send(AppMessage::FlashMessage("Downloading update…".into()))
                    .ok();
                tokio::spawn(async move {
                    let result =
                        crate::update::install(version, crate::update::Product::Terminal).await;
                    let msg = match result {
                        Ok(()) => {
                            tx2.send(AppMessage::Update(UpdateFlow::Applied)).ok();
                            "Update installed — restart kimün to apply".to_string()
                        }
                        Err(e) => format!("Update failed: {e}"),
                    };
                    tx2.send(AppMessage::FlashMessage(msg)).ok();
                });
            }
        }
    }

    /// One owner for file operations: requests present the matching dialog,
    /// confirmations keep the sidebar and the open note in step.
    async fn handle_file_op(&mut self, op: FileOp, tx: &AppTx) {
        match op {
            FileOp::ShowMenu(path) => {
                self.present_overlay(Box::new(ActiveDialog::file_ops_menu(path)));
            }
            FileOp::ShowProperties(path) => {
                // The dialog writes the file through core; flush the buffer
                // first so no unsaved edit is lost under it.
                if path.is_like(self.session.path()) {
                    if !self.try_save(tx).await {
                        return;
                    }
                    if self.panels.editor().is_some_and(|e| e.is_dirty()) {
                        self.footer
                            .flash("save failed — properties not opened".to_string(), tx);
                        return;
                    }
                }
                let key_bindings = self.settings.read().unwrap().key_bindings.clone();
                self.present_overlay(Box::new(ActiveDialog::properties(
                    path,
                    self.vault.clone(),
                    &key_bindings,
                    tx,
                )));
            }
            FileOp::ShowDelete(path) => {
                if !self.flush_before_op(&path, false, "not deleted", tx).await {
                    return;
                }
                self.present_overlay(Box::new(ActiveDialog::delete(path, self.vault.clone())));
            }
            FileOp::ShowRename(path) => {
                if !self.flush_before_op(&path, true, "not renamed", tx).await {
                    return;
                }
                self.present_overlay(Box::new(ActiveDialog::rename(path, self.vault.clone())));
            }
            FileOp::ShowMove(path) => {
                if !self.flush_before_op(&path, true, "not moved", tx).await {
                    return;
                }
                self.present_overlay(Box::new(ActiveDialog::move_to(
                    path,
                    self.vault.clone(),
                    tx,
                )));
            }
            FileOp::ShowNewNote { base, initial } => {
                self.present_overlay(Box::new(ActiveDialog::new_entry(
                    NewEntryKind::Note,
                    base,
                    initial,
                    self.vault.clone(),
                    tx,
                )));
            }
            FileOp::ShowNewMenu { base } => {
                let menu = {
                    let s = self.settings.read().unwrap();
                    ActiveDialog::new_menu(base, &s)
                };
                self.present_overlay(Box::new(menu));
            }
            FileOp::ShowNewDirectory { base } => {
                self.present_overlay(Box::new(ActiveDialog::new_entry(
                    NewEntryKind::Directory,
                    base,
                    None,
                    self.vault.clone(),
                    tx,
                )));
            }
            FileOp::ShowClip { base } => {
                self.present_overlay(Box::new(ActiveDialog::clip(base, self.vault.clone(), tx)));
            }
            FileOp::ShowCreateWithContent { path, content } => {
                // The suggested path is derived from a title (an Ask question),
                // so unlike the other create-note entry points it is not known
                // to be free — and the create behind this dialog avoids
                // conflicts by incrementing the name. Resolve that name here so
                // the dialog shows the note the user is actually confirming,
                // instead of promising `ask/foo.md` and quietly writing
                // `ask/foo_0.md`.
                let path = self.vault.free_note_path(&path).await;
                self.present_overlay(Box::new(ActiveDialog::create_note(
                    path,
                    self.vault.clone(),
                    Some(content),
                )));
            }
            FileOp::Created(path) => {
                // Pure notification: a note now exists at `path`. Opening is the
                // creator's job (via OpenPath); here we only keep the sidebar in
                // step when it is browsing the new note's directory.
                //
                // A new directory opens nothing, so FILES points it out
                // instead: it shows the parent and selects the directory.
                if !path.is_note() && self.drawer_open_on(DrawerView::Files) {
                    self.panels.sidebar_mut().reveal(&path, tx);
                } else {
                    self.refresh_sidebar_if_showing(&path.get_parent_path().0, tx);
                }
            }
            FileOp::Deleted(path) => {
                self.on_entry_op(path, tx).await;
            }
            FileOp::Renamed { from, to } => {
                // Note rename → targeted row update (and retarget the editor if
                // it is the open note). Directory rename keeps the full reload.
                if from.is_note() {
                    self.on_note_renamed(from, to, tx).await;
                } else {
                    self.on_entry_op(from.clone(), tx).await;
                    self.reload_after_link_rewrite(&from, tx).await;
                }
            }
            FileOp::Moved { from, .. } => {
                self.on_entry_op(from.clone(), tx).await;
                self.reload_after_link_rewrite(&from, tx).await;
            }
        }
    }

    /// Before a delete, rename or move of `path`: when it is the open note
    /// or a folder holding it, save the typing first, because after the
    /// operation the session drops the buffer or reloads it from disk.
    /// With `rewrites_links` (a rename or a move), save any open note: core
    /// rewrites the links in every note that links to `path`, and the open
    /// note is reloaded after it ([`Self::reload_after_link_rewrite`]).
    /// `false` (the operation must not run) when a conflict opened its
    /// dialog or the buffer is still dirty (the footer says `refused`).
    async fn flush_before_op(
        &mut self,
        path: &VaultPath,
        rewrites_links: bool,
        refused: &str,
        tx: &AppTx,
    ) -> bool {
        let open = self.session.path().is_note() && self.panels.editor().is_some();
        if !self.session.affects_open_note(path) && !(rewrites_links && open) {
            return true;
        }
        if !self.try_save(tx).await {
            return false;
        }
        if self.panels.editor().is_some_and(|e| e.is_dirty()) {
            self.footer.flash(format!("save failed — {refused}"), tx);
            return false;
        }
        true
    }

    /// After a rename or move of `from`: core rewrote the links in every
    /// note that links to it, and the open note can be one of them. It was
    /// saved before the operation ([`Self::flush_before_op`]), so it takes
    /// the disk text. Else its next save would meet the rewrite and report
    /// a false conflict. Unsaved typing is kept, as for a property write.
    /// Nothing to do when the operation moved the open note itself.
    async fn reload_after_link_rewrite(&mut self, from: &VaultPath, tx: &AppTx) {
        let path = self.session.path().clone();
        if !path.is_note() || self.session.affects_open_note(from) {
            return;
        }
        let outcome = self
            .session
            .on_reload_from_disk(&path, self.panels.editor_mut())
            .await;
        if outcome == ReloadOutcome::Failed {
            self.footer.flash(
                "reload failed — reopen the note before editing".to_string(),
                tx,
            );
        }
    }

    /// One owner for the saved-search save/select flow.
    fn handle_saved_search(&mut self, flow: SavedSearchFlow, tx: &AppTx) {
        match flow {
            SavedSearchFlow::Selected { query, name } => {
                // Deliberate non-restoring close: the selection lands in the
                // Query panel (set by apply_saved_search), not back on the
                // overlay's opener — so close the overlay without dismiss_overlay.
                self.overlays.close();
                self.apply_saved_search(query, name, tx);
            }
            SavedSearchFlow::Confirmed {
                name,
                query,
                source,
            } => {
                // Write in the background; the breadcrumb re-pin waits for
                // the success event so the UI never claims an unpersisted
                // save (see `Persisted` below).
                let vault = self.vault.clone();
                let tx = tx.clone();
                tokio::spawn(async move {
                    match vault.save_search(&name, &query).await {
                        Ok(()) => {
                            tx.send(AppMessage::SavedSearch(SavedSearchFlow::Persisted {
                                name,
                                query,
                                source,
                            }))
                            .ok();
                        }
                        Err(e) => {
                            tracing::warn!("failed to save search '{}': {}", name, e);
                            tx.send(AppMessage::SavedSearch(SavedSearchFlow::SaveFailed {
                                name,
                            }))
                            .ok();
                        }
                    }
                });
            }
            // Re-pin the panel breadcrumb to the saved identity: the edited
            // marker drops on an update, the name switches on a save-as-new.
            // Only for panel-sourced saves (a note-browser save must not
            // steal the panel's provenance, even when the query text
            // coincides), and not for the query-as-name fallback (a
            // breadcrumb that echoes the query is noise).
            SavedSearchFlow::Persisted {
                name,
                query,
                source: SaveSource::QueryPanel,
            } if name.trim() != query.trim() => {
                self.panels.query_mut().repin_saved_search(name, &query);
            }
            SavedSearchFlow::Persisted { .. } => {}
            SavedSearchFlow::SaveFailed { name } => {
                self.footer
                    .flash(format!("Failed to save search '{name}'"), tx);
            }
        }
    }

    /// The editor-owned singles: everything with exactly one arm and no
    /// family. Family events never reach this match.
    async fn handle_owned_message(&mut self, msg: AppMessage, tx: &AppTx) {
        match msg {
            AppMessage::Ask(data) => self.ask.handle_data(&mut self.panels, data, tx),
            // Stale completions (for notes we've navigated away from) fall
            // through to the catch-all and are dropped.
            AppMessage::FlashMessage(msg) => {
                self.footer.flash(msg, tx);
            }
            AppMessage::LongFlash(msg) => self.footer.flash_for(msg, LONG_FLASH, tx),
            AppMessage::ClipFinished { text, notice, open } => {
                self.on_clip_finished(text, notice, open, tx).await;
            }
            AppMessage::WikiSetupDone(result) => self.finish_wiki_setup(result, tx),
            AppMessage::OpenAttachmentExternally => self.open_attachment_externally(tx),
            AppMessage::OpenQueryHelp => {
                // Over the Ctrl+K browser it stacks on top of it; from the
                // FIND panel it opens on its own.
                let open = if self.overlays.active_takes_query_syntax() {
                    Some(OverlayOpen::QueryHelpOverBrowser)
                } else if !self.overlays.is_open() {
                    Some(OverlayOpen::QueryHelp)
                } else {
                    None
                };
                if let Some(open) = open {
                    self.open_overlay(open, tx);
                }
            }
            AppMessage::OpenSortDialog(target) => {
                // A panel's chip can only be clicked with no overlay open;
                // the browser's is on the open browser itself, and its sort
                // dialog stacks over it (the same recipe as Ctrl+R there).
                let open = match target {
                    SortTarget::Sidebar | SortTarget::Query if self.overlays.is_open() => None,
                    SortTarget::Sidebar => Some(OverlayOpen::SortSidebar),
                    SortTarget::Query => Some(OverlayOpen::SortQuery),
                    SortTarget::Browser => self
                        .overlays
                        .active_sortable()
                        .is_some()
                        .then_some(OverlayOpen::SortBrowser),
                };
                if let Some(open) = open {
                    self.open_overlay(open, tx);
                }
            }
            AppMessage::ExecuteLeaderAction(action) => {
                if self.overlays.is_open() {
                    // The palette closes itself before sending, so this is
                    // unreachable from it — but never drop an action silently.
                    tracing::warn!("ExecuteLeaderAction({action:?}) dropped: overlay open");
                } else {
                    self.execute_leader_action(action, tx);
                }
            }
            AppMessage::ApplyTheme { theme, persist } => {
                // The picker resolved the theme already — no disk re-read,
                // just adapt to the terminal and swap.
                {
                    let mut s = self.settings.write().unwrap();
                    s.set_theme(theme.name.clone());
                }
                self.theme = (*theme).adapt_to_terminal();
                if persist {
                    let mut snapshot = self.settings.read().unwrap().clone();
                    tokio::spawn(async move {
                        snapshot.save_to_disk().ok();
                    });
                }
                tx.send(AppMessage::Redraw).ok();
            }
            // Drawer panels can't emit these under an overlay, but guard
            // anyway: never mutate panels while an overlay owns input.
            AppMessage::RunTagQuery(label) if !self.overlays.is_open() => {
                // Frontmatter labels may hold spaces or a `*`: the query
                // finds only this label.
                self.open_find_with_query(kimun_core::label_query_term(&label), None, tx);
            }
            AppMessage::JumpToHeading(target) if !self.overlays.is_open() => {
                // The row may predate edits that moved, renamed or added
                // headings: bring the OUTLINE up to the buffer, then resolve
                // the row against it — one parse for both.
                self.panels.sync_outline(self.session.path(), tx);
                let row = self.panels.outline_mut().resolve(&target);
                match (self.panels.editor_mut(), row) {
                    (Some(ed), Some(row)) => ed.jump_to_row(row),
                    // An attachment or the Ask workspace took the editor's
                    // place; the sync above already emptied the list.
                    (None, _) => self.footer.flash("no note open".to_string(), tx),
                    (Some(_), None) => self.footer.flash(
                        format!("heading \"{}\" is no longer in the note", target.text),
                        tx,
                    ),
                }
                self.focus_editor();
            }
            AppMessage::OpenDrawerView(view) => {
                // ASK needs the in-app agent (the rail hides its entry
                // otherwise), but the leader path can still request it. Read
                // `llm.toml` again first, so a file set up since the screen
                // opened takes effect, then gate every route the same way.
                let unavailable = match view {
                    DrawerView::Ask => {
                        self.refresh_ask();
                        availability::ask_unavailable_message(self.ask_agent)
                    }
                    _ => None,
                };
                if let Some(msg) = unavailable {
                    tx.send(AppMessage::FlashMessage(msg.into())).ok();
                }
                // Selecting the already-active view toggles the drawer closed
                // (clicking the active rail item toggles it).
                else if self.panels.is_visible(PanelKind::Drawer)
                    && self.panels.active_drawer_view() == view
                {
                    self.panels.hide(PanelKind::Drawer);
                } else {
                    self.open_drawer_view(view, tx);
                }
            }
            AppMessage::CloseOverlay => {
                // Dismiss-to-opener. Guarded by is_open() on purpose: a
                // selection that wants a specific post-close focus
                // (OpenPath -> editor, SavedSearchSelected -> Query panel)
                // closes the overlay itself first, so a later/!dialog
                // CloseOverlay must not re-restore and clobber that focus.
                // That second close is a no-op only with nothing parked:
                // with a parked overlay (the browser under the sort dialog)
                // the first close restores it and a second one closes it.
                self.dismiss_overlay();
            }
            AppMessage::SortChanged {
                target,
                state,
                persist,
            } => {
                self.apply_sort(target, &state, tx);
                // Persisting is the sidebar's alone (its "save as default");
                // the query-backed lists keep their order in the query string.
                // A property sort is never a default: it applies, unsaved.
                if persist && target == SortTarget::Sidebar {
                    if matches!(state.field, SortField::Property(_)) {
                        tx.send(AppMessage::FlashMessage(
                            "property sort can't be saved as default".into(),
                        ))
                        .ok();
                    } else {
                        self.persist_sidebar_sort(&state);
                    }
                }
            }
            // One session here. Its tick saves quietly; nvim's `:w` is a
            // save the person asked for, which reopens a dismissed conflict.
            AppMessage::AutosaveOf(_) => self.spawn_autosave(tx),
            AppMessage::Autosave => self.save_requested(tx),
            AppMessage::ResolveConflict(choice) => self.resolve_conflict(choice, tx).await,
            AppMessage::NoteReloadFromDisk(path) => {
                // Unsaved typing (made after the write was spawned) is kept,
                // and the write is an outside change (ADR 0091, rule 12): a
                // save runs at once, refuses, and the conflict dialog asks.
                let outcome = self
                    .session
                    .on_reload_from_disk(&path, self.panels.editor_mut())
                    .await;
                match outcome {
                    ReloadOutcome::NotOpen | ReloadOutcome::Reloaded => {}
                    ReloadOutcome::KeptDirty => self.spawn_autosave(tx),
                    // The buffer still holds the old text: an edit and
                    // autosave would revert what changed on disk.
                    ReloadOutcome::Failed => self.footer.flash(
                        "reload failed — reopen the note before editing".to_string(),
                        tx,
                    ),
                }
                // The footer's count follows the disk.
                if outcome != ReloadOutcome::NotOpen {
                    self.doc_meta.refresh_properties(self.session.path(), tx);
                }
            }
            AppMessage::AutosaveCompleted {
                path,
                saved_revision,
                title,
                error,
                conflict,
            } => {
                let done = self.session.on_autosave_completed(
                    SaveCompleted {
                        path: path.clone(),
                        saved_revision,
                        title,
                        error,
                        conflict,
                    },
                    self.panels.editor_mut(),
                );
                if let Some(saved) = done.saved {
                    self.note_saved(&saved.path, saved.title);
                }
                // A conflict also fills `error`: it opens the dialog, and
                // only another failure flashes, so one message shows.
                if let Some(kind) = done.conflict {
                    if done.is_open_note {
                        self.show_conflict(kind);
                    }
                } else if let Some(e) = &done.error {
                    self.footer.flash(format!("Save failed: {e}"), tx);
                }
                // The write changed the working tree — refresh the git
                // segment (throttled).
                self.doc_meta.refresh_git(tx);
                if done.is_open_note {
                    self.doc_meta.refresh_properties(&path, tx);
                    // The OUTLINE catches up with the buffer on each autosave
                    // tick (every `autosave_interval_secs`), on reveal and on
                    // a jump — never per keystroke. A failed save changed
                    // nothing worth a re-read.
                    if done.wrote && self.drawer_open_on(DrawerView::Outline) {
                        self.panels.sync_outline(&path, tx);
                    }
                }
            }
            AppMessage::FocusSidebar => {
                self.focus_sidebar(tx);
            }
            AppMessage::FollowLink { target, kind } => {
                self.follow_link(target, kind, tx).await;
            }
            AppMessage::FollowLabel(name) => {
                let initial = format!("#{name}");
                let s = self.settings.read().unwrap();
                let provider = resolving_search_source(
                    self.vault.clone(),
                    s.current_last_paths(),
                    Some(self.session.path().clone()),
                );
                let modal = NoteBrowserModal::with_initial_query(
                    "Note Browser",
                    BrowserScope::Query,
                    provider,
                    self.vault.clone(),
                    &s,
                    tx.clone(),
                    initial,
                );
                drop(s);
                self.present_overlay(Box::new(modal));
            }
            // The link goes only into the note it was saved for.
            AppMessage::InsertAtCursor { note, .. } if *self.session.path() != note => {
                self.footer
                    .flash(crate::logic::image_paste::NOTE_CHANGED.into(), tx);
            }
            AppMessage::InsertAtCursor { text, .. } => {
                if self.panels.focused() == PanelKind::Editor
                    && let Some(ed) = self.panels.editor_mut()
                {
                    ed.insert_at_cursor(&text, tx);
                }
                self.footer
                    .flash(crate::logic::image_paste::IMAGE_PASTED.into(), tx);
            }
            _ => {}
        }
    }

    pub fn focus_editor(&mut self) {
        self.panels.focus(PanelKind::Editor);
    }

    /// Whether the drawer is open showing `view`.
    fn drawer_open_on(&self, view: DrawerView) -> bool {
        self.panels.is_visible(PanelKind::Drawer) && self.panels.active_drawer_view() == view
    }

    /// Reflect the currently-open note (`session.path()`) into whichever drawer view
    /// is visible (FIND/LINKS/OUTLINE). Shared by `open_path` and
    /// `on_note_renamed` so a rename keeps the drawers in step, not just a
    /// fresh open.
    fn reflect_open_note_in_drawers(&mut self, tx: &AppTx) {
        let path = self.session.path().clone();
        if self.drawer_open_on(DrawerView::Find) {
            self.panels.query_mut().set_note(path.clone(), tx.clone());
        }
        if self.panels.is_visible(PanelKind::Drawer) {
            match self.panels.active_drawer_view() {
                DrawerView::Links => self.panels.links_mut().set_note(path.clone(), tx),
                DrawerView::Outline => self.panels.sync_outline(&path, tx),
                _ => {}
            }
        }
    }

    /// Point the sidebar at the current note's directory. Skips the engine
    /// rebuild when the sidebar is already there so an in-progress filter
    /// and selection survive a re-open.
    fn reveal_note_dir_in_sidebar(&mut self, tx: &AppTx) {
        let note_parent = self.session.path().get_parent_path().0;
        if self.panels.sidebar().is_empty()
            || !note_parent.is_like(self.panels.sidebar().current_dir())
        {
            self.navigate_sidebar(note_parent, tx);
        }
    }

    /// Focus the drawer, revealing it on FILES if hidden — but never clobber
    /// the view the user already has open (e.g. a FIND query in progress).
    /// Sent by the nvim backend's leave-editor motions.
    pub fn focus_sidebar(&mut self, tx: &AppTx) {
        if !self.panels.is_visible(PanelKind::Drawer) {
            // Routed through the host opener so the FILES view reveals the
            // current note's directory like any other drawer open (it also
            // focuses the drawer).
            self.open_drawer_view(DrawerView::Files, tx);
        } else {
            self.panels.focus(PanelKind::Drawer);
        }
    }

    /// Switch the drawer to `view`, reveal it, and focus it. The per-view
    /// reveal side effects live in `drawer_view_revealed` (the heavy work
    /// that keeps the reveal in the host rather than in `PanelSet`).
    fn open_drawer_view(&mut self, view: DrawerView, tx: &AppTx) {
        // Keep the editor-area Ask content in lockstep with the drawer view:
        // entering ASK restores the stashed thread; leaving it stashes the
        // live one (rules 1 & 2 — thread survives every view switch).
        self.ask.transition(&mut self.panels, view, tx);
        let newly_shown = !self.drawer_open_on(view);
        self.panels.open_drawer_view(view);
        self.drawer_view_revealed(view, newly_shown, tx);
        // The ASK workspace lives in the editor area; drop the user on the
        // composer rather than the Sources drawer. Every other view focuses
        // the drawer as before.
        if view == DrawerView::Ask {
            self.panels.focus(PanelKind::Editor);
        } else {
            self.panels.focus(PanelKind::Drawer);
        }
    }

    /// Ensure the Ask workspace is the editor-area content, for the leader
    /// `a` conversation actions. Ungated: managing an existing thread works
    /// even when nothing can answer (the composer stays disabled).
    fn ensure_ask_workspace(&mut self, tx: &AppTx) {
        if !self.panels.is_showing_ask() {
            self.refresh_ask();
            self.open_drawer_view(DrawerView::Ask, tx);
        }
    }

    /// Ensure the Ask workspace is showing, then run `f` against its live
    /// panel — the shared shape behind the leader `a n`/`a y`/`a s`/`a r`
    /// conversation actions.
    fn with_ask_panel(&mut self, tx: &AppTx, f: impl FnOnce(&mut ThreadPanel, &AppTx)) {
        self.ensure_ask_workspace(tx);
        f(self.panels.ask_mut(), tx);
    }

    /// Per-view side effects to run when `view` becomes visible in the
    /// drawer — the single table shared by every reveal path (rail/leader
    /// opens, the Ctrl-T toggle restore) so a view cannot go stale on one
    /// path and refresh on another. `newly_shown` gates the effects that
    /// must not clobber state the user already has on screen (an
    /// in-progress FIND query, a browsed sidebar directory); the rest
    /// refresh unconditionally. Never touches focus — callers decide that.
    fn drawer_view_revealed(&mut self, view: DrawerView, newly_shown: bool, tx: &AppTx) {
        match view {
            DrawerView::Find if newly_shown => {
                self.panels
                    .query_mut()
                    .set_note(self.session.path().clone(), tx.clone());
            }
            DrawerView::Files if newly_shown => {
                self.reveal_note_dir_in_sidebar(tx);
            }
            DrawerView::Config => {
                let info = crate::logic::preferences::config_info(&self.settings.read().unwrap());
                self.panels.drawer_set_config_info(info);
            }
            DrawerView::Tags => self.panels.tags_mut().refresh(tx),
            DrawerView::Links => self
                .panels
                .links_mut()
                .set_note(self.session.path().clone(), tx),
            DrawerView::Outline => self.panels.sync_outline(self.session.path(), tx),
            _ => {}
        }
    }

    /// A `+text` leader leaf: apply the formatting, or say why not.
    ///
    /// One helper for the three leaves, and one rule — `InputCtx`'s, the
    /// same one the chord tier is held to by `apply_claim`. A pending leader
    /// sequence outranks a claim so the keys reach here even with the find
    /// bar open; the leaf itself still must not edit a buffer whose input
    /// belongs to the bar. The flash matters — a leader sequence that fires
    /// and does nothing visible reads as a broken binding, and this is the
    /// only route to formatting.
    fn apply_text_from_leader(&mut self, action: TextAction, tx: &AppTx) {
        if self.input_ctx(false).accepts_text_action() {
            self.run_op(EditorOp::ApplyText(action), tx);
        } else {
            self.footer
                .flash("formatting needs the note focused".to_string(), tx);
        }
    }

    /// Move focus one visible panel left, wrapping at the end.
    fn focus_left(&mut self, _tx: &AppTx) {
        if let Some(kind) = self.panels.prev_kind() {
            self.panels.focus(kind);
        }
    }

    /// Move focus one visible panel right, wrapping at the end.
    fn focus_right(&mut self, _tx: &AppTx) {
        if let Some(kind) = self.panels.next_kind() {
            self.panels.focus(kind);
        }
    }

    /// Toggle the drawer (Ctrl-T): hiding it gives the full remaining width
    /// to the editor; showing it restores the last view. Restoring is a
    /// fresh reveal: the restored view re-targets/refreshes via the shared
    /// `drawer_view_revealed` table — the note (or its data) may have
    /// changed while hidden. Unlike an explicit open, toggling never moves
    /// focus into the drawer.
    fn toggle_drawer(&mut self, tx: &AppTx) {
        if self.panels.is_visible(PanelKind::Drawer) {
            self.panels.hide(PanelKind::Drawer);
        } else {
            self.panels.show(PanelKind::Drawer);
            self.drawer_view_revealed(self.panels.active_drawer_view(), true, tx);
        }
    }

    /// The query the save-current-query action would save, with its
    /// saved-search provenance (breadcrumb name) for the dialog's name
    /// pre-fill. Sourced from the active note browser if one is open (Ctrl+K
    /// modal), otherwise from the Query panel. `None` when there is nothing
    /// to save: a blank query, or another overlay is open.
    fn save_query_source(&self) -> Option<(String, Option<String>, SaveSource)> {
        let (query, provenance, source) = match self.overlays.active_kind() {
            Some(OverlayKind::NoteBrowser) => (
                self.overlays.active_query().unwrap_or_default().to_string(),
                self.overlays
                    .active_saved_search_provenance()
                    .map(str::to_string),
                SaveSource::NoteBrowser,
            ),
            None => (
                self.panels.query().active_query().to_string(),
                self.panels.query().saved_search_name().map(str::to_string),
                SaveSource::QueryPanel,
            ),
            Some(_) => return None,
        };
        if query.trim().is_empty() {
            None
        } else {
            Some((query, provenance, source))
        }
    }

    /// Schedule a redraw for when the which-key overlay should reveal: the
    /// hesitation timeout after the sequence (re)advanced. Fluent typing
    /// never sees the overlay; the timer redraw simply finds the sequence
    /// already gone.
    fn schedule_whichkey_reveal(&self, tx: &AppTx) {
        let timeout = {
            let s = self.settings.read().unwrap();
            std::time::Duration::from_millis(s.leader_timeout_ms)
        };
        let tx2 = tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(timeout + std::time::Duration::from_millis(10)).await;
            let _ = tx2.send(AppMessage::Redraw);
        });
    }

    /// Switch to the Ask workspace and drop the cursor on the composer (the
    /// Ask shortcut / leader `a a`). The rail hides the ASK entry when the
    /// in-app agent is not set up, so this
    /// shortcut is the only remaining way in — hence the gate. The gate only
    /// applies to that enter-from-outside path: when Ask is already showing,
    /// focusing the composer is ungated, matching the sibling `a n`/`a
    /// y`/`a s`/`a r` actions, which work fine on a degraded (capability-off)
    /// thread.
    fn open_ask_workspace(&mut self, tx: &AppTx) {
        if self.overlays.is_open() {
            return;
        }
        if !self.panels.is_showing_ask() {
            self.refresh_ask();
            if let Some(msg) = availability::ask_unavailable_message(self.ask_agent) {
                tx.send(AppMessage::FlashMessage(msg.into())).ok();
                return;
            }
            self.open_drawer_view(DrawerView::Ask, tx);
        }
        self.panels.ask_mut().focus_composer();
        self.panels.focus(PanelKind::Editor);
    }

    /// Follow the **follow target** under the editor cursor (FollowLink action,
    /// Ctrl+Enter on kitty-protocol terminals).
    ///
    /// Returns whether anything was actually followed, so a caller that only
    /// *guessed* there was something there can fall back. A double-click is
    /// exactly that guess: the classifier cannot hit-test the buffer, so it
    /// asks and lets the answer decide.
    fn follow_link_at_cursor(&mut self, tx: &AppTx) -> bool {
        use crate::logic::editor::footnote::follow::FootnoteFollow;
        // In the attachment view, FollowLink (Ctrl+U) opens the attachment with
        // the OS default program rather than following a link (there is none).
        if self.panels.is_showing_attachment() {
            self.open_attachment_externally(tx);
            return true;
        }
        let Some(editor) = self.panels.editor_mut() else {
            return false;
        };
        // With a footnote peek open, the follow shortcut jumps to its
        // definition rather than opening the peek again.
        if editor.footnote_peek_open() {
            editor.footnote_peek_jump();
            return true;
        }
        let Some(target) = editor.follow_target_at_cursor() else {
            return false;
        };
        if let Some(message) = AppMessage::follow(&target) {
            editor.forget_footnote_trail();
            tx.send(message).ok();
            return true;
        }
        match editor.follow_footnote(&target) {
            Some(FootnoteFollow::Peek { content, marker }) => {
                editor.open_footnote_peek(content, marker);
                true
            }
            // A definition no marker uses does nothing, but the follow was
            // still a footnote's: no fallback.
            Some(
                FootnoteFollow::Jump { .. } | FootnoteFollow::Nothing | FootnoteFollow::NotFootnote,
            ) => true,
            None => false,
        }
    }

    /// Opens the attachment currently shown in the editor area with the OS
    /// default program (the same handoff `follow_link` uses for image links).
    fn open_attachment_externally(&mut self, tx: &AppTx) {
        let Some(path) = self.panels.attachment_path() else {
            return;
        };
        let os_path = self.vault.path_to_pathbuf(path);
        match open::that_detached(&os_path) {
            Ok(()) => self
                .footer
                .flash(format!("Opening {}", os_path.display()), tx),
            Err(e) => self.footer.flash(format!("Cannot open: {e}"), tx),
        }
    }

    /// One key of a pending leader sequence. Esc cancels (focus returns to
    /// the editor), Backspace steps up, chars walk the tree, a fired leaf
    /// executes. Everything is consumed — a pending sequence owns the
    /// keyboard.
    fn handle_leader_key(
        &mut self,
        key: &ratatui::crossterm::event::KeyEvent,
        tx: &AppTx,
    ) -> EventState {
        use crate::logic::input::Key;
        // The neutral key feed (`LeaderEngine::key`); a key with no neutral
        // form is swallowed like any other non-leader key.
        let Some(input) = crate::keys::crossterm_input::field_key_input(key) else {
            tx.send(AppMessage::Redraw).ok();
            return EventState::Consumed;
        };
        match self.leader.key(input) {
            LeaderOutcome::Cancelled if input.key == Key::Esc => self.focus_editor(),
            // Stepping past the root cancels — no reveal to re-arm then.
            LeaderOutcome::SteppedUp | LeaderOutcome::Descended => {
                self.schedule_whichkey_reveal(tx)
            }
            LeaderOutcome::Fired(action) => self.execute_leader_action(action, tx),
            LeaderOutcome::Invalid => {
                // Gentle feedback; the sequence stays pending.
                if let Key::Char(c) = input.key {
                    self.footer.flash(format!("leader: no entry for '{c}'"), tx);
                }
                self.schedule_whichkey_reveal(tx);
            }
            // Other keys (arrows, function keys, …) are swallowed; the
            // sequence stays pending. Ctrl-chords never reach here — the
            // intercept in handle_input cancels and re-dispatches them — so a
            // passed chord is swallowed too.
            LeaderOutcome::Cancelled | LeaderOutcome::Swallowed | LeaderOutcome::Passed => {}
        }
        tx.send(AppMessage::Redraw).ok();
        EventState::Consumed
    }

    /// Execute a fired leader leaf: route it (`logic::leader_route`), then
    /// perform the route with this screen's surfaces. Stubs for surfaces that
    /// land in later phases flash a "coming soon" notice instead of silently
    /// doing nothing.
    fn execute_leader_action(&mut self, action: LeaderAction, tx: &AppTx) {
        let route = leader_route::route(action, &self.route_facts());
        self.perform_route(route, tx);
    }

    /// The TUI performer of a [`LeaderRoute`].
    fn perform_route(&mut self, route: LeaderRoute, tx: &AppTx) {
        match route {
            LeaderRoute::Overlay(open) => self.open_overlay(open, tx),
            LeaderRoute::Drawer(view) => self.open_drawer_view(view, tx),
            LeaderRoute::FindWithQuery(query) => self.open_find_with_query(query, None, tx),
            LeaderRoute::LinksTab(tab) => {
                self.open_drawer_view(DrawerView::Links, tx);
                self.panels.links_mut().show_tab(tab, tx);
            }
            LeaderRoute::NewNote => self.request_new_note(None, tx),
            LeaderRoute::NewDirectory => self.request_new_directory(tx),
            LeaderRoute::ClipWebPage => self.request_clip(tx),
            LeaderRoute::OpenJournal => {
                tx.send(AppMessage::OpenJournal).ok();
            }
            LeaderRoute::Quit => {
                tx.send(AppMessage::Quit).ok();
            }
            LeaderRoute::OpenPreferences => {
                tx.send(AppMessage::OpenScreen(ScreenEvent::OpenPreferences))
                    .ok();
            }
            LeaderRoute::OpenOnboarding => {
                tx.send(AppMessage::OpenScreen(ScreenEvent::OpenOnboarding))
                    .ok();
            }
            LeaderRoute::NoteDialog(dialog, path) => {
                tx.send(AppMessage::FileOp(dialog.file_op(path))).ok();
            }
            LeaderRoute::NoNoteOpen => {
                tx.send(AppMessage::FlashMessage("no note open".into()))
                    .ok();
            }
            LeaderRoute::Yank { text, label } => {
                crate::clipboard::with_app_clipboard(|clip| clip.yank(text, label, tx))
            }
            // +text — markdown formatting, the only route to it. Gated on the
            // editor having focus for the same reason the shortcut tier gates
            // `ActionShortcuts::Text` on `editor_active`: the action reads the
            // editor's own selection, and applying it from a focused drawer
            // would edit a buffer the user is not looking at.
            LeaderRoute::Text(action) => self.apply_text_from_leader(action, tx),
            LeaderRoute::Save => {
                // Flush the periodic autosave immediately (no manual-save
                // concept; this force-persists the current buffer if dirty).
                self.spawn_autosave(tx);
            }
            LeaderRoute::Layout(LayoutStep::Zen) => {
                self.panels.hide(PanelKind::Drawer);
                self.focus_editor();
            }
            LeaderRoute::Layout(LayoutStep::GrowDrawer) => self.panels.adjust_drawer_width(4),
            LeaderRoute::Layout(LayoutStep::ShrinkDrawer) => self.panels.adjust_drawer_width(-4),
            LeaderRoute::Job(job) => self.run_leader_job(job, tx),
            LeaderRoute::GitStatus => {
                self.doc_meta.refresh_git_now(tx);
                let msg = self
                    .doc_meta
                    .git_label()
                    .unwrap_or_else(|| "not a git repository".to_string());
                self.footer.flash(msg, tx);
            }
            LeaderRoute::Ask(step) => self.perform_ask_step(step, tx),
            LeaderRoute::Soon(notice) => self.footer.flash(notice.to_string(), tx),
        }
    }

    /// Spawn an asynchronous leader leaf (`leader_route::jobs`).
    fn run_leader_job(&mut self, job: LeaderJob, tx: &AppTx) {
        let announce = job.announce();
        match job {
            LeaderJob::TogglePin(path) => {
                tokio::spawn(jobs::toggle_pin(self.vault.clone(), path, tx.clone()));
            }
            LeaderJob::JumpToPinned(n) => {
                tokio::spawn(jobs::jump_to_pinned(self.vault.clone(), n, tx.clone()));
            }
            LeaderJob::Reindex => {
                if let Some(text) = announce {
                    self.footer.flash(text.to_string(), tx);
                }
                tokio::spawn(jobs::reindex(self.vault.clone(), tx.clone()));
            }
            LeaderJob::WikiSetup => self.start_wiki_setup(announce, tx),
            LeaderJob::CheckUpdates => {
                if let Some(status) = self.update.clone() {
                    self.present_overlay(Box::new(ActiveDialog::update(&status)));
                } else {
                    // No cached notice — run a forced check and report the result.
                    tx.send(AppMessage::FlashMessage("Checking for updates…".into()))
                        .ok();
                    tokio::spawn(jobs::check_updates(tx.clone()));
                }
            }
        }
    }

    /// Leader `v w`: run `wiki_settings::setup_defaults` off the UI thread.
    /// The result returns as `WikiSetupDone`. A press while one runs does
    /// nothing; with no workspace it flashes instead.
    fn start_wiki_setup(&mut self, announce: Option<&'static str>, tx: &AppTx) {
        if self.wiki_setup_running {
            return;
        }
        let target = reindex_target(&self.settings.read().unwrap());
        let Some((workspace, cache)) = target else {
            self.footer.flash("No workspace open".to_string(), tx);
            return;
        };
        if let Some(text) = announce {
            self.footer.flash(text.to_string(), tx);
        }
        self.wiki_setup_running = true;
        let tx = tx.clone();
        tokio::spawn(async move {
            let result = wiki_settings::setup_defaults(workspace, cache).await;
            tx.send(AppMessage::WikiSetupDone(result)).ok();
        });
    }

    /// The Set up wiki job ended: say what it did and, when it made folders,
    /// list the sidebar's folder again.
    fn finish_wiki_setup(&mut self, result: Result<PaletteOutcome, String>, tx: &AppTx) {
        self.wiki_setup_running = false;
        if matches!(result, Ok(PaletteOutcome::Created(_))) {
            let dir = self.panels.sidebar().current_dir().clone();
            self.refresh_sidebar_if_showing(&dir, tx);
        }
        self.footer.flash(wiki_settings::setup_message(result), tx);
    }

    /// `+ask` — the Ask workspace's conversation actions.
    fn perform_ask_step(&mut self, step: AskStep, tx: &AppTx) {
        match step {
            AskStep::Focus => self.open_ask_workspace(tx),
            AskStep::New => {
                // A run that is still going needs its turn to send the
                // reload of the notes it changes.
                if self.panels.ask().thread().busy() {
                    tx.send(AppMessage::FlashMessage(
                        crate::ask::session::BUSY.to_string(),
                    ))
                    .ok();
                    return;
                }
                self.with_ask_panel(tx, |panel, _tx| {
                    panel.thread_mut().clear();
                    panel.focus_composer();
                });
                self.panels.ask_sources_mut().reset(tx);
            }
            AskStep::Copy => {
                self.with_ask_panel(tx, |panel, tx| panel.copy_selected(tx));
            }
            AskStep::Save => {
                self.with_ask_panel(tx, |panel, tx| {
                    panel.save_selected(crate::ask::save::SaveTarget::Note, tx)
                });
            }
            AskStep::Regenerate => {
                self.with_ask_panel(tx, |panel, tx| panel.regenerate_selected(tx));
                self.ask.sync_sources(&mut self.panels, tx);
            }
            AskStep::Lint => {
                self.with_ask_panel(tx, |panel, tx| panel.submit_lint(tx));
                self.ask.sync_sources(&mut self.panels, tx);
            }
            AskStep::Ingest => {
                // The word, ready for its argument, in the question box with
                // the keys, as `a a` leaves it. Nothing is sent.
                self.refresh_ask();
                if let Some(msg) = availability::ask_unavailable_message(self.ask_agent) {
                    tx.send(AppMessage::FlashMessage(msg.into())).ok();
                    return;
                }
                self.open_ask_workspace(tx);
                self.panels.ask_mut().ingest_draft();
            }
            AskStep::Task => {
                // `task: ` in the question box, as `a i` leaves `ingest `.
                // Nothing is sent.
                self.refresh_ask();
                if let Some(msg) = availability::ask_unavailable_message(self.ask_agent) {
                    tx.send(AppMessage::FlashMessage(msg.into())).ok();
                    return;
                }
                self.open_ask_workspace(tx);
                self.panels.ask_mut().task_draft();
            }
            AskStep::Source => {
                self.ensure_ask_workspace(tx);
                // The top source of the selected turn — sync the drawer to the
                // current turn first, then open its first source in the reader.
                self.ask.sync_sources_from_selected(&mut self.panels, tx);
                self.panels.ask_sources_mut().open_reader(0, tx);
                self.panels.focus(PanelKind::Drawer);
            }
        }
    }

    /// Kick off the async loads behind status line 2: the open note's
    /// backlink count and the workspace git summary. Results return as
    /// `BacklinkCountLoaded` / `GitStatusLoaded`; stale backlink completions
    /// are dropped by path. Contract: this runs when a note is *opened* (and
    /// the git half on autosave) — counts can go stale while a note stays
    /// open and another note adds a link to it; accepted for now.
    /// The one path that reveals FIND with a concrete query: used by saved
    /// searches and tag queries so they cannot drift on what "open FIND"
    /// means.
    fn open_find_with_query(&mut self, query: String, name: Option<String>, tx: &AppTx) {
        self.panels.open_drawer_view(DrawerView::Find);
        self.panels.query_mut().apply_query(query, name, tx.clone());
        self.panels.focus(PanelKind::Drawer);
    }

    fn apply_saved_search(&mut self, query: String, name: String, tx: &AppTx) {
        // The virtual backlinks entry's name should not override the
        // default "Backlinks" title — but the panel's title logic already
        // shows "Backlinks" whenever the active query is `<{note}`, so it's
        // safe to always pass the name through.
        self.open_find_with_query(query, Some(name), tx);
    }

    fn toggle_backlinks(&mut self, tx: &AppTx) {
        if self.drawer_open_on(DrawerView::Find) {
            self.panels.hide(PanelKind::Drawer);
        } else {
            self.open_drawer_view(DrawerView::Find, tx);
        }
    }
}

#[async_trait]
impl AppScreen for EditorScreen {
    fn get_kind(&self) -> ScreenKind {
        ScreenKind::Editor
    }

    async fn on_enter(&mut self, tx: &AppTx) {
        self.app_tx = Some(tx.clone());
        self.open_path(self.session.path().clone(), None, tx).await;
    }

    fn handle_input(&mut self, event: &InputEvent, tx: &AppTx) -> EventState {
        // Classify first, mutate after: the pure classifier resolves the
        // event against the input precedence (see `editor_input`), and the
        // executor methods below apply the resulting intent.
        //
        // The click run is fed ahead of the snapshot — it is the one piece of
        // input-relevant state the event itself advances, and the classifier
        // cannot advance it and stay pure. Nothing user-visible moves here.
        if let InputEvent::Mouse(m) = event {
            self.pointer = Some(ratatui::layout::Position::new(m.column, m.row));
            // A release over the sidebar or the status bar never reaches the
            // editor, but it still ends the table hold of a press in a grid.
            if matches!(m.kind, ratatui::crossterm::event::MouseEventKind::Up(_))
                && let Some(editor) = self.panels.editor_mut()
            {
                editor.release_table_hold();
            }
        }
        self.overlays.observe_input(event);
        let double_click = self.track_click(event, std::time::Instant::now());
        let ctx = self.input_ctx_for(event, double_click);
        // The settings lock guards the key bindings, which only the
        // shortcut tier reads — never lock for mouse/paste traffic (mouse
        // motion is high-frequency).
        let classification = if matches!(event, InputEvent::Key(_)) {
            let s = self.settings.read().unwrap();
            classify(event, &s.key_bindings, &ctx)
        } else {
            classify(event, &KeyBindings::empty(), &ctx)
        };
        self.apply_classification(classification, event, tx)
    }

    fn render(&mut self, f: &mut ratatui::Frame) {
        // Each screen starts its frame's click targets empty
        // (`components::clickable`); hover is painted last.
        crate::components::clickable::clear();
        let theme = &self.theme;
        f.render_widget(
            ratatui::widgets::Block::default().style(theme.base_style()),
            f.area(),
        );

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(0),
                Constraint::Length(crate::components::footer_bar::STATUS_BAR_HEIGHT),
            ])
            .split(f.area());

        // ── Title bar (1 line): Kimün · note breadcrumb · workspace badge ──
        // Build the badge line once; its column width comes from the same
        // value that gets rendered, so glyph/separator tweaks can't drift.
        let workspace_badge = {
            let s = self.settings.read().unwrap();
            s.workspace_config.as_ref().map(|wc| {
                ratatui::text::Line::from(vec![
                    ratatui::text::Span::styled(
                        self.icons.workspace,
                        Style::default().fg(theme.accent.to_ratatui()),
                    ),
                    ratatui::text::Span::styled(
                        format!("  {}", wc.registry.current_name_raw()),
                        Style::default().fg(theme.gray.to_ratatui()),
                    ),
                ])
            })
        };
        // The palette door, so every leader command is a click away. The
        // right side never takes more than half the row, so the note path
        // keeps room: on a narrow terminal it degrades to `≡ <workspace>`,
        // then to `≡` alone.
        const GAP: u16 = 3;
        let budget = rows[0].width / 2;
        let badge_w_full = workspace_badge
            .as_ref()
            .map(|b| b.width() as u16)
            .unwrap_or_default();
        let width_of = |palette: &str, badge: u16| {
            unicode_width::UnicodeWidthStr::width(palette) as u16
                + if badge > 0 { GAP + badge } else { 0 }
                + 2
        };
        let (palette_label, workspace_badge) = if width_of("≡ Commands", badge_w_full) <= budget {
            ("≡ Commands", workspace_badge)
        } else if width_of("≡", badge_w_full) <= budget {
            ("≡", workspace_badge)
        } else {
            ("≡", None)
        };
        let palette_w = unicode_width::UnicodeWidthStr::width(palette_label) as u16;
        let badge_w = workspace_badge
            .as_ref()
            .map(|b| b.width() as u16)
            .unwrap_or_default();
        let right_w = palette_w + if badge_w > 0 { GAP + badge_w } else { 0 };
        let breadcrumb = self
            .session
            .path()
            .to_string()
            .trim_start_matches('/')
            .replace('/', " / ");
        let title_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(0), Constraint::Length(right_w + 2)])
            .split(rows[0]);
        f.render_widget(
            Paragraph::new(ratatui::text::Line::from(vec![
                ratatui::text::Span::styled(
                    " Kimün ",
                    Style::default()
                        .fg(theme.accent.to_ratatui())
                        .add_modifier(ratatui::style::Modifier::BOLD),
                ),
                ratatui::text::Span::styled(
                    format!("─  {breadcrumb}"),
                    Style::default().fg(theme.fg_secondary.to_ratatui()),
                ),
            ])),
            title_cols[0],
        );
        // Right side: `≡ Commands   <workspace>`, flush right after two
        // columns of padding. Each part is a click target.
        let right = Rect {
            x: title_cols[1].x + 2.min(title_cols[1].width),
            width: title_cols[1].width.saturating_sub(2),
            ..title_cols[1]
        };
        self.title_targets.clear();
        let mut target = |x: u16, w: u16, t: TitleTarget| {
            if x < right.right() {
                let w = w.min(right.right() - x);
                self.title_targets.push((Rect::new(x, right.y, w, 1), t));
            }
        };
        target(right.x, palette_w, TitleTarget::Palette);
        let mut spans = vec![ratatui::text::Span::styled(palette_label, theme.action())];
        if let Some(badge) = workspace_badge {
            target(right.x + palette_w + GAP, badge_w, TitleTarget::Workspace);
            spans.push(ratatui::text::Span::raw(" ".repeat(GAP as usize)));
            // The name takes the action colour; the icon keeps its accent.
            let mut badge_spans = badge.spans;
            if let Some(name) = badge_spans.last_mut() {
                name.style = theme.action();
            }
            spans.extend(badge_spans);
        }
        for (r, _) in &self.title_targets {
            crate::components::clickable::register(*r);
        }
        f.render_widget(Paragraph::new(ratatui::text::Line::from(spans)), right);

        // The panels lay themselves out and render. No panel shows its
        // focused highlight while an overlay sits over them.
        self.panels
            .render(f, rows[1], theme, !self.overlays.is_open());

        // Status bar reflects the overlay if one is open, otherwise the
        // focused panel. `editing` drives the ⌨/≣ focus-context indicator —
        // true when a text field holds the cursor.
        let (focus_label, hints) = if let Some(kind) = self.overlays.active_kind() {
            (kind.label(), self.overlays.hint_shortcuts())
        } else {
            (self.panels.focused_label(), self.panels.focused_hints())
        };
        let editing = if let Some(kind) = self.overlays.active_kind() {
            // Browsers and the saved-searches modal host a query input;
            // dialogs are button/list selections.
            !matches!(kind, OverlayKind::Dialog)
        } else {
            match self.panels.focused() {
                PanelKind::Editor => true,
                PanelKind::Drawer => self.panels.drawer_is_text_input(),
                PanelKind::Rail => false,
            }
        };
        let path_str = self.session.path().to_string();
        // Link-under-cursor affordance: `→ target · N backlinks`.
        // The backlink count loads async, cached per target.
        let link_segment = if self.panels.focused() == PanelKind::Editor && !self.overlays.is_open()
        {
            let link = self
                .panels
                .editor()
                .and_then(|e| e.follow_target_at_cursor());
            self.doc_meta
                .link_segment(link.as_ref(), self.session.path(), self.app_tx.as_ref())
        } else {
            None
        };
        // ln/col only when the editor buffer holds the cursor (not the
        // attachment view, which has none).
        let ln_col = (self.panels.focused() == PanelKind::Editor && !self.overlays.is_open())
            .then(|| {
                self.panels.editor().map(|e| {
                    let (row, col) = e.cursor_pos();
                    (row + 1, col + 1)
                })
            })
            .flatten();
        // Match count when the FIND drawer is the focused query context.
        let matches = (self.panels.focused() == PanelKind::Drawer
            && self.panels.active_drawer_view() == DrawerView::Find)
            .then(|| self.panels.query().result_count());
        let (global_hints, leader_timeout, gateway_label) = {
            let s = self.settings.read().unwrap();
            (
                crate::components::hints::global_hints(&s.key_bindings),
                std::time::Duration::from_millis(s.leader_timeout_ms),
                s.key_bindings
                    .first_combo_for(&ActionShortcuts::Leader)
                    .unwrap_or_else(|| "leader".to_string()),
            )
        };
        let ctx = crate::components::footer_bar::StatusContext {
            focus_label,
            editing,
            hints: &hints,
            global_hints: &global_hints,
            doc: crate::components::footer_bar::DocState {
                path: &path_str,
                dirty: self.panels.editor().is_some_and(|e| e.is_dirty()),
                ln_col,
                backlinks: self.doc_meta.backlinks(),
                props: self.open_note().and(self.doc_meta.properties()),
                git: self.doc_meta.git_label(),
                matches,
                link: link_segment,
                update: self
                    .update
                    .as_ref()
                    .map(|u| format!("⬆ {} available", u.latest)),
            },
        };
        self.footer.render(f, rows[2], theme, &ctx);

        // which-key overlay — docked above the status bar once the user
        // hesitates mid-sequence.
        let whichkey_visible = crate::logic::which_key::revealed(
            &self.leader,
            std::time::Instant::now(),
            leader_timeout,
        );
        if whichkey_visible {
            let gateway = gateway_label;
            let area = f.area();
            let h = crate::components::which_key::desired_height(&self.leader, area.width)
                .min(rows[1].height);
            let rect =
                ratatui::layout::Rect::new(area.x, rows[2].y.saturating_sub(h), area.width, h);
            crate::components::clickable::occlude(rect);
            crate::components::which_key::render(f, rect, theme, &self.leader, &gateway);
        }

        // Overlay — rendered last so it appears on top of everything.
        self.overlays.render(f, f.area(), &self.theme);
        crate::components::clickable::apply_hover(f.buffer_mut(), self.pointer, &self.theme);
    }

    async fn handle_app_message(&mut self, msg: AppMessage, tx: &AppTx) {
        match msg {
            // Overlay data belongs to the open overlay alone (see CONTEXT.md):
            // route it there and stop. `NotConsumed` — no overlay open, or not
            // the kind the data was addressed to — means the result is stale;
            // it is dropped here and nothing else ever sees it.
            AppMessage::OverlayData(data) => {
                self.overlays.handle_data(&data, &self.vault, tx);
            }
            AppMessage::Update(flow) => self.handle_update(flow, tx),
            AppMessage::FileOp(op) => self.handle_file_op(op, tx).await,
            AppMessage::SavedSearch(flow) => self.handle_saved_search(flow, tx),
            msg => {
                // Async status results (backlink count, git, link meta) are
                // DocMeta's; everything else reaches the owned match.
                let Some(msg) = self.doc_meta.handle(msg, self.session.path()) else {
                    return;
                };
                self.handle_owned_message(msg, tx).await;
            }
        }
    }

    /// The editor handles every path itself: notes open in the buffer,
    /// directories navigate the sidebar. Always consumes.
    async fn try_open_path(
        &mut self,
        path: VaultPath,
        emphasis: Option<Vec<String>>,
        tx: &AppTx,
    ) -> Option<VaultPath> {
        self.dismiss_overlay();
        if path.is_note() {
            self.open_path(path, emphasis, tx).await;
            self.focus_editor();
        } else {
            self.navigate_sidebar(path, tx);
        }
        None
    }

    async fn try_open_attachment(&mut self, path: VaultPath, tx: &AppTx) -> Option<VaultPath> {
        self.dismiss_overlay();
        self.open_attachment(path, tx).await;
        None
    }

    async fn before_leave(&mut self, tx: &AppTx) -> bool {
        // A conflict stops the quit or the screen switch and asks (ADR 0091,
        // rule 11); leaving again once it is resolved goes ahead.
        self.try_save(tx).await
    }

    async fn on_exit(&mut self, tx: &AppTx) {
        let outcome = self.session.close(self.panels.editor_mut()).await;
        if let SaveOutcome::Conflict(_) = outcome {
            // Nobody can answer now (the terminal is gone, or an outside
            // change landed after `before_leave`): Keep both loses nothing,
            // because the person's text goes to the conflict copy.
            self.keep_both_on_exit(tx).await;
            return;
        }
        self.apply_save_outcome(outcome, tx);
    }
}

/// How long a message that takes time to read stays in the footer: a clip
/// result when a dialog holds the screen, and an [`AppMessage::LongFlash`].
const LONG_FLASH: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::key_event_to_combo;

    /// Compile-time test: `PanelKind` and `OverlayKind` are usable here.
    #[test]
    fn panel_kind_labels_and_overlay_kind_compile() {
        assert_eq!(PanelKind::Editor.label(), "EDITOR");
        assert_eq!(PanelKind::Rail.label(), "RAIL");
        assert_eq!(DrawerView::Files.label(), "FILES");
        assert_eq!(DrawerView::Find.label(), "FIND");
        let _kind = OverlayKind::Dialog;
    }

    /// One screen over a fresh temp vault. Returns the `TempDir` so the vault
    /// directory outlives the test body. The folder sits under the swept test
    /// root: the background index can recreate `kimun.sqlite` while the
    /// `TempDir` deletes the folder, and then a later sweep removes it.
    async fn test_screen() -> (
        EditorScreen,
        Arc<NoteVault>,
        SharedSettings,
        tempfile::TempDir,
    ) {
        use crate::settings::AppSettings;
        use std::sync::RwLock;

        let dir = tempfile::TempDir::new_in(crate::test_tmp::root()).unwrap();
        let vault = Arc::new(
            NoteVault::new(crate::test_support::vault_config(crate::test_support::sys(
                dir.path(),
            )))
            .await
            .unwrap(),
        );
        let settings: SharedSettings = Arc::new(RwLock::new(AppSettings::default()));
        let screen = EditorScreen::new(vault.clone(), VaultPath::root(), settings.clone());
        (screen, vault, settings, dir)
    }

    /// A valid `llm.toml`: a local OpenAI-compatible model, which needs no
    /// key.
    const VALID_LLM_TOML: &str =
        "provider = \"openai\"\nmodel = \"test-model\"\nbase_url = \"http://localhost:0\"\n";

    /// Write `text` as `llm.toml` in `dir` and return its path.
    fn write_llm_toml(dir: &std::path::Path, text: &str) -> kimun_core::system::SystemPath {
        let path = crate::test_support::sys(dir.join("llm.toml"));
        std::fs::write(path.as_path(), text).unwrap();
        path
    }

    /// Point `screen`'s settings at a valid `llm.toml`, so the next route
    /// into Ask finds the in-app agent ready. The file lives in the returned
    /// folder: keep it for the whole test, and it is removed at the end.
    #[must_use]
    fn set_up_agent(screen: &EditorScreen) -> tempfile::TempDir {
        let dir = tempfile::TempDir::new().unwrap();
        let path = write_llm_toml(dir.path(), VALID_LLM_TOML);
        screen.settings.write().unwrap().llm_path = Some(path);
        dir
    }

    /// `test_screen` with note `n.md` (text "hi") open in the editor.
    async fn screen_on_note() -> (
        EditorScreen,
        Arc<NoteVault>,
        AppTx,
        tokio::sync::mpsc::UnboundedReceiver<AppMessage>,
        tempfile::TempDir,
    ) {
        let (mut screen, vault, _settings, dir) = test_screen().await;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        vault
            .create_note(&VaultPath::new("n.md"), "hi")
            .await
            .unwrap();
        screen.open_path(VaultPath::new("n.md"), None, &tx).await;
        (screen, vault, tx, rx, dir)
    }

    /// The open note removed while Ask has turns keeps the screen, so the
    /// thread and its Undo survive; the editor is left empty and clean.
    #[tokio::test]
    async fn removing_the_open_note_keeps_an_ask_thread() {
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        screen.panels.ask_mut().thread_mut().ask("why?".into());
        while rx.try_recv().is_ok() {}
        let note = VaultPath::new("n.md");
        vault.delete_note(&note).await.unwrap();
        screen.on_entry_op(note.clone(), &tx).await;
        let mut browsed = false;
        while let Ok(m) = rx.try_recv() {
            browsed |= matches!(m, AppMessage::OpenScreen(ScreenEvent::OpenBrowse(..)));
        }
        assert!(!browsed, "the screen stays");
        assert_eq!(screen.panels.ask().thread().turns().len(), 1);
        let editor = screen.panels.editor().unwrap();
        assert_eq!(editor.text().to_string(), "");
        assert!(!editor.is_dirty());
        assert!(!vault.exists(&note).await, "nothing recreates the note");
        // The empty editor names no note, so no save can bring it back.
        assert!(screen.session.path().is_root_or_empty());
    }

    /// Without an Ask thread, the open note removed still goes to Browse.
    #[tokio::test]
    async fn removing_the_open_note_without_ask_turns_browses() {
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        while rx.try_recv().is_ok() {}
        let note = VaultPath::new("n.md");
        vault.delete_note(&note).await.unwrap();
        screen.on_entry_op(note, &tx).await;
        let mut browsed = false;
        while let Ok(m) = rx.try_recv() {
            browsed |= matches!(m, AppMessage::OpenScreen(ScreenEvent::OpenBrowse(..)));
        }
        assert!(browsed);
    }

    async fn next_wiki_setup(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>,
    ) -> Result<PaletteOutcome, String> {
        loop {
            let msg = tokio::time::timeout(std::time::Duration::from_secs(20), rx.recv())
                .await
                .expect("the job reports")
                .expect("channel open");
            if let AppMessage::WikiSetupDone(result) = msg {
                return result;
            }
        }
    }

    /// Settings that point at the temp vault, as a real session has them.
    fn point_settings_at(settings: &SharedSettings, dir: &tempfile::TempDir) {
        use crate::settings::workspace_config::WorkspaceConfig;
        let mut wc = WorkspaceConfig::new_empty();
        wc.registry.add("main", dir.path().to_path_buf()).unwrap();
        settings.write().unwrap().workspace_config = Some(wc);
    }

    /// An image link saved for a note that is no longer open goes into no
    /// note, and the flash says so. For the open note it is inserted.
    #[tokio::test]
    async fn an_image_link_for_another_note_is_not_inserted() {
        let (mut screen, vault, tx, _rx, _dir) = screen_on_note().await;
        vault
            .create_note(&VaultPath::new("m.md"), "other")
            .await
            .unwrap();
        screen.open_path(VaultPath::new("m.md"), None, &tx).await;
        screen.focus_editor();
        let link = |note: &str| AppMessage::InsertAtCursor {
            note: VaultPath::new(note),
            text: "![](x.png)".to_string(),
        };
        screen.handle_app_message(link("n.md"), &tx).await;
        assert_eq!(screen.panels.editor().unwrap().get_text(), "other");
        assert_eq!(
            screen.footer.flash_text(),
            Some(crate::logic::image_paste::NOTE_CHANGED)
        );
        screen.handle_app_message(link("m.md"), &tx).await;
        assert!(
            screen
                .panels
                .editor()
                .unwrap()
                .get_text()
                .contains("![](x.png)")
        );
        assert_eq!(
            screen.footer.flash_text(),
            Some(crate::logic::image_paste::IMAGE_PASTED)
        );
    }

    /// The notice that `.kimun/wiki.toml` followed a move stays as long as a
    /// clip result, not the 2 s of a plain flash.
    #[tokio::test]
    async fn a_long_flash_stays_as_long_as_a_clip_result() {
        let (mut screen, _vault, _settings, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let text = "Updated .kimun/wiki.toml to follow the move: log is now /wiki/journal.md.";
        screen
            .handle_app_message(AppMessage::LongFlash(text.to_string()), &tx)
            .await;
        assert_eq!(screen.footer.flash_text(), Some(text));
        assert_eq!(screen.footer.flash_duration(), Some(LONG_FLASH));
    }

    #[tokio::test]
    async fn wiki_setup_job_creates_the_wiki_and_flashes_the_message() {
        let (mut screen, _vault, settings, dir) = test_screen().await;
        point_settings_at(&settings, &dir);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.run_leader_job(LeaderJob::WikiSetup, &tx);
        assert_eq!(screen.footer.flash_text(), Some("setting up wiki…"));
        let result = next_wiki_setup(&mut rx).await;
        assert!(
            matches!(result, Ok(PaletteOutcome::Created(_))),
            "{result:?}"
        );
        let expected = wiki_settings::setup_message(result.clone());
        screen
            .handle_app_message(AppMessage::WikiSetupDone(result), &tx)
            .await;
        assert_eq!(screen.footer.flash_text(), Some(expected.as_str()));
        assert!(dir.path().join(".kimun").join("wiki.toml").is_file());
        assert!(!screen.wiki_setup_running);
    }

    #[tokio::test]
    async fn wiki_setup_job_ignores_a_second_press_while_it_runs() {
        let (mut screen, _vault, settings, dir) = test_screen().await;
        point_settings_at(&settings, &dir);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.run_leader_job(LeaderJob::WikiSetup, &tx);
        screen.run_leader_job(LeaderJob::WikiSetup, &tx);
        let _ = next_wiki_setup(&mut rx).await;
        // Only one job ran: no second result follows.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        while let Ok(msg) = rx.try_recv() {
            assert!(
                !matches!(msg, AppMessage::WikiSetupDone(_)),
                "second job ran"
            );
        }
    }

    #[tokio::test]
    async fn wiki_setup_job_without_a_workspace_flashes_and_runs_nothing() {
        let (mut screen, _vault, _settings, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.run_leader_job(LeaderJob::WikiSetup, &tx);
        assert_eq!(screen.footer.flash_text(), Some("No workspace open"));
        assert!(!screen.wiki_setup_running);
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        while let Ok(msg) = rx.try_recv() {
            assert!(!matches!(msg, AppMessage::WikiSetupDone(_)));
        }
    }

    #[tokio::test]
    async fn note_reload_from_disk_replaces_buffer_and_marks_clean() {
        let (mut screen, vault, tx, _rx, _dir) = screen_on_note().await;
        vault
            .save_note(&VaultPath::new("n.md"), "+++\na = 1\n+++\nbody")
            .await
            .unwrap();
        screen
            .handle_app_message(AppMessage::NoteReloadFromDisk(VaultPath::new("n.md")), &tx)
            .await;
        let ed = screen.panels.editor().unwrap();
        assert_eq!(ed.get_text(), "+++\na = 1\n+++\nbody");
        assert!(!ed.is_dirty());
    }

    #[tokio::test]
    async fn note_reload_failure_flashes_instead_of_dropping() {
        let (mut screen, vault, tx, _rx, _dir) = screen_on_note().await;
        vault.delete_note(&VaultPath::new("n.md")).await.unwrap();
        screen
            .handle_app_message(AppMessage::NoteReloadFromDisk(VaultPath::new("n.md")), &tx)
            .await;
        assert_eq!(
            screen.footer.flash_text(),
            Some("reload failed — reopen the note before editing")
        );
    }

    /// A property write under unsaved typing is an outside change (ADR
    /// 0091, rule 12): the typing is kept, a save runs at once, refuses, and
    /// the conflict dialog opens instead of a footer message.
    #[tokio::test]
    async fn a_property_write_under_unsaved_typing_opens_the_dialog() {
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        screen.handle_input(&chr('x'), &tx);
        assert!(screen.panels.editor().unwrap().is_dirty(), "precondition");
        vault
            .save_note(&VaultPath::new("n.md"), "+++\na = 1\n+++\nhi")
            .await
            .unwrap();
        screen
            .handle_app_message(AppMessage::NoteReloadFromDisk(VaultPath::new("n.md")), &tx)
            .await;
        assert_eq!(screen.panels.editor().unwrap().get_text(), "xhi");
        assert_eq!(screen.footer.flash_text(), None, "no reopen message");
        pump_until(&mut screen, &mut rx, &tx, |e| {
            matches!(e, AppMessage::AutosaveCompleted { .. })
        })
        .await;
        assert_eq!(
            screen.overlays.active_save_conflict(),
            Some(SaveConflict::Changed)
        );
        let ed = screen.panels.editor().unwrap();
        assert_eq!(ed.get_text(), "xhi", "the typing is kept");
        assert!(ed.is_dirty(), "still unsaved");
        assert_eq!(
            vault.get_note_text(&VaultPath::new("n.md")).await.unwrap(),
            "+++\na = 1\n+++\nhi",
            "the property write is not overwritten"
        );
    }

    /// `screen_on_note` with "x" typed and "outside" written to `n.md` by
    /// another program.
    async fn changed_outside(screen: &mut EditorScreen, vault: &NoteVault, tx: &AppTx) {
        screen.handle_input(&chr('x'), tx);
        vault
            .save_note(&VaultPath::new("n.md"), "outside")
            .await
            .unwrap();
    }

    /// Run the explicit save and hand its report to the screen.
    async fn save_and_report(
        screen: &mut EditorScreen,
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>,
        tx: &AppTx,
    ) {
        screen.run_op(EditorOp::SaveNote, tx);
        pump_until(screen, rx, tx, |e| {
            matches!(e, AppMessage::AutosaveCompleted { .. })
        })
        .await;
    }

    #[tokio::test]
    async fn an_outside_change_opens_the_conflict_dialog_on_autosave() {
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        changed_outside(&mut screen, &vault, &tx).await;
        screen
            .handle_app_message(AppMessage::AutosaveOf(screen.session.autosave_tick()), &tx)
            .await;
        pump_until(&mut screen, &mut rx, &tx, |e| {
            matches!(e, AppMessage::AutosaveCompleted { .. })
        })
        .await;
        assert_eq!(
            screen.overlays.active_save_conflict(),
            Some(SaveConflict::Changed)
        );
        assert_eq!(screen.footer.flash_text(), None, "one message, not two");
        assert_eq!(
            vault.get_note_text(&VaultPath::new("n.md")).await.unwrap(),
            "outside"
        );
        assert_eq!(screen.panels.editor().unwrap().get_text(), "xhi");

        // Esc closes the dialog and leaves the conflict open. The tick does
        // not bring it back; the Save chord does.
        screen.handle_input(&key_event(ratatui::crossterm::event::KeyCode::Esc), &tx);
        pump_until(&mut screen, &mut rx, &tx, |e| {
            matches!(e, AppMessage::CloseOverlay)
        })
        .await;
        assert!(!screen.overlays.is_open());
        assert_eq!(screen.session.conflict(), Some(SaveConflict::Changed));
        screen
            .handle_app_message(AppMessage::AutosaveOf(screen.session.autosave_tick()), &tx)
            .await;
        assert!(!screen.overlays.is_open(), "the tick stays quiet");
        screen.run_op(EditorOp::SaveNote, &tx);
        assert_eq!(
            screen.overlays.active_save_conflict(),
            Some(SaveConflict::Changed)
        );
    }

    /// A refused save before a switch stops it (ADR 0091, rule 11): the open
    /// note stays open with the person's text.
    #[tokio::test]
    async fn a_conflict_stops_a_switch_and_keeps_the_note_open() {
        let (mut screen, vault, tx, _rx, _dir) = screen_on_note().await;
        vault
            .create_note(&VaultPath::new("other.md"), "other")
            .await
            .unwrap();
        changed_outside(&mut screen, &vault, &tx).await;
        screen
            .open_path(VaultPath::new("other.md"), None, &tx)
            .await;
        assert_eq!(screen.session.path(), &VaultPath::new("n.md"));
        assert_eq!(screen.panels.editor().unwrap().get_text(), "xhi");
        assert_eq!(
            screen.overlays.active_save_conflict(),
            Some(SaveConflict::Changed)
        );
        assert_eq!(
            vault.get_note_text(&VaultPath::new("n.md")).await.unwrap(),
            "outside"
        );
    }

    #[tokio::test]
    async fn keep_both_names_the_copy_and_keeps_the_disk_text_open() {
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        changed_outside(&mut screen, &vault, &tx).await;
        save_and_report(&mut screen, &mut rx, &tx).await;
        assert_eq!(
            screen.overlays.active_save_conflict(),
            Some(SaveConflict::Changed)
        );
        // Keep both is the focused button.
        screen.handle_input(&key_event(ratatui::crossterm::event::KeyCode::Enter), &tx);
        pump_until(&mut screen, &mut rx, &tx, |e| {
            matches!(e, AppMessage::ResolveConflict(_))
        })
        .await;
        assert!(!screen.overlays.is_open(), "the dialog closes");
        assert_eq!(screen.session.conflict(), None);
        let copy = VaultPath::new("n.md").conflict_copy();
        assert_eq!(vault.get_note_text(&copy).await.unwrap(), "xhi");
        let ed = screen.panels.editor().unwrap();
        assert_eq!(ed.get_text(), "outside");
        assert!(!ed.is_dirty());
        assert_eq!(screen.session.path(), &VaultPath::new("n.md"));
        let flash = screen.footer.flash_text().unwrap_or_default().to_string();
        assert!(flash.contains(&copy.to_string()), "{flash}");
        // The session took the disk version: the next save writes.
        screen.handle_input(&chr('y'), &tx);
        save_and_report(&mut screen, &mut rx, &tx).await;
        assert_eq!(
            vault.get_note_text(&VaultPath::new("n.md")).await.unwrap(),
            "youtside"
        );
    }

    /// Opening a directory leaves for Browse: a conflict stops it first.
    #[tokio::test]
    async fn a_conflict_stops_opening_a_directory() {
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        vault
            .create_directory(&VaultPath::new("sub"))
            .await
            .unwrap();
        changed_outside(&mut screen, &vault, &tx).await;
        while rx.try_recv().is_ok() {}
        screen.open_path(VaultPath::new("sub"), None, &tx).await;
        while let Ok(m) = rx.try_recv() {
            assert!(!matches!(m, AppMessage::OpenScreen(_)), "got {m:?}");
        }
        assert_eq!(
            screen.overlays.active_save_conflict(),
            Some(SaveConflict::Changed)
        );
        assert_eq!(screen.session.path(), &VaultPath::new("n.md"));
        assert_eq!(screen.panels.editor().unwrap().get_text(), "xhi");
    }

    /// A conflict stops a quit and asks; once it is resolved the quit goes
    /// ahead.
    #[tokio::test]
    async fn a_conflict_stops_a_quit_until_it_is_resolved() {
        let (mut screen, vault, tx, _rx, _dir) = screen_on_note().await;
        changed_outside(&mut screen, &vault, &tx).await;
        assert!(!screen.before_leave(&tx).await, "the quit stops");
        assert_eq!(
            screen.overlays.active_save_conflict(),
            Some(SaveConflict::Changed)
        );
        screen
            .handle_app_message(AppMessage::ResolveConflict(ConflictChoice::Overwrite), &tx)
            .await;
        assert!(!screen.overlays.is_open());
        assert_eq!(
            vault.get_note_text(&VaultPath::new("n.md")).await.unwrap(),
            "xhi"
        );
        assert!(screen.before_leave(&tx).await, "the quit goes ahead");
    }

    /// An exit that nobody can answer (the terminal is gone) with a
    /// conflict open keeps both: the typing lands in the conflict copy.
    #[tokio::test]
    async fn an_exit_with_a_conflict_open_keeps_both() {
        let (mut screen, vault, tx, _rx, _dir) = screen_on_note().await;
        let note = VaultPath::new("n.md");
        changed_outside(&mut screen, &vault, &tx).await;
        assert!(!screen.before_leave(&tx).await);
        screen.on_exit(&tx).await;
        assert_eq!(vault.get_note_text(&note).await.unwrap(), "outside");
        assert_eq!(
            vault.get_note_text(&note.conflict_copy()).await.unwrap(),
            "xhi"
        );
    }

    /// The same for a gone note: the copy holds the typing, and nothing
    /// writes the note back.
    #[tokio::test]
    async fn an_exit_with_a_gone_note_keeps_the_typing_in_a_copy() {
        let (mut screen, vault, tx, _rx, _dir) = screen_on_note().await;
        let note = VaultPath::new("n.md");
        screen.handle_input(&chr('x'), &tx);
        vault.delete_note(&note).await.unwrap();
        screen.on_exit(&tx).await;
        assert!(!vault.exists(&note).await);
        assert_eq!(
            vault.get_note_text(&note.conflict_copy()).await.unwrap(),
            "xhi"
        );
    }

    /// Discard on a gone note closes it with no save and browses its folder.
    #[tokio::test]
    async fn discard_closes_the_gone_note_and_browses_its_folder() {
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        let note = VaultPath::new("n.md");
        screen.handle_input(&chr('x'), &tx);
        vault.delete_note(&note).await.unwrap();
        save_and_report(&mut screen, &mut rx, &tx).await;
        assert_eq!(
            screen.overlays.active_save_conflict(),
            Some(SaveConflict::Gone)
        );
        while rx.try_recv().is_ok() {}
        screen
            .handle_app_message(AppMessage::ResolveConflict(ConflictChoice::Discard), &tx)
            .await;
        let mut browsed = false;
        while let Ok(m) = rx.try_recv() {
            browsed |= matches!(m, AppMessage::OpenScreen(ScreenEvent::OpenBrowse(..)));
        }
        assert!(browsed);
        assert!(screen.session.path().is_root_or_empty());
        screen.on_exit(&tx).await;
        assert!(!vault.exists(&note).await);
    }

    /// The TUI flushes before it deletes the open note: the typing is on
    /// disk before the delete, and nothing writes the note after it.
    #[tokio::test]
    async fn deleting_the_open_dirty_note_does_not_recreate_it() {
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        let note = VaultPath::new("n.md");
        screen.handle_input(&chr('x'), &tx);
        screen
            .handle_file_op(FileOp::ShowDelete(note.clone()), &tx)
            .await;
        assert_eq!(
            vault.get_note_text(&note).await.unwrap(),
            "xhi",
            "flushed before the delete"
        );
        assert!(screen.overlays.is_open(), "the delete dialog opens");
        screen.handle_input(&key_event(ratatui::crossterm::event::KeyCode::Enter), &tx);
        pump_until(&mut screen, &mut rx, &tx, |e| {
            matches!(e, AppMessage::FileOp(FileOp::Deleted(_)))
        })
        .await;
        assert_eq!(screen.overlays.active_save_conflict(), None);
        assert_eq!(screen.session.conflict(), None);
        screen.on_exit(&tx).await;
        assert!(!vault.exists(&note).await, "nothing recreates the note");
    }

    /// A rename of the open note, or of a folder holding it, saves first.
    /// A conflict stops it: the conflict dialog opens instead of the rename
    /// dialog, and the typing and the conflict stay.
    #[tokio::test]
    async fn a_conflict_stops_a_rename_of_the_open_note() {
        let (mut screen, vault, tx, _rx, _dir) = screen_on_note().await;
        let nested = VaultPath::new("sub/m.md");
        vault.create_note(&nested, "hi").await.unwrap();
        // The open note itself, then a folder holding the open note.
        for (open, target) in [
            (VaultPath::new("n.md"), VaultPath::new("n.md")),
            (nested.clone(), VaultPath::new("sub")),
        ] {
            screen.open_path(open.clone(), None, &tx).await;
            screen.handle_input(&chr('x'), &tx);
            vault.save_note(&open, "outside").await.unwrap();
            screen
                .handle_file_op(FileOp::ShowRename(target.clone()), &tx)
                .await;
            assert_eq!(
                screen.overlays.active_save_conflict(),
                Some(SaveConflict::Changed),
                "{target}"
            );
            assert_eq!(screen.overlays.parked_kind(), None, "no rename dialog");
            assert_eq!(screen.session.conflict(), Some(SaveConflict::Changed));
            assert_eq!(screen.session.path(), &open);
            assert_eq!(screen.panels.editor().unwrap().get_text(), "xhi");
            assert_eq!(vault.get_note_text(&open).await.unwrap(), "outside");
            // Settle it so the next round can switch notes.
            screen
                .handle_app_message(AppMessage::ResolveConflict(ConflictChoice::Reload), &tx)
                .await;
        }
    }

    /// With no conflict, the flush before a rename writes the typing and the
    /// rename dialog opens.
    #[tokio::test]
    async fn a_rename_of_the_open_dirty_note_saves_first() {
        let (mut screen, vault, tx, _rx, _dir) = screen_on_note().await;
        let note = VaultPath::new("n.md");
        screen.handle_input(&chr('x'), &tx);
        screen
            .handle_file_op(FileOp::ShowRename(note.clone()), &tx)
            .await;
        assert_eq!(vault.get_note_text(&note).await.unwrap(), "xhi");
        assert!(screen.overlays.is_open(), "the rename dialog opens");
        assert_eq!(screen.overlays.active_save_conflict(), None);
        assert!(!screen.panels.editor().unwrap().is_dirty());
    }

    /// A save that fails for another reason than a conflict says so in the
    /// footer.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_save_flashes_its_error() {
        use std::os::unix::fs::PermissionsExt;
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        screen.handle_input(&chr('x'), &tx);
        let file = vault.workspace_path().join("n.md").into_path_buf();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
        save_and_report(&mut screen, &mut rx, &tx).await;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let flash = screen.footer.flash_text().unwrap_or_default().to_string();
        assert!(flash.starts_with("Save failed"), "{flash:?}");
        assert_eq!(screen.overlays.active_save_conflict(), None);
        assert!(screen.panels.editor().unwrap().is_dirty());
    }

    /// A note that is not there (the create dialog) never takes the open
    /// note's text: the session keeps naming the note the editor holds, so
    /// its saves still write it and no `Gone` conflict opens for a note
    /// whose text was never loaded.
    #[tokio::test]
    async fn a_missing_note_open_keeps_saving_the_open_note() {
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        let missing = VaultPath::new("missing.md");
        screen.open_path(missing.clone(), None, &tx).await;
        assert!(screen.overlays.is_open(), "the create dialog opens");
        screen.dismiss_overlay();
        assert_eq!(screen.session.path(), &VaultPath::new("n.md"));
        screen.handle_input(&chr('x'), &tx);
        save_and_report(&mut screen, &mut rx, &tx).await;
        assert_eq!(screen.overlays.active_save_conflict(), None);
        assert_eq!(
            vault.get_note_text(&VaultPath::new("n.md")).await.unwrap(),
            "xhi"
        );
        assert!(!vault.exists(&missing).await);
    }

    /// Feed channel events through the screen until `done` has seen what it
    /// waits for (each event is offered to `done` before it is handled).
    async fn pump_until(
        screen: &mut EditorScreen,
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>,
        tx: &AppTx,
        mut done: impl FnMut(&AppMessage) -> bool,
    ) {
        let mut finished = false;
        while !finished {
            let evt = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
                .await
                .expect("timely event")
                .expect("open channel");
            finished = done(&evt);
            screen.handle_app_message(evt, tx).await;
        }
    }

    /// Spec: a set through the dialog lands in the file, and the editor's
    /// buffer reloads to the file's text, clean.
    #[tokio::test]
    async fn properties_dialog_set_reloads_the_editor_buffer() {
        use ratatui::crossterm::event::KeyCode;
        let (mut screen, vault, tx, mut rx, _dir) = screen_on_note().await;
        let path = VaultPath::new("n.md");
        screen
            .handle_file_op(FileOp::ShowProperties(path.clone()), &tx)
            .await;
        assert!(screen.overlays.is_open());
        pump_until(&mut screen, &mut rx, &tx, |e| {
            matches!(
                e,
                AppMessage::OverlayData(OverlayData::PropertiesLoaded { .. })
            )
        })
        .await;
        screen.handle_input(&chr('a'), &tx);
        for c in "priority".chars() {
            screen.handle_input(&chr(c), &tx);
        }
        screen.handle_input(&key_event(KeyCode::Tab), &tx);
        screen.handle_input(&key_event(KeyCode::Tab), &tx);
        screen.handle_input(&chr('2'), &tx);
        screen.handle_input(&key_event(KeyCode::Enter), &tx);
        let (mut reloaded, mut written) = (false, false);
        pump_until(&mut screen, &mut rx, &tx, |e| {
            match e {
                AppMessage::NoteReloadFromDisk(_) => reloaded = true,
                AppMessage::OverlayData(OverlayData::PropertyWritten { result, .. }) => {
                    assert!(result.is_ok(), "{result:?}");
                    written = true;
                }
                _ => {}
            }
            reloaded && written
        })
        .await;
        let text = vault.get_note_text(&path).await.unwrap();
        assert_eq!(
            vault.get_property(&path, "priority").await.unwrap(),
            Some(Some(kimun_core::note::PropertyValue::Number(2.0)))
        );
        let ed = screen.panels.editor().unwrap();
        assert_eq!(ed.get_text(), text);
        assert!(!ed.is_dirty());
    }

    #[tokio::test]
    async fn properties_open_flushes_dirty_buffer() {
        let (mut screen, vault, tx, _rx, _dir) = screen_on_note().await;
        // `set_text` loads the buffer clean; a typed key makes a real edit.
        assert_eq!(screen.panels.focused(), PanelKind::Editor);
        screen.handle_input(&chr('x'), &tx);
        assert!(
            screen.panels.editor().unwrap().is_dirty(),
            "precondition: unsaved edit"
        );
        screen
            .handle_file_op(FileOp::ShowProperties(VaultPath::new("n.md")), &tx)
            .await;
        assert_eq!(
            vault.get_note_text(&VaultPath::new("n.md")).await.unwrap(),
            "xhi"
        );
        assert!(screen.overlays.is_open(), "dialog opened after a good save");
    }

    fn key_event(code: ratatui::crossterm::event::KeyCode) -> InputEvent {
        use ratatui::crossterm::event::{KeyEvent, KeyModifiers};
        InputEvent::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn ctrl_key(c: char) -> InputEvent {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        InputEvent::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
    }

    fn chr(c: char) -> InputEvent {
        key_event(ratatui::crossterm::event::KeyCode::Char(c))
    }

    /// Ctrl-B (leader) then `o` `f` opens the FILES drawer — the full
    /// sequence fires with no menu drawn and no timeout wait.
    #[tokio::test]
    async fn leader_sequence_opens_drawer_view() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        // Start from a non-Files view so the switch is observable.
        screen.panels.open_drawer_view(DrawerView::Tags);

        screen.handle_input(&ctrl_key('b'), &tx);
        assert!(screen.leader.is_pending());
        screen.handle_input(&chr('o'), &tx);
        screen.handle_input(&chr('f'), &tx);

        assert!(!screen.leader.is_pending());
        assert_eq!(screen.panels.active_drawer_view(), DrawerView::Files);
        assert_eq!(screen.panels.focused(), PanelKind::Drawer);
    }

    /// `<leader> t b` while the find bar holds input must not touch the note.
    /// The chord tier already loses `ApplyText` to a claim (`apply_claim`);
    /// the leader route is the only other way to formatting and has to obey
    /// the same rule, or "Bold while typing a find pattern" comes back.
    #[tokio::test]
    async fn leader_formatting_yields_to_the_find_bar() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text("plain".to_string());
        screen.run_op(EditorOp::FindInBuffer, &tx);
        assert_eq!(
            screen.panels.editor().unwrap().claim(),
            crate::logic::editor::claim::EditorClaim::FindBar
        );

        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('t'), &tx);
        screen.handle_input(&chr('b'), &tx);

        assert!(!screen.leader.is_pending());
        let text = screen.panels.editor().unwrap().get_text();
        assert!(
            !text.contains("**"),
            "the note was formatted under a claim: {text:?}"
        );
    }

    /// The positive case, so the test above proves the guard and not a broken
    /// leader route: with no claim, `<leader> t b` inserts the bold pair.
    #[tokio::test]
    async fn leader_formatting_applies_with_the_editor_focused() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text("plain".to_string());

        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('t'), &tx);
        screen.handle_input(&chr('b'), &tx);

        let text = screen.panels.editor().unwrap().get_text();
        assert!(text.contains("**"), "no bold marker was inserted: {text:?}");
    }

    /// Opening the FILES drawer points the sidebar at the current note's
    /// directory, not the stale dir it was last left on.
    #[tokio::test]
    async fn opening_files_drawer_reveals_current_note_dir() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen
            .session
            .set_path(VaultPath::new("projects").append(&VaultPath::note_path_from("plan")));
        // Sidebar left on an unrelated directory, drawer hidden.
        screen
            .panels
            .sidebar_mut()
            .navigate(VaultPath::new("other"), &tx);
        screen.panels.hide(PanelKind::Drawer);

        screen.open_drawer_view(DrawerView::Files, &tx);

        assert!(
            screen
                .panels
                .sidebar()
                .current_dir()
                .is_like(&VaultPath::new("projects"))
        );
    }

    /// The `[+]` menu request opens the menu overlay.
    #[tokio::test]
    async fn a_new_menu_request_opens_the_menu() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        assert!(!screen.overlays.is_open());
        screen
            .handle_file_op(
                FileOp::ShowNewMenu {
                    base: VaultPath::root(),
                },
                &tx,
            )
            .await;
        assert!(screen.overlays.is_open());
    }

    /// A new directory opens nothing, so with FILES showing, the browser is
    /// taken to it (its parent shown, its row selected): nested names too.
    #[tokio::test]
    async fn a_created_directory_is_revealed_in_the_open_file_browser() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.open_drawer_view(DrawerView::Files, &tx);
        let nested = VaultPath::new("projects/archive");
        vault.create_directory(&nested).await.unwrap();

        screen
            .handle_file_op(FileOp::Created(nested.clone()), &tx)
            .await;

        assert!(
            screen
                .panels
                .sidebar()
                .current_dir()
                .is_like(&VaultPath::new("projects"))
        );
    }

    /// With FILES hidden nothing is pulled into view: the browser stays where
    /// the user left it.
    #[tokio::test]
    async fn a_created_directory_leaves_a_hidden_file_browser_alone() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.panels.hide(PanelKind::Drawer);
        let before = screen.panels.sidebar().current_dir().clone();
        let nested = VaultPath::new("elsewhere/new");
        vault.create_directory(&nested).await.unwrap();

        screen.handle_file_op(FileOp::Created(nested), &tx).await;

        assert_eq!(screen.panels.sidebar().current_dir(), &before);
    }

    /// With FILES already open but browsed elsewhere, the open-file-browser
    /// shortcut is the "where is my note" gesture: it re-reveals the current
    /// note's directory.
    #[tokio::test]
    async fn file_browser_shortcut_rereveals_note_dir_when_already_open() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen
            .session
            .set_path(VaultPath::new("projects").append(&VaultPath::note_path_from("plan")));
        screen.open_drawer_view(DrawerView::Files, &tx);
        // User browses away while FILES stays open.
        screen
            .panels
            .sidebar_mut()
            .navigate(VaultPath::new("other"), &tx);

        screen.handle_input(&ctrl_key('e'), &tx);

        assert!(
            screen
                .panels
                .sidebar()
                .current_dir()
                .is_like(&VaultPath::new("projects"))
        );
    }

    /// The gateway works mid-typing: with the editor focused, Ctrl-B arms
    /// the sequence and the next chars are consumed, not inserted.
    #[tokio::test]
    async fn leader_consumes_keys_while_editor_focused() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen.panels.editor_mut().unwrap().set_text(String::new());
        assert_eq!(screen.panels.focused(), PanelKind::Editor);

        screen.handle_input(&ctrl_key('b'), &tx);
        assert!(screen.leader.is_pending());
        // 'w' is a group key; it must not land in the buffer.
        screen.handle_input(&chr('w'), &tx);
        screen.handle_input(&chr('z'), &tx); // zen: hides the drawer
        assert_eq!(screen.panels.editor().unwrap().get_text(), "");
        assert!(!screen.panels.is_visible(PanelKind::Drawer));
    }

    /// Esc cancels a pending sequence and returns focus to the editor.
    #[tokio::test]
    async fn leader_esc_cancels_and_focuses_editor() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen.panels.focus(PanelKind::Rail);
        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('f'), &tx);
        screen.handle_input(&key_event(ratatui::crossterm::event::KeyCode::Esc), &tx);

        assert!(!screen.leader.is_pending());
        assert_eq!(screen.panels.focused(), PanelKind::Editor);
    }

    /// Drain `rx` until an event matching `pred` arrives, or time out.
    async fn wait_for(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>,
        pred: impl Fn(&AppMessage) -> bool,
    ) -> AppMessage {
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let e = rx.recv().await.expect("channel open");
                if pred(&e) {
                    break e;
                }
            }
        })
        .await
        .expect("expected event")
    }

    /// Leader `f p` opens the pinned-notes dialog (a plain overlay open, same
    /// door as every other leader-triggered dialog).
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_f_p_opens_the_pinned_notes_dialog() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('f'), &tx);
        screen.handle_input(&chr('p'), &tx);
        assert!(screen.overlays.is_open());
        assert_eq!(
            screen.overlays.active_kind(),
            Some(crate::components::overlay::OverlayKind::Dialog)
        );
    }

    /// A clip that ends while a dialog is open leaves that dialog and its
    /// text alone: no open, no notice, a flash only.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_clip_finishing_under_a_dialog_keeps_the_dialog() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let note = VaultPath::new("clipped.md");
        vault.create_note(&note, "hi").await.unwrap();
        screen.present_overlay(Box::new(ActiveDialog::info("T", "H", "typing")));
        screen
            .on_clip_finished("Saved clipped.".into(), true, Some(note.clone()), &tx)
            .await;
        assert_eq!(
            screen.overlays.active_kind(),
            Some(crate::components::overlay::OverlayKind::Dialog)
        );
        assert!(screen.session.path() != &note, "the note must not open");
        assert_eq!(screen.footer.flash_text(), Some("Saved clipped."));
        assert!(rx.try_recv().is_err());
    }

    /// With no dialog open, a plain clip opens its note; a notice-worthy
    /// result shows a dialog that holds the whole text.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_clip_finishing_with_no_dialog_opens_or_shows_a_notice() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let note = VaultPath::new("clipped.md");
        vault.create_note(&note, "hi").await.unwrap();
        screen
            .on_clip_finished("Saved.".into(), false, Some(note.clone()), &tx)
            .await;
        assert!(!screen.overlays.is_open());
        assert_eq!(screen.session.path(), &note);
        screen
            .on_clip_finished("The page timed out.".into(), true, None, &tx)
            .await;
        assert!(screen.overlays.is_open());
    }

    /// Leader `m p` pins the open note, flashing its 1-based position, then
    /// unpins it on the second press.
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_m_p_toggles_the_pin_and_flashes() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let note = VaultPath::new("plan.md");
        vault.create_note(&note, "hi").await.unwrap();
        screen.session.set_path(note.clone());

        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('p'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppMessage::FlashMessage(m) if m == "pinned as 1 of 9"),
            "{e:?}"
        );
        // list_pinned_notes returns canonical, vault-absolute paths.
        assert_eq!(
            vault.list_pinned_notes().await.unwrap(),
            vec![VaultPath::new("/plan.md")]
        );

        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('p'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppMessage::FlashMessage(m) if m == "unpinned"),
            "{e:?}"
        );
        assert!(vault.list_pinned_notes().await.unwrap().is_empty());
    }

    /// A tenth pin is refused with a message telling the user what to do —
    /// the cap is what guarantees every pinned note keeps a digit shortcut.
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_m_p_refuses_a_tenth_pin() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for i in 0..kimun_core::PINNED_NOTES_CAP {
            let n = VaultPath::new(format!("n{i}.md"));
            vault.create_note(&n, "hi").await.unwrap();
            vault.toggle_pinned_note(&n).await.unwrap();
        }
        let extra = VaultPath::new("extra.md");
        vault.create_note(&extra, "hi").await.unwrap();
        screen.session.set_path(extra);
        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('p'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppMessage::FlashMessage(m) if m == "already 9 pinned — unpin one first"),
            "{e:?}"
        );
    }

    /// The open path can name a note that is no longer on disk — removed
    /// in another terminal, or a create dialog dismissed with the path left
    /// set. Pinning it would only store a pin born "missing", so it flashes.
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_m_p_on_a_missing_note_flashes() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.session.set_path(VaultPath::new("gone.md"));
        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('p'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppMessage::FlashMessage(m) if m == "note not found: gone.md"),
            "{e:?}"
        );
        assert!(vault.list_pinned_notes().await.unwrap().is_empty());
    }

    /// Every "+this note" action shares one definition of "this note": with
    /// the Ask workspace up, `m c` refuses exactly as `m p` does, instead of
    /// copying a wikilink to the note the user is no longer looking at.
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_m_c_with_ask_shown_flashes_like_m_p() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let note = VaultPath::new("plan.md");
        vault.create_note(&note, "hi").await.unwrap();
        screen.session.set_path(note);
        screen.open_drawer_view(DrawerView::Ask, &tx);

        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('c'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppMessage::FlashMessage(m) if m == "no note open"),
            "{e:?}"
        );
    }

    /// Toggling with no note open (the screen starts on the vault root, which
    /// is not a note) flashes rather than doing nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_m_p_with_no_note_open_flashes() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        // test_screen opens on VaultPath::root(), which is not a note.
        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('p'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppMessage::FlashMessage(m) if m == "no note open"),
            "{e:?}"
        );
    }

    /// The attachment view counts as "no note open" even though `self.path`
    /// is set (to the attachment's path, itself never a note).
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_m_p_with_attachment_shown_flashes() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        vault
            .save_attachment(&VaultPath::new("assets/diagram.png"), &[1, 2, 3])
            .await
            .unwrap();
        screen
            .try_open_attachment(VaultPath::new("assets/diagram.png"), &tx)
            .await;
        assert!(screen.panels.is_showing_attachment());

        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('p'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppMessage::FlashMessage(m) if m == "no note open"),
            "{e:?}"
        );
    }

    /// An OUTLINE row left over from a note, entered while an attachment is
    /// shown: says why nothing moved, and the list empties to match.
    #[tokio::test(flavor = "multi_thread")]
    async fn jumping_from_the_outline_with_an_attachment_shown_flashes() {
        use crate::logic::nav::HeadingTarget;
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let note = VaultPath::note_path_from("alpha");
        vault.create_note(&note, "# Alpha\n").await.unwrap();
        screen.open_path(note, None, &tx).await;
        screen.open_drawer_view(DrawerView::Outline, &tx);
        assert_eq!(screen.panels.outline_mut().headings_for_test(), ["Alpha"]);
        vault
            .save_attachment(&VaultPath::new("assets/diagram.png"), &[1, 2, 3])
            .await
            .unwrap();
        screen
            .try_open_attachment(VaultPath::new("assets/diagram.png"), &tx)
            .await;

        let jump = AppMessage::JumpToHeading(HeadingTarget {
            text: "Alpha".to_string(),
            occurrence: 0,
            count: 1,
            line: 0,
        });
        screen.handle_app_message(jump, &tx).await;
        assert_eq!(screen.footer.flash_text(), Some("no note open"));
        assert!(screen.panels.outline_mut().headings_for_test().is_empty());
    }

    /// The Ask workspace counts as "no note open" even though `self.path`
    /// still names the note that was open before switching to Ask — the
    /// editor area is not showing it.
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_m_p_with_ask_shown_flashes() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let note = VaultPath::new("plan.md");
        vault.create_note(&note, "hi").await.unwrap();
        screen.session.set_path(note);
        screen.open_drawer_view(DrawerView::Ask, &tx);
        assert!(screen.panels.is_showing_ask());

        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('m'), &tx);
        screen.handle_input(&chr('p'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppMessage::FlashMessage(m) if m == "no note open"),
            "{e:?}"
        );
    }

    /// Leader digit `2` opens the second pinned note (1-based).
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_digit_opens_the_nth_pinned_note() {
        let (mut screen, vault, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let a = VaultPath::new("a.md");
        let b = VaultPath::new("b.md");
        vault.create_note(&a, "a").await.unwrap();
        vault.create_note(&b, "b").await.unwrap();
        vault.toggle_pinned_note(&a).await.unwrap();
        vault.toggle_pinned_note(&b).await.unwrap();

        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('2'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::OpenPath { .. })).await;
        // list_pinned_notes returns the canonical, vault-absolute form
        // (`/b.md`); is_like compares components only.
        assert!(
            matches!(&e, AppMessage::OpenPath { path, .. } if path.is_like(&b)),
            "{e:?}"
        );
    }

    /// Leader `v r` announces the reindex with the text shared with the GUI
    /// (`LeaderJob::announce`) in the footer, before the job reports.
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_v_r_announces_the_reindex() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('v'), &tx);
        screen.handle_input(&chr('r'), &tx);
        assert_eq!(screen.footer.flash_text(), Some("reindexing…"));
    }

    /// A digit with no pin in that slot flashes instead of failing silently.
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_digit_with_no_such_pin_flashes() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('4'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::FlashMessage(_))).await;
        assert!(
            matches!(&e, AppMessage::FlashMessage(m) if m == "no pinned note 4"),
            "{e:?}"
        );
    }

    /// A pin whose note has vanished from disk flashes — and is kept, never
    /// pruned, since only an explicit unpin removes it.
    #[tokio::test(flavor = "multi_thread")]
    async fn leader_digit_to_a_missing_pin_flashes() {
        let (mut screen, vault, _, dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let gone = VaultPath::new("gone.md");
        vault.create_note(&gone, "hi").await.unwrap();
        vault.toggle_pinned_note(&gone).await.unwrap();
        // Vanishes outside kimün after being pinned.
        std::fs::remove_file(dir.path().join("gone.md")).unwrap();
        screen.handle_input(&ctrl_key('b'), &tx);
        screen.handle_input(&chr('1'), &tx);
        let e = wait_for(&mut rx, |e| matches!(e, AppMessage::FlashMessage(_))).await;
        // The flashed path is the canonical form list_pinned_notes returned.
        assert!(
            matches!(&e, AppMessage::FlashMessage(m) if m == "pinned note not found: /gone.md"),
            "{e:?}"
        );
    }

    /// Bare Space never leads — the leader is only the configured gateway.
    /// Space types a space in the editor and never arms the sequence, whatever
    /// panel is focused (rail, a list drawer, or a text-input drawer).
    #[tokio::test]
    async fn space_never_leads() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        // Editor focused: Space must insert a space.
        screen.panels.editor_mut().unwrap().set_text(String::new());
        screen.handle_input(&chr(' '), &tx);
        assert!(!screen.leader.is_pending());
        assert_eq!(screen.panels.editor().unwrap().get_text(), " ");

        // Rail focused: Space must NOT lead.
        screen.panels.focus(PanelKind::Rail);
        screen.handle_input(&chr(' '), &tx);
        assert!(!screen.leader.is_pending());

        // FIND drawer (a text input): Space must NOT lead.
        screen.panels.open_drawer_view(DrawerView::Find);
        screen.panels.focus(PanelKind::Drawer);
        screen.handle_input(&chr(' '), &tx);
        assert!(!screen.leader.is_pending());
    }

    #[tokio::test]
    async fn persist_saved_search_writes_via_core() {
        let (screen, _, _, _dir) = test_screen().await;

        screen.persist_saved_search("t", "#todo").await.unwrap();

        let all = screen.vault.list_saved_searches().await.unwrap();
        assert!(all.iter().any(|s| s.name == "t" && s.query == "#todo"));
    }

    #[tokio::test]
    async fn applying_saved_search_sets_panel_query_and_focuses_it() {
        let (mut screen, _, _, _dir) = test_screen().await;

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.apply_saved_search(
            "<{note}".to_string(),
            "Backlinks (current note)".to_string(),
            &tx,
        );
        assert!(screen.panels.is_visible(PanelKind::Drawer));
        assert_eq!(screen.panels.active_drawer_view(), DrawerView::Find);
        assert_eq!(screen.panels.query().active_query(), "<{note}");
        assert_eq!(screen.panels.focused(), PanelKind::Drawer);
    }

    #[tokio::test]
    async fn saved_search_persisted_repins_panel_breadcrumb() {
        let (mut screen, _, _, _dir) = test_screen().await;

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.apply_saved_search("#todo".to_string(), "todo".to_string(), &tx);
        screen
            .panels
            .query_mut()
            .set_active_query("#todo and #urgent".to_string());

        screen
            .handle_app_message(
                AppMessage::SavedSearch(SavedSearchFlow::Persisted {
                    name: "urgent-todos".to_string(),
                    query: "#todo and #urgent".to_string(),
                    source: SaveSource::QueryPanel,
                }),
                &tx,
            )
            .await;

        assert_eq!(
            screen.panels.query().saved_search_breadcrumb().as_deref(),
            Some("urgent-todos"),
            "a persisted panel-sourced save re-pins the breadcrumb"
        );
    }

    #[tokio::test]
    async fn persisted_note_browser_save_does_not_repin_even_on_equal_query() {
        let (mut screen, _, _, _dir) = test_screen().await;

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.apply_saved_search("#todo".to_string(), "todo".to_string(), &tx);

        // A note-browser-sourced save whose query text happens to equal the
        // panel's live query: source identity, not text equality, decides.
        screen
            .handle_app_message(
                AppMessage::SavedSearch(SavedSearchFlow::Persisted {
                    name: "inbox".to_string(),
                    query: "#todo".to_string(),
                    source: SaveSource::NoteBrowser,
                }),
                &tx,
            )
            .await;

        assert_eq!(
            screen.panels.query().saved_search_breadcrumb().as_deref(),
            Some("todo"),
            "a note-browser save must not steal the panel's provenance"
        );
    }

    #[tokio::test]
    async fn persisted_query_as_name_save_skips_repin() {
        let (mut screen, _, _, _dir) = test_screen().await;

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.apply_saved_search("#todo".to_string(), "todo".to_string(), &tx);

        // The empty-name fallback saved the query under its own text. Pinning
        // that as the breadcrumb name would just echo the query (CONTEXT.md:
        // the breadcrumb is a distinct provenance tag, not the query).
        screen
            .handle_app_message(
                AppMessage::SavedSearch(SavedSearchFlow::Persisted {
                    name: "#todo".to_string(),
                    query: "#todo".to_string(),
                    source: SaveSource::QueryPanel,
                }),
                &tx,
            )
            .await;

        assert_eq!(
            screen.panels.query().saved_search_breadcrumb().as_deref(),
            Some("todo"),
            "a query-as-name save leaves the breadcrumb alone"
        );
    }

    #[tokio::test]
    async fn save_search_confirmed_persists_then_emits_persisted() {
        let (mut screen, vault, _, _dir) = test_screen().await;

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen
            .handle_app_message(
                AppMessage::SavedSearch(SavedSearchFlow::Confirmed {
                    name: "mine".to_string(),
                    query: "#todo".to_string(),
                    source: SaveSource::QueryPanel,
                }),
                &tx,
            )
            .await;

        // The write runs in a spawned task; Persisted arrives only on success.
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                match rx.recv().await {
                    Some(e @ AppMessage::SavedSearch(SavedSearchFlow::Persisted { .. })) => {
                        break e;
                    }
                    Some(_) => continue,
                    None => panic!("channel closed before SavedSearchPersisted"),
                }
            }
        })
        .await
        .expect("SavedSearchPersisted within timeout");

        let AppMessage::SavedSearch(SavedSearchFlow::Persisted {
            name,
            query,
            source,
        }) = event
        else {
            unreachable!()
        };
        assert_eq!((name.as_str(), query.as_str()), ("mine", "#todo"));
        assert_eq!(source, SaveSource::QueryPanel);
        let all = vault.list_saved_searches().await.unwrap();
        assert!(all.iter().any(|s| s.name == "mine" && s.query == "#todo"));
    }

    #[tokio::test]
    async fn save_query_source_carries_panel_provenance() {
        let (mut screen, _, _, _dir) = test_screen().await;

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.apply_saved_search("#todo".to_string(), "todo".to_string(), &tx);

        assert_eq!(
            screen.save_query_source(),
            Some((
                "#todo".to_string(),
                Some("todo".to_string()),
                SaveSource::QueryPanel
            )),
            "the save dialog opens pre-filled with the breadcrumb provenance"
        );
    }

    // The try_save timeout-abort regression tests previously lived here against `await_or_abort`. The
    // logic now lives in `SingleSlotTask::await_with_timeout` and is
    // covered by `single_slot_task_timeout_returns_none_keeps_handle`
    // in `crate::util::single_slot_task`.

    #[tokio::test]
    async fn saved_search_selected_then_close_overlay_keeps_backlinks_focus() {
        use crate::settings::AppSettings;
        use std::sync::RwLock;

        let dir = tempfile::TempDir::new().unwrap();
        let vault = Arc::new(
            NoteVault::new(crate::test_support::vault_config(crate::test_support::sys(
                dir.path(),
            )))
            .await
            .unwrap(),
        );
        let settings: SharedSettings = Arc::new(RwLock::new(AppSettings::default()));
        let mut screen = EditorScreen::new(vault, VaultPath::root(), settings);

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        // Replay the exact sequence the saved-searches modal emits on select.
        screen
            .handle_app_message(
                AppMessage::SavedSearch(SavedSearchFlow::Selected {
                    query: "<{note}".to_string(),
                    name: "Backlinks (current note)".to_string(),
                }),
                &tx,
            )
            .await;
        screen
            .handle_app_message(AppMessage::CloseOverlay, &tx)
            .await;

        assert!(
            screen.panels.focused() == PanelKind::Drawer
                && screen.panels.active_drawer_view() == DrawerView::Find,
            "focus should remain on the FIND drawer after select + close"
        );
        assert!(!screen.overlays.is_open(), "overlay should be closed");
    }

    /// Capture-all guard: while an overlay is open, an opener action
    /// (QuickNote) must NOT replace it. Drives a real QuickNote keypress
    /// through `handle_input` so the guard in the action arm is exercised
    /// end-to-end.
    #[tokio::test]
    async fn opener_action_does_not_replace_open_overlay() {
        use crate::settings::AppSettings;
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        use std::sync::RwLock;

        let dir = tempfile::TempDir::new().unwrap();
        let vault = Arc::new(
            NoteVault::new(crate::test_support::vault_config(crate::test_support::sys(
                dir.path(),
            )))
            .await
            .unwrap(),
        );
        let settings: SharedSettings = Arc::new(RwLock::new(AppSettings::default()));
        let mut screen = EditorScreen::new(vault.clone(), VaultPath::root(), settings.clone());

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        // Force a SavedSearches overlay open and focus it, as if the user had
        // opened it via its action.
        {
            let s = settings.read().unwrap();
            let modal = SavedSearchesModal::new(
                vault.clone(),
                s.key_bindings.clone(),
                s.icons(),
                tx.clone(),
            );
            drop(s);
            screen.overlays.open(Box::new(modal), screen.opener_focus());
        }
        assert_eq!(
            screen.overlays.active_kind(),
            Some(OverlayKind::SavedSearches),
            "precondition: SavedSearches overlay is active"
        );

        // The QuickNote action key (Ctrl+W by default). Assert the binding
        // resolves to QuickNote so this test fails loudly if the default
        // rebinds, rather than silently exercising the wrong path.
        let quick_note_event = KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL);
        {
            let s = settings.read().unwrap();
            let combo = key_event_to_combo(&quick_note_event).expect("Ctrl+W maps to a combo");
            assert_eq!(
                s.key_bindings.get_action(&combo),
                Some(ActionShortcuts::QuickNote),
                "test assumes Ctrl+W is bound to QuickNote"
            );
        }

        screen.handle_input(&InputEvent::Key(quick_note_event), &tx);

        // The guard must have suppressed the open: the SavedSearches overlay
        // is still active, NOT replaced by the QuickNote dialog.
        assert_eq!(
            screen.overlays.active_kind(),
            Some(OverlayKind::SavedSearches),
            "open overlay must not be replaced by a QuickNote opener action"
        );
    }

    /// Focus actions are inert while an overlay owns input: pressing
    /// FocusEditor (Ctrl+L) with a dialog open must not reveal or move the
    /// panels underneath, so closing the dialog leaves the layout unchanged.
    #[tokio::test]
    async fn focus_action_is_noop_while_overlay_open() {
        use crate::settings::AppSettings;
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        use std::sync::RwLock;

        let dir = tempfile::TempDir::new().unwrap();
        let vault = Arc::new(
            NoteVault::new(crate::test_support::vault_config(crate::test_support::sys(
                dir.path(),
            )))
            .await
            .unwrap(),
        );
        let settings: SharedSettings = Arc::new(RwLock::new(AppSettings::default()));
        let mut screen = EditorScreen::new(vault.clone(), VaultPath::root(), settings.clone());

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        // Open a SavedSearches overlay (Query panel starts hidden).
        {
            let s = settings.read().unwrap();
            let modal = SavedSearchesModal::new(
                vault.clone(),
                s.key_bindings.clone(),
                s.icons(),
                tx.clone(),
            );
            drop(s);
            screen.overlays.open(Box::new(modal), screen.opener_focus());
        }
        assert_ne!(screen.panels.active_drawer_view(), DrawerView::Find);
        let focused_before = screen.panels.focused();

        // Ctrl+L (FocusEditor / focus right) must be consumed but do nothing.
        let focus_right = KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL);
        {
            let s = settings.read().unwrap();
            let combo = key_event_to_combo(&focus_right).expect("Ctrl+L maps to a combo");
            assert_eq!(
                s.key_bindings.get_action(&combo),
                Some(ActionShortcuts::FocusEditor),
                "test assumes Ctrl+L is bound to FocusEditor"
            );
        }
        screen.handle_input(&InputEvent::Key(focus_right), &tx);

        assert_eq!(
            screen.panels.focused(),
            focused_before,
            "focus action must not move focus while an overlay is open"
        );
        assert_ne!(
            screen.panels.active_drawer_view(),
            DrawerView::Find,
            "focus action must not switch the drawer view while an overlay is open"
        );
        assert_eq!(
            screen.overlays.active_kind(),
            Some(OverlayKind::SavedSearches),
            "overlay stays active"
        );
    }

    /// Opening the journal while an overlay is up dismisses the overlay, so the
    /// journal note isn't loaded behind it. OpenJournal is now resolved at the
    /// app level into an OpenPath, which lands here in `try_open_path` — that's
    /// the door that must dismiss the overlay.
    #[tokio::test(flavor = "multi_thread")]
    async fn open_journal_dismisses_open_overlay() {
        let vault = crate::test_support::temp_vault("editor-journal").await;
        vault.validate_and_init().await.unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let mut screen = EditorScreen::new(vault.clone(), VaultPath::root(), settings.clone());
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        {
            let s = settings.read().unwrap();
            let modal = SavedSearchesModal::new(
                vault.clone(),
                s.key_bindings.clone(),
                s.icons(),
                tx.clone(),
            );
            drop(s);
            screen.present_overlay(Box::new(modal));
        }
        assert!(screen.overlays.is_open(), "precondition: overlay open");

        let (details, _, _) = vault.journal_entry().await.unwrap();
        screen.try_open_path(details.path, None, &tx).await;

        assert!(
            !screen.overlays.is_open(),
            "opening the journal must dismiss the overlay before loading the note"
        );
    }

    /// Opening an attachment swaps the editor area to the read-only attachment
    /// view: the note editor accessor reports absent, and FollowLink in that
    /// state opens externally rather than touching the (absent) editor.
    #[tokio::test(flavor = "multi_thread")]
    async fn opening_attachment_shows_attachment_view() {
        let vault = crate::test_support::temp_vault("editor-attachment").await;
        vault.validate_and_init().await.unwrap();
        vault
            .save_attachment(&VaultPath::new("assets/diagram.png"), &[1, 2, 3])
            .await
            .unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let mut screen = EditorScreen::new(vault.clone(), VaultPath::root(), settings);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        // Precondition: a note editor is mounted.
        assert!(screen.panels.editor().is_some());

        screen
            .try_open_attachment(VaultPath::new("assets/diagram.png"), &tx)
            .await;

        assert!(
            screen.panels.is_showing_attachment(),
            "the editor area shows the attachment view"
        );
        assert!(
            screen.panels.editor().is_none(),
            "no note editor is mounted while an attachment is shown"
        );
        assert_eq!(
            screen.panels.attachment_path(),
            Some(&VaultPath::new("assets/diagram.png"))
        );

        // Returning to a note swaps the editor area back.
        vault
            .create_note(&VaultPath::new("note.md"), "hi")
            .await
            .unwrap();
        screen.open_path(VaultPath::new("note.md"), None, &tx).await;
        assert!(!screen.panels.is_showing_attachment());
        assert!(screen.panels.editor().is_some());
    }

    #[tokio::test]
    async fn save_query_from_note_browser_opens_save_dialog() {
        use crate::settings::AppSettings;
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        use std::sync::RwLock;

        let dir = tempfile::TempDir::new().unwrap();
        let vault = Arc::new(
            NoteVault::new(crate::test_support::vault_config(crate::test_support::sys(
                dir.path(),
            )))
            .await
            .unwrap(),
        );
        let settings: SharedSettings = Arc::new(RwLock::new(AppSettings::default()));
        let mut screen = EditorScreen::new(vault.clone(), VaultPath::root(), settings.clone());

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        // Open a note browser carrying a query, as if the user typed "#todo".
        {
            let s = settings.read().unwrap();
            let provider = resolving_search_source(vault.clone(), s.current_last_paths(), None);
            let modal = NoteBrowserModal::with_initial_query(
                "Note Browser",
                BrowserScope::Query,
                provider,
                vault.clone(),
                &s,
                tx.clone(),
                "#todo",
            );
            drop(s);
            screen.overlays.open(Box::new(modal), screen.opener_focus());
        }
        assert_eq!(
            screen.overlays.active_kind(),
            Some(OverlayKind::NoteBrowser),
            "precondition: note browser is active with a query"
        );
        assert_eq!(screen.overlays.active_query(), Some("#todo"));

        // Ctrl+D (SaveCurrentQuery) while the note browser is active should
        // replace it with the save-search dialog, sourcing the browser's query.
        let save_event = KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL);
        {
            let s = settings.read().unwrap();
            let combo = key_event_to_combo(&save_event).expect("Ctrl+D maps to a combo");
            assert_eq!(
                s.key_bindings.get_action(&combo),
                Some(ActionShortcuts::SaveCurrentQuery),
                "test assumes Ctrl+D is bound to SaveCurrentQuery"
            );
        }

        screen.handle_input(&InputEvent::Key(save_event), &tx);

        assert_eq!(
            screen.overlays.active_kind(),
            Some(OverlayKind::Dialog),
            "saving from the note browser opens the save-search dialog"
        );
    }

    /// A note that isn't there was never opened: offering to create it must
    /// not also record it as the last note, or the next launch lands on it.
    #[tokio::test]
    async fn opening_a_missing_note_leaves_the_history_alone() {
        use crate::settings::AppSettings;
        use std::sync::RwLock;

        let vault = crate::test_support::temp_vault("editor-missing").await;
        vault
            .create_note(&VaultPath::new("here.md"), "text")
            .await
            .unwrap();
        let history_dir = tempfile::TempDir::new_in(crate::test_tmp::root()).unwrap();
        let settings: SharedSettings = Arc::new(RwLock::new(AppSettings::for_test_workspace(
            "ws",
            vault.workspace_path(),
            crate::test_support::sys(history_dir.path()),
        )));
        let mut screen = EditorScreen::new(vault, VaultPath::root(), settings.clone());
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen.open_path(VaultPath::new("here.md"), None, &tx).await;
        screen
            .open_path(VaultPath::new("missing.md"), None, &tx)
            .await;

        assert_eq!(
            settings.read().unwrap().current_last_paths(),
            vec![VaultPath::new("here.md")]
        );
        assert_eq!(
            screen.overlays.active_kind(),
            Some(OverlayKind::Dialog),
            "the create-note offer still stands for an explicit open"
        );
    }

    /// Renaming the open note keeps it open under the new path (retarget in
    /// place) instead of navigating away, and reloads the buffer clean.
    #[tokio::test(flavor = "multi_thread")]
    async fn renaming_open_note_retargets_in_place() {
        let vault = crate::test_support::temp_vault("editor-rename").await;
        vault.validate_and_init().await.unwrap();
        let from = VaultPath::note_path_from("old");
        vault.create_note(&from, "# Old\n\nbody").await.unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let mut screen = EditorScreen::new(vault.clone(), from.clone(), settings);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.on_enter(&tx).await;

        let to = VaultPath::note_path_from("new");
        vault.rename_note(&from, &to).await.unwrap();
        screen
            .handle_app_message(
                AppMessage::FileOp(FileOp::Renamed {
                    from: from.clone(),
                    to: to.clone(),
                }),
                &tx,
            )
            .await;

        assert_eq!(
            screen.session.path(),
            &to,
            "editor retargets to the new path"
        );
        assert!(
            !screen.panels.editor().unwrap().is_dirty(),
            "reloaded buffer is clean (won't clobber the renamed file)"
        );
    }

    /// A rename of note B rewrites the link in the open note A. A is saved
    /// before the rename and reloaded after it, so it shows the rewritten
    /// link, and a later save of A meets no conflict.
    #[tokio::test]
    async fn renaming_a_linked_note_reloads_the_open_note() {
        let (mut screen, vault, _settings, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let a = VaultPath::new("a.md");
        let b = VaultPath::new("b.md");
        let c = VaultPath::new("c.md");
        vault.create_note(&a, "see [[b]]").await.unwrap();
        vault.create_note(&b, "bee").await.unwrap();
        screen.open_path(a.clone(), None, &tx).await;
        screen.handle_input(&chr('x'), &tx);

        screen
            .handle_file_op(FileOp::ShowRename(b.clone()), &tx)
            .await;
        assert_eq!(
            vault.get_note_text(&a).await.unwrap(),
            "xsee [[b]]",
            "the open note is saved before the rename"
        );
        screen.dismiss_all_overlays();
        vault.rename_note(&b, &c).await.unwrap();
        assert_eq!(vault.get_note_text(&a).await.unwrap(), "xsee [[c]]");
        screen
            .handle_app_message(
                AppMessage::FileOp(FileOp::Renamed {
                    from: b.clone(),
                    to: c.clone(),
                }),
                &tx,
            )
            .await;

        let editor = screen.panels.editor().unwrap();
        assert_eq!(editor.get_text(), "xsee [[c]]");
        assert!(!editor.is_dirty());
        screen.handle_input(&chr('y'), &tx);
        save_and_report(&mut screen, &mut rx, &tx).await;
        assert_eq!(screen.overlays.active_save_conflict(), None);
        assert_eq!(screen.session.conflict(), None);
        assert_eq!(vault.get_note_text(&a).await.unwrap(), "yxsee [[c]]");
    }

    /// The OUTLINE follows the editor buffer, not the file: it catches up
    /// when a save lands (the pause in typing), ignores a failed save, and is
    /// current whenever it is revealed — unsaved headings included.
    #[tokio::test(flavor = "multi_thread")]
    async fn outline_follows_the_buffer_at_save_and_reveal() {
        let vault = crate::test_support::temp_vault("editor-outline-buffer").await;
        vault.validate_and_init().await.unwrap();
        let path = VaultPath::note_path_from("alpha");
        vault.create_note(&path, "# Alpha\n").await.unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let mut screen = EditorScreen::new(vault.clone(), path.clone(), settings);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.on_enter(&tx).await;
        let headings = |screen: &mut EditorScreen| screen.panels.outline_mut().headings_for_test();
        let edit = |screen: &mut EditorScreen, text: &str| {
            let ed = screen.panels.editor_mut().unwrap();
            ed.set_text(text.to_string());
            ed.content_revision()
        };
        let saved = |path: &VaultPath, rev| AppMessage::AutosaveCompleted {
            path: path.clone(),
            saved_revision: rev,
            title: rev.map(|_| "Alpha".to_string()),
            error: None,
            conflict: None,
        };

        screen.open_drawer_view(DrawerView::Outline, &tx);
        assert_eq!(headings(&mut screen), ["Alpha"]);

        // Typing alone does not re-parse; the save landing does.
        let rev = edit(&mut screen, "# Alpha\n## Beta\n");
        assert_eq!(headings(&mut screen), ["Alpha"]);
        screen
            .handle_app_message(saved(&path, Some(rev)), &tx)
            .await;
        assert_eq!(headings(&mut screen), ["Alpha", "Beta"]);

        // A failed save leaves it alone.
        edit(&mut screen, "# Alpha\n## Beta\n## Gamma\n");
        screen.handle_app_message(saved(&path, None), &tx).await;
        assert_eq!(headings(&mut screen), ["Alpha", "Beta"]);

        // Revealing OUTLINE reads the buffer, unsaved headings included.
        screen.open_drawer_view(DrawerView::Files, &tx);
        screen.open_drawer_view(DrawerView::Outline, &tx);
        assert_eq!(headings(&mut screen), ["Alpha", "Beta", "Gamma"]);
    }

    /// Enter on a row whose heading was renamed since the OUTLINE was read:
    /// the cursor stays, the footer says why, and the list catches up.
    #[tokio::test(flavor = "multi_thread")]
    async fn jumping_to_a_stale_outline_row_refreshes_the_outline() {
        use crate::logic::nav::HeadingTarget;
        let vault = crate::test_support::temp_vault("editor-outline-stale").await;
        vault.validate_and_init().await.unwrap();
        let path = VaultPath::note_path_from("alpha");
        vault.create_note(&path, "# Alpha\n## Foo\n").await.unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let mut screen = EditorScreen::new(vault.clone(), path.clone(), settings);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.on_enter(&tx).await;
        screen.open_drawer_view(DrawerView::Outline, &tx);
        assert_eq!(
            screen.panels.outline_mut().headings_for_test(),
            ["Alpha", "Foo"]
        );

        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text("# Alpha\n## Bar\n".to_string());
        let jump = AppMessage::JumpToHeading(HeadingTarget {
            text: "Foo".to_string(),
            occurrence: 0,
            count: 1,
            line: 1,
        });
        screen.handle_app_message(jump, &tx).await;

        assert_eq!(screen.panels.editor().unwrap().view_snapshot().cursor.0, 0);
        assert!(
            screen
                .footer
                .flash_text()
                .is_some_and(|t| t.contains("Foo"))
        );
        assert_eq!(
            screen.panels.outline_mut().headings_for_test(),
            ["Alpha", "Bar"]
        );

        // A live row still jumps.
        let jump = AppMessage::JumpToHeading(HeadingTarget {
            text: "Bar".to_string(),
            occurrence: 0,
            count: 1,
            line: 1,
        });
        screen.handle_app_message(jump, &tx).await;
        assert_eq!(screen.panels.editor().unwrap().view_snapshot().cursor.0, 1);
    }

    /// Opening a note marks its sidebar row; saving it (AutosaveCompleted with a
    /// new title) updates that row's title in place.
    #[tokio::test(flavor = "multi_thread")]
    async fn open_then_save_marks_and_retitles_sidebar_row() {
        let vault = crate::test_support::temp_vault("editor-marksave").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("alpha"), "# Alpha\n\nbody")
            .await
            .unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let path = VaultPath::note_path_from("alpha");
        let mut screen = EditorScreen::new(vault.clone(), path.clone(), settings);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.on_enter(&tx).await;
        for _ in 0..50 {
            screen.panels.sidebar_mut().poll_for_test();
            if !screen.panels.sidebar().is_loading_for_test() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        assert!(
            screen
                .panels
                .sidebar()
                .note_row_is_open_for_test("alpha.md"),
            "the open note's row is marked"
        );

        screen
            .handle_app_message(
                AppMessage::AutosaveCompleted {
                    path: path.clone(),
                    saved_revision: None,
                    title: Some("New First Line".to_string()),
                    error: None,
                    conflict: None,
                },
                &tx,
            )
            .await;

        assert_eq!(
            screen.panels.sidebar().note_row_title_for_test("alpha.md"),
            Some("New First Line".to_string()),
            "the saved note's row title updated in place"
        );
    }

    /// A bracketed paste with the Ask workspace showing and its composer
    /// focused lands in the question box (a pasted URL for `ingest`).
    #[tokio::test]
    async fn a_paste_over_ask_reaches_the_focused_composer() {
        let (mut screen, _vault, tx, _rx, _dir) = screen_on_note().await;
        screen.open_drawer_view(DrawerView::Ask, &tx);
        screen.focus_editor();
        screen.panels.ask_mut().focus_composer();
        let state = screen.handle_input(&InputEvent::Paste("https://example.com/a".into()), &tx);
        assert_eq!(state, EventState::Consumed);
        assert_eq!(
            screen.panels.ask().composer_value(),
            "https://example.com/a"
        );
    }

    /// The note editor keeps the paste when it shows and has focus.
    #[tokio::test]
    async fn a_paste_into_the_focused_note_still_reaches_the_editor() {
        let (mut screen, _vault, tx, _rx, _dir) = screen_on_note().await;
        screen.focus_editor();
        screen.handle_input(&InputEvent::Paste("pasted".into()), &tx);
        assert!(
            screen
                .panels
                .editor()
                .unwrap()
                .get_text()
                .contains("pasted"),
            "the note got the paste"
        );
        assert_eq!(screen.panels.ask().composer_value(), "");
    }

    /// Switching the drawer view Ask → Files → Ask preserves the conversation:
    /// the resident thread panel is never dropped, so its turns are intact on
    /// the way back in (rules 1 & 2, CONTEXT.md: Thread lifetime).
    #[tokio::test]
    async fn ask_drawer_switch_preserves_thread() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        // Enter the Ask workspace and seed a couple of turns.
        screen.open_drawer_view(DrawerView::Ask, &tx);
        assert!(screen.panels.is_showing_ask());
        {
            let panel = screen.panels.ask_mut();
            panel.thread_mut().ask("first?".into());
            panel.thread_mut().ask("second?".into());
        }
        assert_eq!(screen.panels.ask().thread().turns().len(), 2);

        // Switch away: the editor area leaves Ask, but the resident thread
        // panel keeps the conversation.
        screen.open_drawer_view(DrawerView::Files, &tx);
        assert!(!screen.panels.is_showing_ask());
        assert_eq!(screen.panels.ask().thread().turns().len(), 2);

        // Switch back: the same conversation is on screen.
        screen.open_drawer_view(DrawerView::Ask, &tx);
        assert!(screen.panels.is_showing_ask());
        assert_eq!(
            screen.panels.ask().thread().turns().len(),
            2,
            "the conversation survives the round trip"
        );
    }

    /// The `+ask` lint leaf opens the Ask workspace and starts a `Lint wiki`
    /// turn in command mode; with no Ask engine it only opens the workspace.
    #[tokio::test]
    async fn performing_the_lint_step_starts_a_lint_turn() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen.perform_ask_step(AskStep::Lint, &tx);
        assert!(screen.panels.is_showing_ask());
        assert!(
            screen.panels.ask().thread().is_empty(),
            "no engine, no turn"
        );

        screen
            .panels
            .ask_mut()
            .set_engine(Some(crate::test_support::placeholder_ask_engine()));
        screen.perform_ask_step(AskStep::Lint, &tx);
        let turn = screen.panels.ask().thread().selected().expect("a turn");
        assert_eq!(turn.question, "Lint wiki");
        assert_eq!(
            turn.kind,
            crate::ask::TurnKind::Lint(crate::ask::lint::LintMode::Command)
        );
    }

    /// The `+ask` ingest leaf opens the Ask workspace and puts the word in
    /// the question box, with a trailing space. It sends nothing.
    #[tokio::test]
    async fn performing_the_ingest_step_fills_the_question_box() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let _llm = set_up_agent(&screen);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.perform_ask_step(AskStep::Ingest, &tx);
        assert!(screen.panels.is_showing_ask());
        assert_eq!(screen.panels.ask().composer_value(), "ingest ");
        assert!(screen.panels.ask().thread().is_empty());
    }

    /// With Ask open and the Sources view holding the keys, the ingest leaf
    /// moves the keys to the question box, as `a a` does. A draft in the box
    /// is kept, with the word in front of it.
    #[tokio::test]
    async fn the_ingest_step_focuses_the_question_box_and_keeps_a_draft() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let _llm = set_up_agent(&screen);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen.open_drawer_view(DrawerView::Ask, &tx);
        screen
            .panels
            .ask_mut()
            .prefill_composer("https://a.example/x");
        screen.panels.focus(PanelKind::Drawer);
        screen.perform_ask_step(AskStep::Ingest, &tx);
        assert_eq!(screen.panels.focused(), PanelKind::Editor);
        assert!(screen.panels.ask().composer_focused());
        assert_eq!(
            screen.panels.ask().composer_value(),
            "ingest https://a.example/x"
        );
        // A second press does not add the word twice.
        screen.perform_ask_step(AskStep::Ingest, &tx);
        assert_eq!(
            screen.panels.ask().composer_value(),
            "ingest https://a.example/x"
        );
    }

    /// Without an AI provider, the ingest leaf says so, as `a a` does, and
    /// fills nothing.
    #[tokio::test]
    async fn the_ingest_step_without_an_ai_provider_flashes_why() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.perform_ask_step(AskStep::Ingest, &tx);
        let want = availability::ASK_NEEDS_PROVIDER;
        assert!(matches!(
            rx.try_recv(),
            Ok(AppMessage::FlashMessage(m)) if m == want
        ));
        assert_eq!(screen.panels.ask().composer_value(), "");
    }

    /// With no Ask, the composer says why. An `llm.toml` set up after the
    /// screen opened takes effect on the next route into Ask: a broken file
    /// gives its error, a valid one turns Ask on and puts ASK on the rail.
    #[tokio::test]
    async fn the_ask_composer_reason_follows_llm_toml() {
        let (mut screen, _, _, dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        assert_eq!(
            screen.panels.ask().composer_title(),
            availability::ASK_NEEDS_PROVIDER
        );
        assert!(!screen.panels.rail_shows(DrawerView::Ask));

        let path = write_llm_toml(dir.path(), "provider = \"x\"\nmodel = \"m\"\n");
        screen.settings.write().unwrap().llm_path = Some(path.clone());
        screen
            .handle_owned_message(AppMessage::OpenDrawerView(DrawerView::Ask), &tx)
            .await;
        let why = screen.panels.ask().composer_title();
        assert!(why.contains("llm.toml"), "{why}");
        assert!(
            !screen.panels.is_showing_ask(),
            "a broken file opens nothing"
        );
        assert!(!screen.panels.rail_shows(DrawerView::Ask));

        write_llm_toml(dir.path(), VALID_LLM_TOML);
        screen
            .handle_owned_message(AppMessage::OpenDrawerView(DrawerView::Ask), &tx)
            .await;
        assert!(screen.panels.is_showing_ask());
        assert!(screen.panels.ask().has_engine());
        assert!(screen.panels.rail_shows(DrawerView::Ask));
    }

    /// New while a confirmed card runs is refused with the busy message:
    /// clearing the thread would lose the notices of the run.
    #[tokio::test]
    async fn new_while_a_card_runs_is_refused() {
        let (mut screen, _tx, _id, _saved) = screen_with_a_running_ingest_card().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.perform_ask_step(AskStep::New, &tx);
        assert_eq!(screen.panels.ask().thread().turns().len(), 1);
        assert!(matches!(
            rx.try_recv(),
            Ok(AppMessage::FlashMessage(m)) if m == crate::ask::session::BUSY
        ));
    }

    /// An `AskData::AnswerReady` delivered through the screen's real message
    /// pump (`handle_app_message`, the same entry point the app loop uses —
    /// not the coordinator's `handle_data` called directly) must still land on
    /// the thread: it should route through `handle_owned_message`'s
    /// `AppMessage::Ask(data)` arm to `AskCoordinator::handle_data` end to end.
    #[tokio::test]
    async fn ask_answer_ready_reaches_the_thread_via_the_owned_message_path() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen.open_drawer_view(DrawerView::Ask, &tx);
        let id = screen.panels.ask_mut().thread_mut().ask("q?".into());

        screen
            .handle_app_message(
                AppMessage::Ask(crate::logic::message::AskData::AnswerReady {
                    turn_id: id,
                    result: Ok(("the answer".into(), vec![])),
                    actions: None,
                    review: Vec::new(),
                    usage: None,
                    coverage: None,
                }),
                &tx,
            )
            .await;

        let panel = screen.panels.ask_mut();
        let turn = panel.thread().selected().expect("a turn is selected");
        assert!(matches!(turn.status, crate::ask::TurnStatus::Done));
        assert_eq!(turn.answer, "the answer");
    }

    /// A screen in the Ask workspace whose first turn holds an ingest card
    /// that runs: the card saves `sources/page`. The Ask engine never answers.
    async fn screen_with_a_running_ingest_card() -> (EditorScreen, AppTx, u64, VaultPath) {
        use crate::ask::actions::{ActionGroup, ClientStep};
        let (mut screen, _vault, tx, _rx, _dir) = screen_on_note().await;
        std::mem::forget(_dir);
        screen.open_drawer_view(DrawerView::Ask, &tx);
        let panel = screen.panels.ask_mut();
        panel.set_engine(Some(crate::test_support::placeholder_ask_engine()));
        let thread = panel.thread_mut();
        let id = thread.ask_ingest_start("Ingest https://a.example/x".into());
        let group = ActionGroup::client(
            ClientStep::ClipSource {
                url: "https://a.example/x".into(),
            },
            "Save it".into(),
        );
        thread.ingest_card(id, "Confirm".into(), group, true);
        thread.group_mut(id).unwrap().begin().unwrap();
        (screen, tx, id, VaultPath::note_path_from("sources/page"))
    }

    async fn actions_done(
        screen: &mut EditorScreen,
        tx: &AppTx,
        id: u64,
        result: Result<crate::ask::actions::ItemDone, String>,
    ) {
        screen
            .handle_app_message(
                AppMessage::Ask(crate::logic::message::AskData::ActionsDone {
                    turn_id: id,
                    results: vec![(0, result)],
                    record: None,
                }),
                tx,
            )
            .await;
    }

    #[tokio::test]
    async fn a_finished_ingest_card_starts_the_follow_up_through_the_screen() {
        let (mut screen, tx, id, saved) = screen_with_a_running_ingest_card().await;
        let done = crate::ask::actions::ItemDone {
            saved: Some(saved),
            already: false,
            ..Default::default()
        };
        actions_done(&mut screen, &tx, id, Ok(done.clone())).await;
        let turns = screen.panels.ask().thread().turns();
        assert_eq!(turns.len(), 2, "the follow-up starts");
        assert_eq!(turns[1].question, "Ingest page: wiki changes");
        // A second report for the same turn starts nothing more.
        actions_done(&mut screen, &tx, id, Ok(done)).await;
        assert_eq!(screen.panels.ask().thread().turns().len(), 2);
    }

    #[tokio::test]
    async fn a_failed_ingest_card_starts_nothing_through_the_screen() {
        let (mut screen, tx, id, _saved) = screen_with_a_running_ingest_card().await;
        actions_done(&mut screen, &tx, id, Err("page not found".into())).await;
        assert_eq!(screen.panels.ask().thread().turns().len(), 1);
    }

    #[tokio::test]
    async fn a_dismissed_ingest_card_starts_nothing_through_the_screen() {
        use crate::ask::actions::ItemDone;
        let (mut screen, tx, id, saved) = screen_with_a_running_ingest_card().await;
        // Dismissed before it ran: the group is open again, then dismissed.
        {
            let thread = screen.panels.ask_mut().thread_mut();
            let group = thread.group_mut(id).unwrap();
            group.state = crate::ask::actions::GroupState::Open;
            group.dismiss();
            thread.clear_pending_ingest(id);
        }
        actions_done(
            &mut screen,
            &tx,
            id,
            Ok(ItemDone {
                saved: Some(saved),
                already: false,
                ..Default::default()
            }),
        )
        .await;
        assert_eq!(screen.panels.ask().thread().turns().len(), 1);
    }

    /// Opening a note from the browser while the Ask workspace is shown must
    /// swap the editor area to the note (carry-forward: `open_path` calls
    /// `clear_attachment`, which no-ops on Ask, so the stash is the only thing
    /// that gets the note on screen) — and the thread survives to be re-shown.
    #[tokio::test]
    async fn opening_a_note_over_ask_shows_the_note_and_keeps_the_thread() {
        let vault = crate::test_support::temp_vault("editor-ask-open").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("alpha"), "# Alpha\n\nbody")
            .await
            .unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let mut screen = EditorScreen::new(vault, VaultPath::root(), settings);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen.open_drawer_view(DrawerView::Ask, &tx);
        screen
            .panels
            .ask_mut()
            .thread_mut()
            .ask("a question?".into());
        assert!(screen.panels.is_showing_ask());

        // Open a note: the editor area must show it, not the thread.
        screen
            .open_path(VaultPath::note_path_from("alpha"), None, &tx)
            .await;
        assert!(!screen.panels.is_showing_ask(), "the note replaced Ask");
        assert!(screen.panels.editor().is_some(), "the note editor is shown");
        assert_eq!(
            screen.panels.active_drawer_view(),
            DrawerView::Files,
            "the Sources drawer must not linger on a hidden conversation"
        );

        // Re-enter Ask: the resident conversation comes back intact.
        screen.open_drawer_view(DrawerView::Ask, &tx);
        assert_eq!(
            screen.panels.ask().thread().turns().len(),
            1,
            "the thread survived opening the note"
        );
    }

    /// Opening a note while Ask is shown but the drawer was explicitly hidden
    /// must switch the drawer's view to FILES *without* re-revealing it — the
    /// view switch preserves visibility (fold-in #4). Before the fix the
    /// FILES switch went through `open_drawer_view`, which force-showed a
    /// drawer the user had hidden.
    #[tokio::test]
    async fn opening_a_note_over_ask_with_hidden_drawer_keeps_it_hidden() {
        let vault = crate::test_support::temp_vault("editor-ask-hidden-drawer").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("alpha"), "# Alpha\n\nbody")
            .await
            .unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let mut screen = EditorScreen::new(vault, VaultPath::root(), settings);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        // Enter Ask, then hide the drawer while the workspace stays on screen.
        screen.open_drawer_view(DrawerView::Ask, &tx);
        screen.panels.hide(PanelKind::Drawer);
        assert!(!screen.panels.is_visible(PanelKind::Drawer));
        assert!(screen.panels.is_showing_ask());

        // Open a note: Ask leaves the editor area and the drawer view switches
        // to FILES, but the drawer must stay hidden.
        screen
            .open_path(VaultPath::note_path_from("alpha"), None, &tx)
            .await;
        assert!(!screen.panels.is_showing_ask(), "the note replaced Ask");
        assert!(
            !screen.panels.is_visible(PanelKind::Drawer),
            "a hidden drawer must not be force-revealed"
        );
        assert_eq!(
            screen.panels.active_drawer_view(),
            DrawerView::Files,
            "the view switched off Ask to FILES"
        );
    }

    /// Regression for the rail-click toggle bug: before the fix, opening a
    /// note over Ask left the drawer's active view stuck on `Ask` (only the
    /// editor-area content moved), so the next `OpenDrawerView(Ask)` — what a
    /// rail click sends — read as "already showing, toggle it closed"
    /// instead of "reopen it", requiring a second click. Drives the real
    /// `AppMessage::OpenDrawerView` path (not the direct `open_drawer_view`
    /// helper) so this test actually exercises that toggle branch.
    #[tokio::test]
    async fn rail_click_reenters_ask_in_one_click_after_a_note_stashed_it() {
        let vault = crate::test_support::temp_vault("editor-ask-rail-reentry").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("alpha"), "# Alpha\n\nbody")
            .await
            .unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let mut screen = EditorScreen::new(vault, VaultPath::root(), settings);
        let _llm = set_up_agent(&screen);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen
            .handle_app_message(AppMessage::OpenDrawerView(DrawerView::Ask), &tx)
            .await;
        assert!(screen.panels.is_showing_ask());
        screen
            .panels
            .ask_mut()
            .thread_mut()
            .ask("a question?".into());

        screen
            .open_path(VaultPath::note_path_from("alpha"), None, &tx)
            .await;
        assert!(!screen.panels.is_showing_ask());

        // One click — one `OpenDrawerView(Ask)` — must land back on Ask.
        screen
            .handle_app_message(AppMessage::OpenDrawerView(DrawerView::Ask), &tx)
            .await;
        assert!(
            screen.panels.is_showing_ask(),
            "a single reopen must not read as a toggle-off"
        );
        assert_eq!(
            screen.panels.ask().thread().turns().len(),
            1,
            "the thread survived the round trip"
        );
    }

    /// Opening an attachment while the Ask workspace is shown must swap the
    /// editor area to the attachment view (`show_attachment` leaves Ask content
    /// alone, so the stash is the only thing that gets it off screen) — and the
    /// thread survives to be re-shown. Mirrors the open-note-over-Ask case for
    /// the attachment entry point.
    #[tokio::test]
    async fn opening_an_attachment_over_ask_shows_it_and_keeps_the_thread() {
        let vault = crate::test_support::temp_vault("editor-ask-open-att").await;
        vault.validate_and_init().await.unwrap();
        let att_path = VaultPath::new("pic.png");
        vault
            .save_attachment(&att_path, b"\x89PNG\r\n\x1a\n")
            .await
            .unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let mut screen = EditorScreen::new(vault, VaultPath::root(), settings);
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen.open_drawer_view(DrawerView::Ask, &tx);
        screen
            .panels
            .ask_mut()
            .thread_mut()
            .ask("a question?".into());
        assert!(screen.panels.is_showing_ask());

        // Open an attachment: the editor area must show it, not the thread.
        screen.open_attachment(att_path, &tx).await;
        assert!(
            !screen.panels.is_showing_ask(),
            "the attachment replaced Ask"
        );

        // Re-enter Ask: the stashed conversation comes back intact.
        screen.open_drawer_view(DrawerView::Ask, &tx);
        assert_eq!(
            screen.panels.ask().thread().turns().len(),
            1,
            "the thread survived opening the attachment"
        );
    }

    /// Ask engine presence at the screen seam: with no AI provider there is
    /// no Ask engine, so the resident Ask panel's composer is disabled (never a
    /// forever-`Thinking` turn; carry-forward #2).
    #[tokio::test]
    async fn refresh_ask_capability_disables_without_an_engine() {
        let (mut screen, _, _, _dir) = test_screen().await;

        // No `llm.toml` here → no Ask engine → composer disabled.
        screen.ask.refresh_capability(&mut screen.panels);
        assert!(
            !screen.panels.ask().has_engine(),
            "the resident Ask panel has no engine without an AI provider"
        );
        assert!(
            screen.panels.ask().has_vault(),
            "the resident Ask panel gets the vault for the vault context"
        );
    }

    /// An answer that lands while the user is browsing FILES (Ask not shown) is
    /// delivered to the resident thread, not dropped (rule 3).
    #[tokio::test]
    async fn answer_lands_on_the_thread_while_browsing_files() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        screen.open_drawer_view(DrawerView::Ask, &tx);
        let turn_id = screen.panels.ask_mut().thread_mut().ask("q?".into());
        // Leave Ask: the in-flight turn stays on the resident panel.
        screen.open_drawer_view(DrawerView::Files, &tx);
        assert!(!screen.panels.is_showing_ask());

        screen.ask.handle_data(
            &mut screen.panels,
            crate::logic::message::AskData::AnswerReady {
                turn_id,
                result: Ok(("the answer".into(), vec![])),
                actions: None,
                review: Vec::new(),
                usage: None,
                coverage: None,
            },
            &tx,
        );

        let thread = screen.panels.ask().thread();
        let turn = thread.turns().iter().find(|t| t.id == turn_id).unwrap();
        assert!(
            matches!(turn.status, crate::ask::TurnStatus::Done),
            "the answer completed the turn"
        );
    }

    /// ASK's rail entry follows `llm.toml`: hidden without an AI provider,
    /// shown once a valid file is read on a route into Ask.
    #[tokio::test]
    async fn ask_rail_entry_follows_llm_toml() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        assert!(!screen.panels.rail_shows(DrawerView::Ask));
        let _llm = set_up_agent(&screen);
        screen.open_ask_workspace(&tx);
        assert!(screen.panels.rail_shows(DrawerView::Ask));
        assert!(screen.panels.is_showing_ask());
    }

    /// Leader `a a` (`open_ask_workspace`) gates on an AI provider only for
    /// the enter-from-outside path. Once Ask is already showing, the
    /// sibling `a n`/`a y`/`a s`/`a r` actions all work on a degraded
    /// (capability-off) thread, so re-focusing the composer must be
    /// consistent with them rather than flashing the gate message again.
    #[tokio::test]
    async fn ask_focus_skips_the_llm_gate_when_already_showing_ask() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

        let _llm = set_up_agent(&screen);
        screen.open_ask_workspace(&tx);
        assert!(screen.panels.is_showing_ask());

        // Capability drops mid-conversation: the thread stays on screen with
        // the composer merely disabled, never evicted.
        screen.settings.write().unwrap().llm_path = None;

        screen.open_ask_workspace(&tx);
        assert!(screen.panels.is_showing_ask(), "still showing Ask");
        assert_eq!(screen.panels.focused(), PanelKind::Editor);
        assert!(
            rx.try_recv().is_err(),
            "no gate flash while Ask is already showing"
        );
    }

    // ── Following a link with the mouse: the screen's half of the rule ──────
    //
    // `ClickRun` owns which *mouse* events are one gesture and is tested
    // against a real event sequence there. What `track_click` owns is
    // everything the run cannot answer for itself — is this a mouse event, is
    // an overlay in the way, did the press land on the note buffer — and that
    // last one is a hit-test, which is where the frame-counted-as-buffer defect
    // lived.

    /// Lay the screen out by rendering it, so the hit-test reads the rects a
    /// real frame produced rather than defaults.
    fn lay_out(screen: &mut EditorScreen) {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        term.draw(|f| screen.render(f)).unwrap();
    }

    /// The buffer's top-left cell, found by asking the screen's own gate — so
    /// the coordinates cannot drift from the layout the way a literal would.
    fn buffer_origin(screen: &EditorScreen) -> (u16, u16) {
        (0..40u16)
            .flat_map(|row| (0..120u16).map(move |col| (col, row)))
            .find(|(col, row)| screen.panels.is_note_buffer_cell(*col, *row))
            .expect("a laid-out screen always shows the note buffer")
    }

    /// A cell on the frame `PanelSet::render` draws around the editor: the
    /// corner one row above and one column left of the buffer's first cell.
    ///
    /// The assert is the point, not a formality. Deriving the probe from
    /// [`buffer_origin`] means the gate picks where the test looks, so a gate
    /// that answered "the editor column" would slide this probe out of the
    /// column with it and every frame assertion below would hold vacuously.
    /// Focus is the independent witness: `PanelSet::handle_mouse` focuses the
    /// panel whose *column* contains the press, and it is the column, not the
    /// buffer, that this cell has to be inside for the tests to mean anything.
    fn frame_corner(screen: &mut EditorScreen, tx: &AppTx) -> (u16, u16) {
        let (col, row) = buffer_origin(screen);
        let corner = (col - 1, row - 1);
        screen.panels.focus(PanelKind::Drawer);
        screen.handle_input(&press_at(corner.0, corner.1), tx);
        assert_eq!(
            screen.panels.focused(),
            PanelKind::Editor,
            "precondition: the frame is inside the editor column"
        );
        // That probe was a real press. Drop it so the run starts clean.
        screen.clicks.end();
        corner
    }

    use crate::test_support::mouse_down_at as press_at;

    #[tokio::test]
    async fn clicking_props_segment_opens_properties() {
        let (mut screen, _vault, tx, mut rx, _dir) = screen_on_note().await;
        // Land the async property count so the segment renders.
        screen
            .handle_app_message(
                AppMessage::PropertyCountLoaded {
                    path: VaultPath::new("n.md"),
                    count: 0,
                },
                &tx,
            )
            .await;
        lay_out(&mut screen);
        let (col, row) = (0..40u16)
            .flat_map(|r| (0..120u16).map(move |c| (c, r)))
            .find(|(c, r)| screen.footer.target_at(*c, *r) == Some(FooterTarget::Props))
            .expect("props segment laid out");
        while rx.try_recv().is_ok() {}
        screen.handle_input(&press_at(col, row), &tx);
        let mut opened = false;
        while let Ok(evt) = rx.try_recv() {
            opened |= matches!(evt, AppMessage::FileOp(FileOp::ShowProperties(_)));
        }
        assert!(opened);
    }

    /// The `⬆ x available` segment promises the update dialog; a click
    /// delivers it through the same `ShowDialog` flow a manual check uses.
    #[tokio::test]
    async fn clicking_update_segment_opens_update_dialog() {
        let (mut screen, _vault, tx, mut rx, _dir) = screen_on_note().await;
        screen.update = Some(crate::update::UpdateStatus {
            current: "0.1.0".into(),
            latest: "9.9.9".into(),
            route: crate::update::InstallRoute::PackageManager {
                command: Some("cargo install kimun-notes"),
            },
            update_available: true,
            dismissed: false,
        });
        lay_out(&mut screen);
        let (col, row) = (0..40u16)
            .flat_map(|r| (0..120u16).map(move |c| (c, r)))
            .find(|(c, r)| screen.footer.target_at(*c, *r) == Some(FooterTarget::Update))
            .expect("update segment laid out");
        while rx.try_recv().is_ok() {}
        screen.handle_input(&press_at(col, row), &tx);
        let mut shown = false;
        while let Ok(evt) = rx.try_recv() {
            shown |= matches!(evt, AppMessage::Update(UpdateFlow::ShowDialog));
        }
        assert!(shown);
    }

    /// An install asks for the version the user saw: with none known, it says
    /// so and starts no download.
    #[tokio::test]
    async fn apply_without_a_known_update_starts_no_download() {
        let (mut screen, _vault, tx, mut rx, _dir) = screen_on_note().await;
        screen.update = None;
        while rx.try_recv().is_ok() {}
        screen.handle_update(UpdateFlow::Apply, &tx);
        tokio::task::yield_now().await;
        let mut flashes = Vec::new();
        while let Ok(evt) = rx.try_recv() {
            match evt {
                AppMessage::FlashMessage(text) => flashes.push(text),
                AppMessage::Update(UpdateFlow::Applied) => panic!("an install ran"),
                _ => {}
            }
        }
        assert_eq!(flashes, [NO_KNOWN_UPDATE_TEXT]);
    }

    /// `N backlinks` in the footer opens LINKS on its backlinks tab.
    #[tokio::test]
    async fn clicking_backlinks_segment_opens_links() {
        let (mut screen, _vault, tx, _rx, _dir) = screen_on_note().await;
        screen
            .handle_app_message(
                AppMessage::BacklinkCountLoaded {
                    path: VaultPath::new("n.md"),
                    count: 2,
                },
                &tx,
            )
            .await;
        lay_out(&mut screen);
        let (col, row) = (0..40u16)
            .flat_map(|r| (0..120u16).map(move |c| (c, r)))
            .find(|(c, r)| screen.footer.target_at(*c, *r) == Some(FooterTarget::Backlinks))
            .expect("backlinks segment laid out");
        screen.handle_input(&press_at(col, row), &tx);
        assert_eq!(screen.panels.active_drawer_view(), DrawerView::Links);
    }

    /// An open find bar owns presses inside the editor only. The footer is
    /// outside it, so the props segment still opens properties.
    #[tokio::test]
    async fn find_bar_does_not_swallow_footer_clicks() {
        let (mut screen, _vault, tx, mut rx, _dir) = screen_on_note().await;
        screen
            .handle_app_message(
                AppMessage::PropertyCountLoaded {
                    path: VaultPath::new("n.md"),
                    count: 0,
                },
                &tx,
            )
            .await;
        screen.run_op(EditorOp::FindInBuffer, &tx);
        assert_eq!(
            screen.panels.editor().map(|e| e.claim()),
            Some(crate::logic::editor::claim::EditorClaim::FindBar)
        );
        lay_out(&mut screen);
        let (col, row) = (0..40u16)
            .flat_map(|r| (0..120u16).map(move |c| (c, r)))
            .find(|(c, r)| screen.footer.target_at(*c, *r) == Some(FooterTarget::Props))
            .expect("props segment laid out");
        while rx.try_recv().is_ok() {}
        screen.handle_input(&press_at(col, row), &tx);
        let mut opened = false;
        while let Ok(evt) = rx.try_recv() {
            opened |= matches!(evt, AppMessage::FileOp(FileOp::ShowProperties(_)));
        }
        assert!(opened);
    }

    use crate::test_support::mouse_moved_at as moved_at;

    /// A fixed origin, so the tests describe gaps rather than wall-clock time.
    fn at(millis: u64) -> std::time::Instant {
        static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        *ORIGIN.get_or_init(std::time::Instant::now) + std::time::Duration::from_millis(millis)
    }

    /// Outside vim, Down on the last drawn row of the note goes to its end
    /// (spec decision 19), through the screen's own key path.
    #[tokio::test]
    async fn down_on_the_last_row_goes_to_the_note_end() {
        let (mut screen, _vault, tx, _rx, _dir) = screen_on_note().await;
        lay_out(&mut screen);
        assert_eq!(screen.panels.editor().unwrap().cursor_pos(), (0, 0));
        screen.handle_input(&key_event(ratatui::crossterm::event::KeyCode::Down), &tx);
        assert_eq!(screen.panels.editor().unwrap().cursor_pos(), (0, 2));
    }

    #[tokio::test]
    async fn two_presses_on_the_buffer_are_a_double_click() {
        let (mut screen, _, _, _dir) = test_screen().await;
        lay_out(&mut screen);
        let (col, row) = buffer_origin(&screen);

        assert!(!screen.track_click(&press_at(col, row), at(0)));
        assert!(screen.track_click(&press_at(col, row), at(120)));
    }

    /// The gate is not the editor *column*: `PanelSet::render` frames the
    /// component, and a press on that frame never reaches the component's
    /// `handle_mouse`, so the cursor stays where it was. Counting those cells
    /// let two clicks on the `─ Editor` title bar follow whichever link the
    /// cursor was parked on — a note the user never pointed at.
    #[tokio::test]
    async fn a_press_on_the_editor_frame_is_never_half_of_a_double() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        lay_out(&mut screen);
        let (col, row) = frame_corner(&mut screen, &tx);

        assert!(!screen.track_click(&press_at(col, row), at(0)));
        assert!(
            !screen.track_click(&press_at(col, row), at(120)),
            "two clicks on the frame are not a follow"
        );
    }

    /// A frame press does not merely fail to pair — it ends the run, so it
    /// cannot sit unnoticed between two buffer presses and let them pair
    /// across it.
    #[tokio::test]
    async fn a_frame_press_separates_two_buffer_presses() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        lay_out(&mut screen);
        let (frame_col, frame_row) = frame_corner(&mut screen, &tx);
        let (col, row) = buffer_origin(&screen);

        screen.track_click(&press_at(col, row), at(0));
        screen.track_click(&press_at(frame_col, frame_row), at(40));
        assert!(!screen.track_click(&press_at(col, row), at(80)));
    }

    /// Only a press consults the hit-test. Any-event tracking delivers a
    /// `Moved` per cell of travel, including over the frame, and the pointer
    /// crossing the border mid-gesture is not the user doing anything.
    #[tokio::test]
    async fn motion_over_the_frame_does_not_break_a_double() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        lay_out(&mut screen);
        let (frame_col, frame_row) = frame_corner(&mut screen, &tx);
        let (col, row) = buffer_origin(&screen);

        screen.track_click(&press_at(col, row), at(0));
        assert!(!screen.track_click(&moved_at(frame_col, frame_row), at(40)));
        assert!(screen.track_click(&press_at(col, row), at(120)));
    }

    #[tokio::test]
    async fn a_key_between_presses_ends_the_click_run() {
        let (mut screen, _, _, _dir) = test_screen().await;
        lay_out(&mut screen);
        let (col, row) = buffer_origin(&screen);

        screen.track_click(&press_at(col, row), at(0));
        assert!(!screen.track_click(&chr('x'), at(40)));
        assert!(!screen.track_click(&press_at(col, row), at(80)));
    }

    /// An overlay ends the run rather than merely failing to extend it. A modal
    /// is drawn over the editor column and a `SearchList` activates a row on a
    /// click-click of its own; without ending it, those presses stay in the run
    /// and pair with the first one that lands after the overlay closes.
    #[tokio::test]
    async fn an_overlay_ends_the_click_run() {
        let (mut screen, _, _, _dir) = test_screen().await;
        lay_out(&mut screen);
        let (col, row) = buffer_origin(&screen);
        let vault = screen.vault.clone();

        screen.track_click(&press_at(col, row), at(0));
        screen.present_overlay(Box::new(ActiveDialog::create_note(
            VaultPath::note_path_from("x"),
            vault,
            None,
        )));
        assert!(
            !screen.track_click(&press_at(col, row), at(40)),
            "a press under an overlay is the overlay's"
        );
        screen.dismiss_overlay();
        assert!(
            !screen.track_click(&press_at(col, row), at(80)),
            "and neither press survives to pair with the next one"
        );
    }

    /// End to end: the second press of a pair over a wikilink emits the same
    /// `FollowLink` the bound shortcut does. The first press is what placed the
    /// cursor the second one asks about, which is why one path serves both.
    #[tokio::test]
    async fn a_double_click_on_a_wikilink_follows_it() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text("[[target note]]".to_string());
        lay_out(&mut screen);
        // Mid-link, so the exact gutter width the editor renders cannot move
        // the press off the span.
        let (col, row) = buffer_origin(&screen);
        let (col, row) = (col + 6, row);

        screen.handle_input(&press_at(col, row), &tx);
        screen.handle_input(&press_at(col, row), &tx);

        let followed = crate::test_support::drain(&mut rx)
            .into_iter()
            .find_map(|ev| match ev {
                AppMessage::FollowLink { target, kind } => Some((target, kind)),
                _ => None,
            })
            .expect("the double-click emitted no FollowLink");
        assert_eq!(
            followed,
            ("target note".to_string(), LinkSpanKind::WikiLink)
        );
    }

    /// A double-click on a footnote marker opens the peek, and the follow
    /// shortcut in the peek jumps to the definition.
    #[tokio::test]
    async fn follow_shortcut_in_the_peek_jumps_to_the_definition() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text("a [^woz] b\n\n[^woz]: def".to_string());
        lay_out(&mut screen);
        // `a ¹ b`: the press lands on the number.
        let (col, row) = buffer_origin(&screen);
        let (col, row) = (col + 2, row);
        screen.handle_input(&press_at(col, row), &tx);
        screen.handle_input(&press_at(col, row), &tx);
        let editor = screen.panels.editor_mut().unwrap();
        assert!(
            editor.footnote_peek_open(),
            "the double-click opens the peek"
        );

        screen.handle_input(&ctrl_key('u'), &tx);
        let editor = screen.panels.editor_mut().unwrap();
        assert!(!editor.footnote_peek_open());
        assert_eq!(editor.cursor_pos(), (2, 8));
    }

    #[tokio::test]
    async fn a_screen_chord_closes_the_peek() {
        // D6: a key that the screen acts on before the editor closes the
        // peek, as every other key does.
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        open_peek_on_screen(&mut screen, "a [^woz] b\n\n[^woz]: def", &tx);
        screen.handle_input(&ctrl_key('t'), &tx);
        assert!(
            !screen.panels.editor_mut().unwrap().footnote_peek_open(),
            "the drawer toggle closes the peek"
        );

        open_peek_on_screen(&mut screen, "a [^woz] b\n\n[^woz]: def", &tx);
        screen.handle_input(&ctrl_key('b'), &tx);
        assert!(
            !screen.panels.editor_mut().unwrap().footnote_peek_open(),
            "the leader key closes the peek"
        );
    }

    /// Draw the screen and return where `needle` first shows, top to bottom.
    fn find_on_screen(screen: &mut EditorScreen, needle: &str) -> (u16, u16) {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        term.draw(|f| screen.render(f)).unwrap();
        let buf = term.backend().buffer();
        (0..40u16)
            .find_map(|row| {
                let line: Vec<String> = (0..120u16)
                    .map(|x| buf[(x, row)].symbol().to_string())
                    .collect();
                let text: String = line.concat();
                let byte = text.find(needle)?;
                let col = text[..byte].chars().count() as u16;
                Some((col, row))
            })
            .unwrap_or_else(|| panic!("{needle:?} is not on screen"))
    }

    /// Open the footnote peek on the marker of `text`'s first row with a
    /// double-click on its number. The row starts `a ¹`.
    fn open_peek_on_screen(screen: &mut EditorScreen, text: &str, tx: &AppTx) {
        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text(text.to_string());
        lay_out(screen);
        let (col, row) = buffer_origin(screen);
        screen.handle_input(&press_at(col + 2, row), tx);
        screen.handle_input(&press_at(col + 2, row), tx);
        assert!(screen.panels.editor_mut().unwrap().footnote_peek_open());
    }

    fn follow_links(rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppMessage>) -> usize {
        crate::test_support::drain(rx)
            .into_iter()
            .filter(|m| matches!(m, AppMessage::FollowLink { .. }))
            .count()
    }

    /// A Ctrl-click on "Go to definition" jumps and does no more, even when
    /// the definition starts with a link.
    #[tokio::test]
    async fn a_ctrl_click_on_go_to_definition_only_jumps() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        open_peek_on_screen(
            &mut screen,
            "a [^woz] b\n\n[^woz]: [x](https://e.org) tail",
            &tx,
        );
        let (col, row) = find_on_screen(&mut screen, "Go to definition");
        let mut press = press_at(col + 1, row);
        if let InputEvent::Mouse(m) = &mut press {
            m.modifiers = ratatui::crossterm::event::KeyModifiers::CONTROL;
        }
        screen.handle_input(&press, &tx);
        let editor = screen.panels.editor_mut().unwrap();
        assert!(!editor.footnote_peek_open());
        assert_eq!(editor.cursor_pos(), (2, 8));
        assert_eq!(
            follow_links(&mut rx),
            0,
            "the link at the definition is not followed"
        );
    }

    /// A double-click on a link in the peek follows it once and does not
    /// open the peek again.
    #[tokio::test]
    async fn a_double_click_on_a_link_in_the_peek_follows_it_once() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        open_peek_on_screen(
            &mut screen,
            "a [^woz] b\n\n[^woz]: see [xx](https://e.org)",
            &tx,
        );
        let (col, row) = find_on_screen(&mut screen, "xx");
        screen.handle_input(&press_at(col, row), &tx);
        screen.handle_input(&press_at(col, row), &tx);
        assert!(!screen.panels.editor_mut().unwrap().footnote_peek_open());
        assert_eq!(follow_links(&mut rx), 1);
    }

    /// A double-click on "Go to definition" leaves the cursor at the start
    /// of the definition text.
    #[tokio::test]
    async fn a_double_click_on_go_to_definition_lands_on_the_definition_start() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        open_peek_on_screen(&mut screen, "a [^woz] b\n\n[^woz]: definition text", &tx);
        let (col, row) = find_on_screen(&mut screen, "Go to definition");
        screen.handle_input(&press_at(col + 6, row), &tx);
        screen.handle_input(&press_at(col + 6, row), &tx);
        assert_eq!(screen.panels.editor_mut().unwrap().cursor_pos(), (2, 8));
    }

    /// A press on a grid row holds the table reveal. A release over the
    /// status bar never reaches the editor component, but it still ends the
    /// hold, so the table reveals under the cursor (rule 13a).
    #[tokio::test]
    async fn a_release_over_the_status_bar_ends_the_table_hold() {
        use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text("intro\n\n| Name | Role |\n|---|---|\n| Ana | ed |\n\nafter".to_string());
        lay_out(&mut screen);
        let (col, row) = buffer_origin(&screen);
        screen.handle_input(&press_at(col + 3, row + 4), &tx);
        assert_eq!(screen.panels.editor_mut().unwrap().cursor_pos().0, 4);
        lay_out(&mut screen);
        let revealed = |screen: &mut EditorScreen| {
            let mut term =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
            term.draw(|f| screen.render(f)).unwrap();
            let buf = term.backend().buffer();
            (0..40u16).any(|y| {
                let line: String = (0..120u16).map(|x| buf[(x, y)].symbol()).collect();
                line.contains("| Name")
            })
        };
        assert!(!revealed(&mut screen), "the press holds the grid");
        let release = InputEvent::Mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: 0,
            row: 39,
            modifiers: KeyModifiers::NONE,
        });
        screen.handle_input(&release, &tx);
        assert!(revealed(&mut screen), "the release ends the hold");
    }

    /// The follow shortcut on a definition label jumps back to its marker.
    #[tokio::test]
    async fn follow_on_a_definition_label_jumps_back_to_the_marker() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let editor = screen.panels.editor_mut().unwrap();
        editor.set_text("a [^woz] b\n\n[^woz]: def".to_string());
        editor.jump_to_row(2);
        lay_out(&mut screen);
        screen.handle_input(&ctrl_key('u'), &tx);
        assert_eq!(screen.panels.editor_mut().unwrap().cursor_pos(), (0, 2));
    }

    /// A Ctrl+click or an Alt+click on a marker opens the peek in one press.
    #[tokio::test]
    async fn a_ctrl_or_alt_click_on_a_marker_opens_the_peek() {
        use ratatui::crossterm::event::KeyModifiers;
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        for modifiers in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            screen
                .panels
                .editor_mut()
                .unwrap()
                .set_text("a [^woz] b\n\n[^woz]: def".to_string());
            lay_out(&mut screen);
            let (col, row) = buffer_origin(&screen);
            let mut press = press_at(col + 2, row);
            if let InputEvent::Mouse(m) = &mut press {
                m.modifiers = modifiers;
            }
            screen.handle_input(&press, &tx);
            let editor = screen.panels.editor_mut().unwrap();
            assert!(editor.footnote_peek_open(), "{modifiers:?}");
            editor.close_footnote_peek();
        }
    }

    /// Ctrl+click follows in one press: it places the cursor, then follows.
    #[tokio::test]
    async fn a_ctrl_click_on_a_wikilink_follows_it() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text("[[target note]]".to_string());
        lay_out(&mut screen);
        let (col, row) = buffer_origin(&screen);
        let mut press = press_at(col + 6, row);
        if let InputEvent::Mouse(m) = &mut press {
            m.modifiers = ratatui::crossterm::event::KeyModifiers::CONTROL;
        }

        screen.handle_input(&press, &tx);

        let followed = crate::test_support::drain(&mut rx)
            .into_iter()
            .find_map(|ev| match ev {
                AppMessage::FollowLink { target, kind } => Some((target, kind)),
                _ => None,
            })
            .expect("the ctrl+click emitted no FollowLink");
        assert_eq!(
            followed,
            ("target note".to_string(), LinkSpanKind::WikiLink)
        );
    }

    /// The first press only places the cursor. Following on a single click is
    /// the behaviour this replaced: a stray click while reading would navigate.
    #[tokio::test]
    async fn a_single_press_on_a_wikilink_only_places_the_cursor() {
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen
            .panels
            .editor_mut()
            .unwrap()
            .set_text("[[target note]]".to_string());
        lay_out(&mut screen);
        let (col, row) = buffer_origin(&screen);

        screen.handle_input(&press_at(col + 6, row), &tx);

        assert!(
            !crate::test_support::drain(&mut rx)
                .into_iter()
                .any(|ev| matches!(ev, AppMessage::FollowLink { .. })),
            "one click is a cursor placement, not a navigation"
        );
        assert!(
            screen
                .panels
                .editor()
                .unwrap()
                .follow_target_at_cursor()
                .is_some(),
            "but it did land on the link, so the next press has something to follow"
        );
    }

    /// A Ctrl or Alt click on a task box flips it (ADR 0087). A plain click
    /// only places the cursor, so a click to edit the box text stays an edit.
    #[tokio::test]
    async fn a_modifier_click_on_a_task_box_flips_it() {
        use ratatui::crossterm::event::KeyModifiers;
        let (mut screen, _, _, _dir) = test_screen().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        for modifiers in [KeyModifiers::NONE, KeyModifiers::CONTROL, KeyModifiers::ALT] {
            screen
                .panels
                .editor_mut()
                .unwrap()
                .set_text("- [ ] task".to_string());
            lay_out(&mut screen);
            let (col, row) = buffer_origin(&screen);
            let mut press = press_at(col + 3, row);
            if let InputEvent::Mouse(m) = &mut press {
                m.modifiers = modifiers;
            }
            screen.handle_input(&press, &tx);
            let want = if modifiers.is_empty() {
                "- [ ] task"
            } else {
                "- [x] task"
            };
            assert_eq!(
                screen.panels.editor().unwrap().get_text(),
                want,
                "{modifiers:?}"
            );
        }
    }
}

#[cfg(test)]
mod sort_routing_tests {
    use super::*;
    use crate::app_screen::AppScreen;
    use crate::logic::message::SortTarget;
    use crate::logic::sort::SortOrder;
    use crate::logic::sort::SortState;

    async fn make_editor() -> (
        EditorScreen,
        AppTx,
        tokio::sync::mpsc::UnboundedReceiver<AppMessage>,
    ) {
        let vault = crate::test_support::temp_vault("editor-sort").await;
        vault.validate_and_init().await.unwrap();
        let settings = std::sync::Arc::new(std::sync::RwLock::new(
            crate::settings::AppSettings::default(),
        ));
        let screen = EditorScreen::new(vault, VaultPath::root(), settings);
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        (screen, tx, rx)
    }

    /// Render the screen and return the first cell of `text` (its first
    /// char), or `None` when it is not drawn.
    fn find_drawn(screen: &mut EditorScreen, text: &str) -> Option<(u16, u16)> {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        term.draw(|f| screen.render(f)).unwrap();
        crate::test_support::find_text(term.backend().buffer(), text)
    }

    /// Clicking a sort chip opens that list's sort dialog — the mouse's
    /// Ctrl+R — through the same overlay path the key takes.
    #[tokio::test(flavor = "multi_thread")]
    async fn clicking_the_sort_chip_opens_the_sort_dialog() {
        let (mut screen, tx, mut rx) = make_editor().await;
        screen.panels.open_drawer_view(DrawerView::Files);
        let (col, row) = find_drawn(&mut screen, "Name ↑").expect("FILES draws its sort chip");
        let (_, search_row) = find_drawn(&mut screen, " Search").expect("search box drawn");
        assert_eq!(
            row, search_row,
            "the chip sits on the search box, not the header"
        );
        while rx.try_recv().is_ok() {}
        screen.handle_input(&crate::test_support::mouse_down_at(col, row), &tx);
        let mut target = None;
        while let Ok(e) = rx.try_recv() {
            if let AppMessage::OpenSortDialog(t) = e {
                target = Some(t);
            }
        }
        assert_eq!(target, Some(SortTarget::Sidebar));
        screen
            .handle_app_message(AppMessage::OpenSortDialog(SortTarget::Sidebar), &tx)
            .await;
        assert_eq!(screen.overlays.active_kind(), Some(OverlayKind::Dialog));
    }

    fn drawn_buffer(screen: &mut EditorScreen) -> ratatui::buffer::Buffer {
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        term.draw(|f| screen.render(f)).unwrap();
        term.backend().buffer().clone()
    }

    use crate::test_support::mouse_moved_at as moved_to;

    /// The pointer over a click target paints it with the hover style — only
    /// that target — and moving away clears it.
    #[tokio::test(flavor = "multi_thread")]
    async fn hovering_a_click_target_highlights_it() {
        let (mut screen, tx, _rx) = make_editor().await;
        let hover = screen.theme.hover().bg.unwrap();
        let (col, row) = find_drawn(&mut screen, "≡ Commands").unwrap();
        screen.handle_input(&moved_to(col + 2, row), &tx);
        let buf = drawn_buffer(&mut screen);
        assert_eq!(buf[(col, row)].bg, hover, "the whole target lights up");
        assert_eq!(buf[(col + 9, row)].bg, hover);
        assert_ne!(
            buf[(col.saturating_sub(2), row)].bg,
            hover,
            "only the target"
        );

        screen.handle_input(&moved_to(0, 20), &tx);
        let buf = drawn_buffer(&mut screen);
        assert_ne!(buf[(col, row)].bg, hover, "hover follows the pointer");
    }

    /// A modal overlay owns the mouse: a panel target under it must not
    /// light up, while the overlay's own chips do.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_overlay_hides_hover_on_what_it_covers() {
        let (mut screen, tx, _rx) = make_editor().await;
        let hover = screen.theme.hover().bg.unwrap();
        let (col, row) = find_drawn(&mut screen, "≡ Commands").unwrap();
        screen.open_overlay(OverlayOpen::Cheatsheet, &tx);
        screen.handle_input(&moved_to(col + 2, row), &tx);
        let buf = drawn_buffer(&mut screen);
        assert_ne!(buf[(col, row)].bg, hover, "panels are inert under a modal");

        let (ccol, crow) = find_drawn(&mut screen, "[Esc] Close").unwrap();
        // Past the open-gesture guard: a move is not a press, so it is fine.
        screen.handle_input(&moved_to(ccol + 1, crow), &tx);
        let buf = drawn_buffer(&mut screen);
        assert_eq!(buf[(ccol, crow)].bg, hover, "the dialog's chip lights up");
    }

    /// A parse error shares the query box's right edge with the chip; the
    /// chip stays rightmost and its click target matches where it is drawn.
    #[tokio::test(flavor = "multi_thread")]
    async fn sort_chip_stays_clickable_beside_a_parse_error() {
        let (mut screen, tx, mut rx) = make_editor().await;
        screen.panels.open_drawer_view(DrawerView::Find);
        screen
            .handle_app_message(AppMessage::RunTagQuery("x".into()), &tx)
            .await;
        screen
            .panels
            .query_mut()
            .set_active_query(r#"#x "open"#.to_string());
        assert!(
            find_drawn(&mut screen, "⚠").is_some(),
            "error segment drawn"
        );
        let (col, row) = find_drawn(&mut screen, "Title ↑").expect("chip still drawn");
        let (ecol, erow) = find_drawn(&mut screen, "⚠").unwrap();
        assert_eq!(row, erow);
        assert!(col > ecol, "the chip is the rightmost segment");
        while rx.try_recv().is_ok() {}
        screen.handle_input(&crate::test_support::mouse_down_at(col, row), &tx);
        assert!(
            crate::test_support::drain(&mut rx)
                .into_iter()
                .any(|e| matches!(e, AppMessage::OpenSortDialog(SortTarget::Query)))
        );
        // The widest chip, beside free text, leaves the warning room too.
        screen
            .panels
            .query_mut()
            .set_active_query(r#"widget "open"#.to_string());
        let (col, row) = find_drawn(&mut screen, "Relevance").expect("chip drawn");
        let (ecol, erow) = find_drawn(&mut screen, "⚠").expect("error segment drawn");
        assert_eq!(row, erow);
        assert!(col > ecol);
    }

    /// On a narrow terminal the title bar's right side shrinks instead of
    /// squeezing out the note path: the palette door survives as `≡`.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_narrow_title_bar_keeps_room_for_the_path() {
        let (mut screen, _tx, _rx) = make_editor().await;
        screen.settings.write().unwrap().workspace_config =
            Some(crate::settings::workspace_config::WorkspaceConfig::new_empty());
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(24, 20)).unwrap();
        term.draw(|f| screen.render(f)).unwrap();
        let row: String = (0..24u16)
            .map(|x| term.backend().buffer()[(x, 0)].symbol().to_string())
            .collect();
        assert!(
            row.contains("Kimün"),
            "the left side keeps its room: {row:?}"
        );
        assert!(row.contains('≡'), "the palette door stays: {row:?}");
        assert!(
            !row.contains("Commands"),
            "but shrinks to the glyph: {row:?}"
        );
        assert!(
            screen
                .title_targets
                .iter()
                .any(|(_, t)| *t == TitleTarget::Palette)
        );
    }

    use crate::test_support::drain as events;

    /// The Ctrl+K browser shows its sort; clicking it stacks the sort
    /// dialog over the browser, like Ctrl+R there.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_search_browser_sort_label_opens_a_stacked_sort_dialog() {
        let (mut screen, tx, mut rx) = make_editor().await;
        screen.open_overlay(OverlayOpen::SearchBrowser, &tx);
        let (col, row) = find_drawn(&mut screen, "Unsorted").expect("browser shows its sort");
        events(&mut rx);
        screen.handle_input(&crate::test_support::mouse_down_at(col, row), &tx);
        let sent = events(&mut rx);
        assert!(
            sent.iter()
                .any(|e| matches!(e, AppMessage::OpenSortDialog(SortTarget::Browser)))
        );
        screen
            .handle_app_message(AppMessage::OpenSortDialog(SortTarget::Browser), &tx)
            .await;
        assert_eq!(screen.overlays.active_kind(), Some(OverlayKind::Dialog));
        assert_eq!(
            screen.overlays.parked_kind(),
            Some(OverlayKind::NoteBrowser),
            "stacked over the browser, not replacing it"
        );
    }

    /// `[F1] Query syntax` in the Ctrl+K browser — and F1 itself — open the
    /// syntax reference over the browser.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_search_browser_opens_query_syntax_over_itself() {
        use ratatui::crossterm::event::KeyCode;
        let (mut screen, tx, mut rx) = make_editor().await;
        screen.open_overlay(OverlayOpen::SearchBrowser, &tx);
        let (col, row) = find_drawn(&mut screen, "[F1] Query syntax").expect("chip drawn");
        events(&mut rx);
        screen.handle_input(&crate::test_support::mouse_down_at(col, row), &tx);
        assert!(
            events(&mut rx)
                .iter()
                .any(|e| matches!(e, AppMessage::OpenQueryHelp))
        );
        screen
            .handle_app_message(AppMessage::OpenQueryHelp, &tx)
            .await;
        assert_eq!(screen.overlays.active_kind(), Some(OverlayKind::Dialog));
        assert_eq!(
            screen.overlays.parked_kind(),
            Some(OverlayKind::NoteBrowser)
        );

        // The key does the same.
        screen.overlays.close();
        assert_eq!(
            screen.overlays.active_kind(),
            Some(OverlayKind::NoteBrowser)
        );
        screen.handle_input(&key(KeyCode::F(1), false), &tx);
        assert_eq!(
            screen.overlays.parked_kind(),
            Some(OverlayKind::NoteBrowser)
        );
    }

    /// The Ctrl+O finder takes fuzzy names, not the query syntax.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_file_finder_has_no_syntax_chip() {
        let (mut screen, tx, _rx) = make_editor().await;
        screen.open_overlay(OverlayOpen::FileFinder, &tx);
        assert!(find_drawn(&mut screen, "Query syntax").is_none());
        assert!(find_drawn(&mut screen, "[Esc] Close").is_some());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_find_syntax_chip_opens_the_reference() {
        let (mut screen, tx, mut rx) = make_editor().await;
        screen.panels.open_drawer_view(DrawerView::Find);
        let (col, row) = find_drawn(&mut screen, "[F1] Syntax").expect("chip drawn");
        events(&mut rx);
        screen.handle_input(&crate::test_support::mouse_down_at(col, row), &tx);
        assert!(
            events(&mut rx)
                .iter()
                .any(|e| matches!(e, AppMessage::OpenQueryHelp))
        );
        screen
            .handle_app_message(AppMessage::OpenQueryHelp, &tx)
            .await;
        assert_eq!(screen.overlays.active_kind(), Some(OverlayKind::Dialog));
    }

    /// The title bar's `≡ Commands` opens the palette and the workspace
    /// badge opens the switcher.
    #[tokio::test(flavor = "multi_thread")]
    async fn title_bar_targets_open_palette_and_switcher() {
        let (mut screen, tx, _rx) = make_editor().await;
        screen.settings.write().unwrap().workspace_config =
            Some(crate::settings::workspace_config::WorkspaceConfig::new_empty());
        let (col, row) = find_drawn(&mut screen, "≡ Commands").expect("palette button drawn");
        screen.handle_input(&crate::test_support::mouse_down_at(col, row), &tx);
        assert_eq!(
            screen.overlays.active_kind(),
            Some(OverlayKind::CommandPalette)
        );
        screen.overlays.close_all();

        find_drawn(&mut screen, "≡");
        let (col, row) = (0..120u16)
            .map(|c| (c, 0u16))
            .find(|&(c, r)| screen.title_target_at(c, r) == Some(TitleTarget::Workspace))
            .expect("workspace badge is a target");
        screen.handle_input(&crate::test_support::mouse_down_at(col, row), &tx);
        assert_eq!(screen.overlays.active_kind(), Some(OverlayKind::Dialog));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn find_shows_a_sort_chip_only_while_querying() {
        let (mut screen, tx, mut rx) = make_editor().await;
        screen.panels.open_drawer_view(DrawerView::Find);
        assert!(
            find_drawn(&mut screen, "Title ↑").is_none(),
            "nothing to sort yet"
        );
        screen
            .handle_app_message(AppMessage::RunTagQuery("x".into()), &tx)
            .await;
        let (col, row) = find_drawn(&mut screen, "Title ↑").expect("a running query is sortable");
        let (_, query_row) = find_drawn(&mut screen, " Query").expect("query box drawn");
        assert_eq!(row, query_row, "the chip sits on the query box");
        while rx.try_recv().is_ok() {}
        screen.handle_input(&crate::test_support::mouse_down_at(col, row), &tx);
        assert!(
            crate::test_support::drain(&mut rx)
                .into_iter()
                .any(|e| matches!(e, AppMessage::OpenSortDialog(SortTarget::Query)))
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sort_save_default_persists_to_settings() {
        let (mut screen, tx, _rx) = make_editor().await;
        screen
            .handle_app_message(
                AppMessage::SortChanged {
                    target: SortTarget::Sidebar,
                    state: SortState {
                        field: SortField::Title,
                        order: SortOrder::Descending,
                        group_dirs: Some(true),
                    },
                    persist: true,
                },
                &tx,
            )
            .await;
        let s = screen.settings.read().unwrap();
        assert_eq!(
            s.default_sort_field,
            crate::settings::SortFieldSetting::Title
        );
        assert_eq!(
            s.default_sort_order,
            crate::settings::SortOrderSetting::Descending
        );
        assert!(s.group_directories);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sort_save_default_journal_dir_writes_journal_settings() {
        let (mut screen, tx, _rx) = make_editor().await;
        // Point the sidebar at the journal directory (current_dir set synchronously).
        let journal = screen.vault.journal_path().clone();
        screen.panels.sidebar_mut().navigate(journal, &tx);

        screen
            .handle_app_message(
                AppMessage::SortChanged {
                    target: SortTarget::Sidebar,
                    state: SortState {
                        field: SortField::Title,
                        order: SortOrder::Ascending,
                        group_dirs: Some(false),
                    },
                    persist: true,
                },
                &tx,
            )
            .await;

        let s = screen.settings.read().unwrap();
        assert_eq!(
            s.journal_sort_field,
            crate::settings::SortFieldSetting::Title
        );
        assert_eq!(
            s.journal_sort_order,
            crate::settings::SortOrderSetting::Ascending
        );
        // Default (non-journal) settings must be untouched from their defaults.
        assert_eq!(
            s.default_sort_field,
            crate::settings::SortFieldSetting::Name
        );
    }

    /// A non-persisting SortChanged (a plain dialog toggle) applies live but
    /// must NOT write settings.
    #[tokio::test(flavor = "multi_thread")]
    async fn sort_changed_without_persist_leaves_settings() {
        let (mut screen, tx, _rx) = make_editor().await;
        screen
            .handle_app_message(
                AppMessage::SortChanged {
                    target: SortTarget::Sidebar,
                    state: SortState {
                        field: SortField::Title,
                        order: SortOrder::Descending,
                        group_dirs: Some(true),
                    },
                    persist: false,
                },
                &tx,
            )
            .await;
        let s = screen.settings.read().unwrap();
        assert_eq!(
            s.default_sort_field,
            crate::settings::SortFieldSetting::Name
        );
        assert_eq!(
            s.default_sort_order,
            crate::settings::SortOrderSetting::Ascending
        );
        assert!(!s.group_directories);
    }

    fn key(code: ratatui::crossterm::event::KeyCode, ctrl: bool) -> InputEvent {
        use ratatui::crossterm::event::{KeyEvent, KeyModifiers};
        let mods = if ctrl {
            KeyModifiers::CONTROL
        } else {
            KeyModifiers::NONE
        };
        InputEvent::Key(KeyEvent::new(code, mods))
    }

    /// Ctrl+R over the Ctrl+K search browser stacks the sort dialog on top of
    /// it; a Browser sort rewrites the browser's query live; closing the
    /// dialog brings the browser back with the rewritten query and the panel
    /// focus untouched.
    #[tokio::test(flavor = "multi_thread")]
    async fn ctrl_r_sorts_the_search_browser_and_close_restores_it() {
        use ratatui::crossterm::event::KeyCode;
        let (mut screen, tx, _rx) = make_editor().await;
        let focus = screen.panels.focused();
        screen.open_overlay(OverlayOpen::SearchBrowser, &tx);
        screen.handle_input(&key(KeyCode::Char('x'), false), &tx);
        assert_eq!(screen.overlays.active_query(), Some("x"));

        screen.handle_input(&key(KeyCode::Char('r'), true), &tx);
        assert_eq!(screen.overlays.active_kind(), Some(OverlayKind::Dialog));
        assert_eq!(
            screen.overlays.parked_kind(),
            Some(OverlayKind::NoteBrowser),
            "the browser is parked under the dialog"
        );

        screen
            .handle_app_message(
                AppMessage::SortChanged {
                    target: SortTarget::Browser,
                    state: SortState {
                        field: SortField::Title,
                        order: SortOrder::Ascending,
                        group_dirs: None,
                    },
                    persist: false,
                },
                &tx,
            )
            .await;

        screen
            .handle_app_message(AppMessage::CloseOverlay, &tx)
            .await;
        assert_eq!(
            screen.overlays.active_kind(),
            Some(OverlayKind::NoteBrowser)
        );
        assert_eq!(screen.overlays.parked_kind(), None);
        assert_eq!(screen.overlays.active_query(), Some("x or:title"));
        assert_eq!(screen.panels.focused(), focus, "panel focus unchanged");

        // A second close dismisses the browser to its opener.
        screen
            .handle_app_message(AppMessage::CloseOverlay, &tx)
            .await;
        assert!(!screen.overlays.is_open());
        assert_eq!(screen.panels.focused(), focus);
    }

    /// Ctrl+R over the Ctrl+O file finder opens the sort dialog the same
    /// way as over the search browser: the finder is parked under it.
    #[tokio::test(flavor = "multi_thread")]
    async fn ctrl_r_over_the_file_finder_opens_the_sort_dialog() {
        use ratatui::crossterm::event::KeyCode;
        let (mut screen, tx, _rx) = make_editor().await;
        let focus = screen.panels.focused();
        screen.open_overlay(OverlayOpen::FileFinder, &tx);
        screen.handle_input(&key(KeyCode::Char('r'), true), &tx);
        assert_eq!(screen.overlays.active_kind(), Some(OverlayKind::Dialog));
        assert_eq!(
            screen.overlays.parked_kind(),
            Some(OverlayKind::NoteBrowser),
            "the finder is parked under the dialog"
        );
        screen
            .handle_app_message(AppMessage::CloseOverlay, &tx)
            .await;
        assert_eq!(
            screen.overlays.active_kind(),
            Some(OverlayKind::NoteBrowser)
        );
        screen
            .handle_app_message(AppMessage::CloseOverlay, &tx)
            .await;
        assert!(!screen.overlays.is_open());
        assert_eq!(screen.panels.focused(), focus);
    }

    /// Ctrl+R over a fresh Ctrl+O finder: the dialog says "Unsorted" (rows
    /// are in recency order). The sidebar never reports unsorted.
    #[tokio::test(flavor = "multi_thread")]
    async fn sort_dialog_over_a_fresh_file_finder_says_unsorted() {
        use ratatui::crossterm::event::KeyCode;
        let (mut screen, tx, _rx) = make_editor().await;
        assert!(!screen.panels.sidebar().is_unsorted());
        assert!(!screen.panels.query().is_unsorted());
        screen.open_overlay(OverlayOpen::FileFinder, &tx);
        screen.handle_input(&key(KeyCode::Char('r'), true), &tx);
        assert_eq!(screen.overlays.active_kind(), Some(OverlayKind::Dialog));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        term.draw(|f| screen.render(f)).unwrap();
        let text: String = term
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("Unsorted"), "dialog shows Unsorted");
    }

    /// A property sort is never a saved default: `s` with a Property field
    /// applies the sort but leaves the settings alone and says why.
    #[tokio::test(flavor = "multi_thread")]
    async fn sidebar_property_sort_is_never_persisted() {
        let (mut screen, tx, mut rx) = make_editor().await;
        screen
            .handle_app_message(
                AppMessage::SortChanged {
                    target: SortTarget::Sidebar,
                    state: SortState {
                        field: SortField::Property("due".into()),
                        order: SortOrder::Descending,
                        group_dirs: Some(true),
                    },
                    persist: true,
                },
                &tx,
            )
            .await;
        {
            let s = screen.settings.read().unwrap();
            assert_eq!(
                s.default_sort_field,
                crate::settings::SortFieldSetting::Name
            );
            assert_eq!(
                s.default_sort_order,
                crate::settings::SortOrderSetting::Ascending
            );
            assert!(!s.group_directories);
        }
        assert_eq!(
            screen.panels.sidebar().current_sort(),
            (SortField::Property("due".into()), SortOrder::Descending),
            "the sort still applies live"
        );
        let mut flashed = false;
        while let Ok(evt) = rx.try_recv() {
            if let AppMessage::FlashMessage(msg) = evt {
                flashed |= msg.contains("can't be saved");
            }
        }
        assert!(flashed, "the user is told why nothing was saved");
    }

    /// Opens the search browser with the sort dialog stacked over it.
    async fn browser_under_sort_dialog(screen: &mut EditorScreen, tx: &AppTx) {
        use ratatui::crossterm::event::KeyCode;
        screen.open_overlay(OverlayOpen::SearchBrowser, tx);
        screen.handle_input(&key(KeyCode::Char('r'), true), tx);
        assert_eq!(
            screen.overlays.parked_kind(),
            Some(OverlayKind::NoteBrowser)
        );
    }

    /// A file operation closes the whole overlay stack, parked browser too.
    #[tokio::test(flavor = "multi_thread")]
    async fn entry_op_closes_the_whole_overlay_stack() {
        let (mut screen, tx, _rx) = make_editor().await;
        let focus = screen.panels.focused();
        browser_under_sort_dialog(&mut screen, &tx).await;
        screen
            .on_entry_op(VaultPath::note_path_from("elsewhere.md"), &tx)
            .await;
        assert!(!screen.overlays.is_open());
        assert_eq!(screen.overlays.parked_kind(), None);
        assert_eq!(screen.panels.focused(), focus);
    }

    /// A rename closes the whole overlay stack, parked browser too.
    #[tokio::test(flavor = "multi_thread")]
    async fn note_rename_closes_the_whole_overlay_stack() {
        let (mut screen, tx, _rx) = make_editor().await;
        browser_under_sort_dialog(&mut screen, &tx).await;
        screen
            .on_note_renamed(
                VaultPath::note_path_from("a.md"),
                VaultPath::note_path_from("b.md"),
                &tx,
            )
            .await;
        assert!(!screen.overlays.is_open());
        assert_eq!(screen.overlays.parked_kind(), None);
    }
}
