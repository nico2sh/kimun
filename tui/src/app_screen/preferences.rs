use std::path::PathBuf;

use async_trait::async_trait;
use kimun_core::workspace::{RegistryError, WorkspaceRegistry};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap};
use throbber_widgets_tui::ThrobberState;

use crate::app_screen::{AppScreen, ScreenKind};
use crate::components::Component;
use crate::components::button_row::ButtonRow;
use crate::components::clickable::{is_press_outside, list_index_at};
use crate::components::event_state::EventState;
use crate::components::events::InputEvent;
use crate::components::hint_row::HintRow;
use crate::components::indexing::{
    IndexingProgressState, fixed_centered_rect, render_indexing_overlay, spawn_running,
};
use crate::components::preferences::appearance_section::AppearanceSection;
use crate::components::preferences::display_section::DisplaySection;
use crate::components::preferences::editor_section::EditorSection;
use crate::components::preferences::indexing_section::IndexingSection;
use crate::components::preferences::llm_section::LlmSection;
use crate::components::preferences::sorting_section::SortingSection;
use crate::components::preferences::wiki_section::WikiSection;
use crate::components::preferences::workspaces_section::{
    Mode as WorkspaceMode, WorkspacesSection,
};
use crate::logic::message::{AppMessage, AppTx};
use crate::logic::preferences::{
    self as prefs, EditOutcome, LlmDraft, PreferencesModel, RetrievalDraft, WorkspaceEdit,
    WorkspaceError,
};
use crate::logic::startup::IndexOutcome;
use crate::settings::AppSettings;
use crate::settings::SharedSettings;
use crate::settings::themes::Theme;

use crate::components::dir_browser::FileBrowserState;

// ── Overlay types ─────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq)]
pub enum ConfirmButton {
    Cancel,
    Confirm,
}

#[derive(Debug, PartialEq)]
pub enum SaveButton {
    Save,
    Discard,
}

pub enum Overlay {
    None,
    FileBrowser(FileBrowserState),
    ConfirmFullReindex {
        focused_button: ConfirmButton,
    },
    ConfirmSave {
        focused_button: SaveButton,
    },
    IndexingProgress(IndexingProgressState),
    /// Vault was rejected due to structural errors (e.g. case conflicts).
    /// Rendered like the other confirmation dialogs but with a single close button.
    VaultConflict(String),
}

// ── Section / Focus enums ─────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
enum PreferencesSection {
    Workspaces,
    Appearance,
    Display,
    Sorting,
    Indexing,
    Editor,
    Llm,
    Wiki,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum PreferencesFocus {
    Sidebar,
    Content,
}

// ── PreferencesScreen ────────────────────────────────────────────────────────────

pub struct PreferencesScreen {
    pub settings: SharedSettings,
    pub initial_settings: AppSettings,
    /// The draft of every scalar setting the sections edit, written into
    /// `settings` section by section as it changes (`sync_section`).
    pub(crate) model: PreferencesModel,
    pub theme: Theme,
    section: PreferencesSection,
    focus: PreferencesFocus,
    appearance_section: AppearanceSection,
    display_section: DisplaySection,
    sorting_section: SortingSection,
    workspaces_section: WorkspacesSection,
    pending_create_name: Option<String>,
    indexing_section: IndexingSection,
    editor_section: EditorSection,
    /// The AI provider (`llm.toml`): its own file, so its draft sits beside
    /// the model and is saved with the settings (`do_save`).
    llm: LlmDraft,
    /// The card switch of the current workspace (`.kimun/retrieval.toml`),
    /// drawn in the AI provider section and saved with the settings.
    retrieval: RetrievalDraft,
    /// The workspace `retrieval` was read for. Entering the AI provider
    /// section reads the switch again when the current workspace changed.
    retrieval_workspace: Option<kimun_core::system::SystemPath>,
    llm_section: LlmSection,
    wiki_section: WikiSection,
    pub overlay: Overlay,
    /// The current workspace's new folder, indexed now and written once the
    /// index pass is done (ADR-0090, decision 9).
    pending_move: Option<WorkspaceEdit>,
    /// A workspace change made the app's vault out of date (the first
    /// workspace, or a moved one while other edits wait). Leaving the
    /// screen opens the vault again, as a Save does.
    reopen_owed: bool,
    throbber_state: ThrobberState,
    /// Last mouse position, for the hover highlight (`components::clickable`).
    pointer: Option<Position>,
    /// Section-list rows from the last render (inside its border).
    sidebar_rows: Rect,
    /// The section content area from the last render.
    content_rect: Rect,
    /// The footer's `[Esc] Save & Close  [Tab] …` chips.
    footer: HintRow,
    /// The open overlay's outer rect from the last render; a press outside
    /// it cancels, like Esc.
    overlay_rect: Rect,
    /// Drops the tail of the double-click that opened an overlay (see
    /// [`OpenGuard`](crate::components::clickable::OpenGuard)).
    /// `shown_overlay` is the kind drawn last frame: a change of kind — one
    /// overlay replacing another included — is an open.
    open_guard: crate::components::clickable::OpenGuard,
    shown_overlay: Option<std::mem::Discriminant<Overlay>>,
    /// The folder picker's list rows and chips from the last render.
    browser_rows: Rect,
    browser_hints: HintRow,
    /// The Full Reindex confirmation's `[ Cancel ] [ Confirm ]`.
    reindex_buttons: ButtonRow,
    /// The Save confirmation's `[ Save ] [ Discard ]`.
    save_buttons: ButtonRow,
}

impl PreferencesScreen {
    pub fn new(settings: SharedSettings) -> Self {
        let s = settings.read().expect("settings lock poisoned");
        // The model builds the theme list once; the active theme resolves
        // from it — `get_theme()` would rebuild the entire list (plus disk
        // IO) again.
        let model = PreferencesModel::new(&s);
        let theme = prefs::resolve_theme(&model.themes, &s.theme).adapt_to_terminal();
        let vault_available = prefs::has_vault(&s);
        let initial_settings = s.clone();
        let workspaces_section = WorkspacesSection::new(&s);
        let llm = LlmDraft::load_from(s.llm_path.as_ref());
        let retrieval_workspace = s.resolve_workspace_path();
        let retrieval = RetrievalDraft::load_for(retrieval_workspace.as_ref());
        drop(s);
        Self {
            appearance_section: AppearanceSection::new(),
            display_section: DisplaySection::new(),
            sorting_section: SortingSection::new(),
            workspaces_section,
            pending_create_name: None,
            indexing_section: IndexingSection::new(vault_available),
            editor_section: EditorSection::new(),
            llm_section: LlmSection::new(&llm),
            llm,
            retrieval,
            retrieval_workspace,
            wiki_section: WikiSection::new(),
            settings,
            initial_settings,
            model,
            theme,
            section: PreferencesSection::Workspaces,
            focus: PreferencesFocus::Sidebar,
            overlay: Overlay::None,
            pending_move: None,
            reopen_owed: false,
            throbber_state: ThrobberState::default(),
            pointer: None,
            sidebar_rows: Rect::default(),
            content_rect: Rect::default(),
            footer: HintRow::new(&[
                (KeyCode::Esc, "Esc", "Save & Close"),
                (KeyCode::Tab, "Tab", "Switch sidebar/content"),
            ]),
            overlay_rect: Rect::default(),
            open_guard: Default::default(),
            shown_overlay: None,
            browser_rows: Rect::default(),
            browser_hints: HintRow::new(&[
                (KeyCode::Enter, "⏎", "Open"),
                (KeyCode::Char('c'), "c", "Choose this folder"),
                (KeyCode::Esc, "Esc", "Cancel"),
                (KeyCode::Null, "a-z", "Jump"),
            ])
            .with_indent(0),
            reindex_buttons: ButtonRow::new(&["Cancel", "Confirm"]),
            save_buttons: ButtonRow::new(&["Save", "Discard"]),
        }
    }

    /// Creates a settings screen with a `Failed` error overlay pre-populated.
    /// Used when the vault was rejected due to structural conflicts.
    ///
    /// The `settings` passed in still name the conflicted workspace: the
    /// `VaultIndexed` branch in `app::handle_app_message` drops the vault but
    /// never clears or saves the workspace entry.
    pub fn new_with_error(settings: SharedSettings, error: String) -> Self {
        let mut s = Self::new(settings);
        s.overlay = Overlay::VaultConflict(error);
        s
    }

    /// Whether anything would be saved: the settings, the AI provider or
    /// the card switch.
    fn changed(&self) -> bool {
        *self.settings.read().expect("settings lock poisoned") != self.initial_settings
            || self.llm.dirty()
            || self.retrieval.dirty()
    }

    fn do_save(&mut self, tx: &AppTx) {
        // The AI provider first: its file is apart from the vault, and the
        // `PreferencesSaved` that follows opens the editor again, which
        // reads it.
        let llm_path = self
            .settings
            .read()
            .expect("settings lock poisoned")
            .llm_path
            .clone();
        if let Some(path) = llm_path {
            match self.llm.save_to(&path) {
                // The draft keeps the saved key again, so the typed key
                // leaves the field.
                Ok(true) => self.llm_section.clear_key(),
                Ok(false) => {}
                Err(e) => {
                    IndexOutcome::Failed(e.to_string()).send(tx);
                    return;
                }
            }
        }
        // The card switch next: core writes it into the vault, and the agent
        // reads it at the start of each question.
        if let Err(e) = self.retrieval.save() {
            IndexOutcome::Failed(e.to_string()).send(tx);
            return;
        }
        // Workspace changes are on disk already. The save takes the
        // registry from the file and writes the other preferences.
        self.settings
            .write()
            .expect("settings lock poisoned")
            .save_to_disk()
            .ok();
        tx.send(AppMessage::PreferencesSaved).ok();
    }

    /// Called when the file browser confirms a directory path (via 'c' or Ctrl+Enter).
    fn confirm_file_browser(&mut self, chosen: PathBuf, tx: &AppTx) {
        self.overlay = Overlay::None;
        if let Some(name) = self.pending_create_name.take() {
            let edit = WorkspaceEdit::Add { name, path: chosen };
            // The first workspace is current at once: the app opens it when
            // the screen closes.
            if self
                .write_workspace_edit(&edit)
                .is_some_and(|out| out.current)
            {
                self.reopen_owed = true;
            }
        } else if let Some(name) = self.workspaces_section.selected_name().map(str::to_string) {
            self.change_folder(name, chosen, tx);
        }
    }

    /// Point workspace `name` at `path`. Another workspace is written at
    /// once. The current one is indexed in the new folder first, on a
    /// throwaway vault, and written only when that pass is done, as in the
    /// desktop app.
    fn change_folder(&mut self, name: String, path: PathBuf, tx: &AppTx) {
        let edit = WorkspaceEdit::SetPath { name, path };
        let mut candidate = self
            .settings
            .read()
            .expect("settings lock poisoned")
            .clone();
        let mut registry = candidate.registry().clone();
        match edit.apply(&mut registry) {
            Err(e) => {
                self.workspaces_section.set_error(e.to_string());
                return;
            }
            Ok(out) if !out.changed => return,
            Ok(out) if !out.current => {
                self.write_workspace_edit(&edit);
                return;
            }
            Ok(_) => {}
        }
        candidate.take_registry(registry);
        let Some((workspace, cache_dir)) = prefs::reindex_target(&candidate) else {
            self.workspaces_section
                .set_error(prefs::SaveError::NoWorkspace.to_string());
            return;
        };
        self.pending_move = Some(edit);
        self.overlay = Overlay::IndexingProgress(spawn_move_index(workspace, cache_dir, tx));
    }

    /// The new folder of the current workspace is indexed: write the move.
    /// The app then opens the vault there, as after a Save. With other
    /// edits waiting, that happens when the screen closes.
    fn move_indexed(&mut self, edit: WorkspaceEdit, tx: &AppTx) {
        self.overlay = Overlay::None;
        if self.write_workspace_edit(&edit).is_none() {
            return;
        }
        // The reindex the move flagged is the pass that just ran.
        self.settings
            .write()
            .expect("settings lock poisoned")
            .report_indexed();
        self.initial_settings.report_indexed();
        if self.changed() {
            self.reopen_owed = true;
        } else {
            tx.send(AppMessage::PreferencesSaved).ok();
        }
    }

    /// Write `edit` to the registry in the config file at once (ADR-0090).
    /// Written: the section shows the new list, and the snapshot that Save
    /// and Discard compare with takes the same registry, so they see no
    /// workspace change. Refused: the section shows why, and nothing
    /// changes.
    fn write_workspace_edit(&mut self, edit: &WorkspaceEdit) -> Option<EditOutcome> {
        self.write_registry_change(|r| edit.apply(r))
    }

    /// [`Self::write_workspace_edit`] for a `change` that is more than one
    /// [`WorkspaceEdit`].
    fn write_registry_change(
        &mut self,
        change: impl FnOnce(&mut WorkspaceRegistry) -> Result<EditOutcome, RegistryError>,
    ) -> Option<EditOutcome> {
        let written = self
            .settings
            .write()
            .expect("settings lock poisoned")
            .update_registry(change);
        match written {
            Ok(out) => {
                let s = self.settings.read().expect("settings lock poisoned");
                self.initial_settings.take_registry(s.registry().clone());
                self.workspaces_section.refresh(&s);
                self.indexing_section
                    .set_vault_available(prefs::has_vault(&s));
                Some(out)
            }
            Err(e) => {
                self.workspaces_section
                    .set_error(WorkspaceError::from(e).to_string());
                None
            }
        }
    }

    /// Delete workspace `name`: the entry first, then its Index, History and
    /// Session files, outside the settings lock, since a delete can wait on
    /// a handle another process holds.
    ///
    /// The current workspace is this copy's own, the one the app has open,
    /// and not the pointer on disk: the CLI or the GUI can move that. The
    /// open workspace is refused, with the GUI's message. A workspace that
    /// only the disk pointer names is deleted, and the disk pointer moves to
    /// this copy's workspace.
    fn delete_workspace(&mut self, name: &str) {
        let own = self
            .settings
            .read()
            .expect("settings lock poisoned")
            .registry()
            .current_name()
            .map(str::to_string);
        if own.as_deref() == Some(name) {
            let refused = RegistryError::IsCurrent {
                name: name.to_string(),
            };
            self.workspaces_section
                .set_error(format!("{refused} Switch to another one first."));
            return;
        }
        let edit = WorkspaceEdit::Delete {
            name: name.to_string(),
        };
        let change = |r: &mut WorkspaceRegistry| {
            if r.current_name_raw() == name
                && let Some(own) = own.as_deref()
            {
                r.switch(own)?;
            }
            edit.apply(r)
        };
        let Some((removed, entry)) = self
            .write_registry_change(change)
            .and_then(|out| out.removed)
        else {
            return;
        };
        let (index, history) = self
            .settings
            .read()
            .expect("settings lock poisoned")
            .artifacts_of(&removed, &entry);
        let left = prefs::remove_workspace_artifacts(&removed, &index, &history);
        if !left.is_empty() {
            self.workspaces_section.set_error(format!(
                "Workspace '{removed}' deleted, but these files stayed behind: {}",
                left.join(", ")
            ));
        }
    }

    /// The message that closes the screen: the app opens the vault again
    /// when a workspace change owes it.
    fn close_message(&self) -> AppMessage {
        if self.reopen_owed {
            AppMessage::PreferencesSaved
        } else {
            AppMessage::ClosePreferences
        }
    }

    /// Point workspace `name` at `path`, as the folder picker does.
    #[cfg(test)]
    pub(crate) fn choose_folder(&mut self, name: &str, path: PathBuf, tx: &AppTx) {
        self.change_folder(name.to_string(), path, tx);
    }
}

/// Rebuild the index of `workspace` on a throwaway vault in the background
/// (Full Reindex); the outcome comes back as `VaultIndexed` (the app handles
/// a conflict; Done and Failed come back to this screen).
fn spawn_recreate_index(
    workspace: kimun_core::workspace::Workspace,
    cache_dir: kimun_core::system::SystemPath,
    tx: &AppTx,
) -> IndexingProgressState {
    let tx2 = tx.clone();
    let handle = tokio::spawn(async move {
        prefs::reindex_new_vault(workspace, cache_dir)
            .await
            .send(&tx2);
    });
    spawn_running(handle, tx)
}

/// [`spawn_recreate_index`] for a workspace's new folder, which is not open
/// yet. A case conflict there comes back as `Failed`: the app drops its open
/// vault on a `Conflict`, and the open vault is fine. Nothing is written, as
/// in the desktop app.
fn spawn_move_index(
    workspace: kimun_core::workspace::Workspace,
    cache_dir: kimun_core::system::SystemPath,
    tx: &AppTx,
) -> IndexingProgressState {
    let tx2 = tx.clone();
    let handle = tokio::spawn(async move {
        let outcome = match prefs::reindex_new_vault(workspace, cache_dir).await {
            IndexOutcome::Conflict(text) => IndexOutcome::Failed(text),
            outcome => outcome,
        };
        outcome.send(&tx2);
    });
    spawn_running(handle, tx)
}

impl PreferencesScreen {
    /// Write the current section's edited values into the shared settings
    /// (and, for Appearance, preview the theme). One place for keys and
    /// clicks, so a click that only moves a selection — a theme row —
    /// previews exactly like the arrow key does. Workspaces and Indexing
    /// act through their own key flows and have nothing to sync here.
    fn sync_section(&mut self) {
        match self.section {
            PreferencesSection::Appearance => {
                // The highlighted row is the theme (a click that landed on no
                // row still previews it). Taken straight from the model's
                // already-loaded list: `get_theme()` would re-read custom
                // themes from disk and rebuild every built-in on each step.
                self.model.select_theme(self.model.theme_idx);
                let changed = self
                    .model
                    .apply_appearance(&mut self.settings.write().expect("settings lock poisoned"));
                if changed {
                    self.theme = self.model.selected_theme().clone().adapt_to_terminal();
                }
            }
            PreferencesSection::Display => self
                .model
                .apply_display(&mut self.settings.write().expect("settings lock poisoned")),
            PreferencesSection::Sorting => self
                .model
                .apply_sorting(&mut self.settings.write().expect("settings lock poisoned")),
            PreferencesSection::Editor => self
                .model
                .apply_editor(&mut self.settings.write().expect("settings lock poisoned")),
            // Workspaces, Indexing and Wiki act through their own flows and
            // have nothing to sync here; the AI provider's draft is not in
            // the settings.
            PreferencesSection::Workspaces
            | PreferencesSection::Indexing
            | PreferencesSection::Llm
            | PreferencesSection::Wiki => {}
        }
    }

    /// Show `section`. Opening the Wiki section reads the declaration of the
    /// vault the settings name now (the section keeps unapplied edits for the
    /// same vault).
    fn goto(&mut self, section: PreferencesSection, tx: &AppTx) {
        let was = std::mem::replace(&mut self.section, section);
        if section == PreferencesSection::Wiki && was != section {
            let target = self.wiki_target();
            self.wiki_section.enter(target, tx);
        }
        if section == PreferencesSection::Llm && was != section {
            self.reload_retrieval_if_moved();
        }
    }

    /// Reads the card switch again when the current workspace is no longer
    /// the one it was read for, so the section never shows or saves another
    /// vault's switch. An unsaved edit of the old vault's switch is dropped,
    /// and the row says so.
    fn reload_retrieval_if_moved(&mut self) {
        let current = self
            .settings
            .read()
            .expect("settings lock poisoned")
            .resolve_workspace_path();
        if current != self.retrieval_workspace {
            let dropped = self.retrieval.dirty();
            self.retrieval = RetrievalDraft::load_for(current.as_ref());
            self.retrieval.set_dropped_edit(dropped);
            self.retrieval_workspace = current;
        }
    }

    /// The vault and index file the settings name now.
    fn wiki_target(
        &self,
    ) -> Option<(
        kimun_core::workspace::Workspace,
        kimun_core::system::SystemPath,
    )> {
        prefs::reindex_target(&self.settings.read().expect("settings lock poisoned"))
    }

    /// Whether the settings still name the vault at `workspace`.
    fn names_vault(&self, workspace: &kimun_core::system::SystemPath) -> bool {
        self.wiki_target()
            .is_some_and(|(w, _)| w.root() == workspace)
    }

    /// Run `code` through the key path, exactly as if it had been pressed.
    fn press(&mut self, key: KeyEvent, tx: &AppTx) -> EventState {
        self.handle_input(&InputEvent::Key(key), tx)
    }

    /// Every click is turned into the key it stands for and run through
    /// [`AppScreen::handle_input`] — settings write-back and the workspace
    /// create/rename/delete flows included — so a click can never do
    /// something the key would not.
    fn handle_mouse(&mut self, m: &MouseEvent, tx: &AppTx) -> EventState {
        let press = matches!(m.kind, MouseEventKind::Down(_));
        if !matches!(self.overlay, Overlay::None) {
            // The second press of the double-click that opened the overlay
            // is not aimed at it.
            if self
                .open_guard
                .swallows(&InputEvent::Mouse(*m), std::time::Instant::now())
            {
                return EventState::Consumed;
            }
            return self.handle_overlay_mouse(m, tx);
        }
        let pos = Position::new(m.column, m.row);
        if let Some(key) = self.footer.hit(m) {
            return self.press(key, tx);
        }
        // The section list: a row picks that section.
        if press && self.sidebar_rows.contains(pos) {
            self.focus = PreferencesFocus::Sidebar;
            if let Some(idx) = list_index_at(m, self.sidebar_rows, 0, SECTIONS.len()) {
                self.goto(SECTIONS[idx], tx);
            }
            return EventState::Consumed;
        }
        if !self.content_rect.contains(pos) {
            return EventState::NotConsumed;
        }
        if press {
            self.focus = PreferencesFocus::Content;
        }
        let key = match self.section {
            PreferencesSection::Workspaces => self.workspaces_section.handle_mouse(m),
            PreferencesSection::Appearance => {
                self.appearance_section.handle_mouse(m, &mut self.model)
            }
            PreferencesSection::Display => self.display_section.handle_mouse(m),
            PreferencesSection::Sorting => self.sorting_section.handle_mouse(m),
            PreferencesSection::Indexing => self.indexing_section.handle_mouse(m),
            PreferencesSection::Editor => self.editor_section.handle_mouse(m),
            PreferencesSection::Llm => self.llm_section.handle_mouse(m),
            PreferencesSection::Wiki => self.wiki_section.handle_mouse(m),
        };
        // A key runs through the key path, which syncs settings itself. The
        // one selection-only click that changes a setting is a theme row
        // (the live preview); every other section's selection is just a
        // cursor, and motion must never write settings.
        match key {
            Some(key) => self.press(key, tx),
            None => {
                if press && self.section == PreferencesSection::Appearance {
                    self.sync_section();
                }
                EventState::Consumed
            }
        }
    }

    fn handle_overlay_mouse(&mut self, m: &MouseEvent, tx: &AppTx) -> EventState {
        let esc = KeyEvent::from(KeyCode::Esc);
        let enter = KeyEvent::from(KeyCode::Enter);
        let press = matches!(m.kind, MouseEventKind::Down(_));
        match &mut self.overlay {
            Overlay::None => EventState::NotConsumed,
            // Nothing to click while the reindex runs.
            Overlay::IndexingProgress(IndexingProgressState::Running { .. }) => {
                EventState::Consumed
            }
            // One button (`[ OK ]`): any press dismisses.
            Overlay::IndexingProgress(_) | Overlay::VaultConflict(_) => {
                if press {
                    return self.press(enter, tx);
                }
                EventState::Consumed
            }
            Overlay::FileBrowser(fb) => {
                if is_press_outside(m, self.overlay_rect) {
                    return self.press(esc, tx);
                }
                if let Some(key) = self.browser_hints.hit(m) {
                    return self.press(key, tx);
                }
                let total = fb.entries.len() + usize::from(fb.has_parent);
                match m.kind {
                    MouseEventKind::ScrollUp => self.press(KeyEvent::from(KeyCode::Up), tx),
                    MouseEventKind::ScrollDown => self.press(KeyEvent::from(KeyCode::Down), tx),
                    _ => {
                        if let Some(idx) =
                            list_index_at(m, self.browser_rows, fb.list_state.offset(), total)
                        {
                            // Click selects; clicking the selected folder
                            // opens it, like Enter.
                            if fb.list_state.selected() == Some(idx) {
                                return self.press(enter, tx);
                            }
                            fb.list_state.select(Some(idx));
                        }
                        EventState::Consumed
                    }
                }
            }
            // The two confirmations: a button focuses itself and is pressed
            // with Enter (the key path does the rest); outside cancels.
            Overlay::ConfirmFullReindex { .. } | Overlay::ConfirmSave { .. } => {
                if is_press_outside(m, self.overlay_rect) {
                    return self.press(esc, tx);
                }
                let first = match &mut self.overlay {
                    Overlay::ConfirmFullReindex { focused_button } => {
                        self.reindex_buttons.hit(m).map(|idx| {
                            *focused_button = if idx == 0 {
                                ConfirmButton::Cancel
                            } else {
                                ConfirmButton::Confirm
                            };
                        })
                    }
                    Overlay::ConfirmSave { focused_button } => {
                        self.save_buttons.hit(m).map(|idx| {
                            *focused_button = if idx == 0 {
                                SaveButton::Save
                            } else {
                                SaveButton::Discard
                            };
                        })
                    }
                    _ => None,
                };
                match first {
                    Some(()) => self.press(enter, tx),
                    None => EventState::Consumed,
                }
            }
        }
    }
}

/// The button line of a confirmation dialog: the fourth inner row (blank,
/// message, blank, buttons), clipped to the dialog.
fn button_line(inner: Rect) -> Rect {
    if inner.height < 4 {
        return Rect::default();
    }
    Rect::new(inner.x + 1, inner.y + 3, inner.width.saturating_sub(1), 1)
}

/// The sections in sidebar order.
const SECTIONS: [PreferencesSection; 8] = [
    PreferencesSection::Workspaces,
    PreferencesSection::Appearance,
    PreferencesSection::Display,
    PreferencesSection::Sorting,
    PreferencesSection::Indexing,
    PreferencesSection::Editor,
    PreferencesSection::Llm,
    PreferencesSection::Wiki,
];

// ── AppScreen impl ────────────────────────────────────────────────────────────

#[async_trait]
impl AppScreen for PreferencesScreen {
    fn get_kind(&self) -> ScreenKind {
        ScreenKind::Preferences
    }

    fn handle_input(&mut self, event: &InputEvent, tx: &AppTx) -> EventState {
        self.open_guard.observe_input(event);
        if let InputEvent::Mouse(m) = event {
            self.pointer = Some(Position::new(m.column, m.row));
            return self.handle_mouse(m, tx);
        }
        // Route to active overlay first.
        match &mut self.overlay {
            Overlay::None => {}

            Overlay::FileBrowser(fb) => {
                let InputEvent::Key(key) = event else {
                    return EventState::NotConsumed;
                };
                let offset = if fb.has_parent { 1 } else { 0 };
                let total = fb.entries.len() + offset;
                match key.code {
                    KeyCode::Esc => {
                        self.overlay = Overlay::None;
                    }
                    KeyCode::Up if total > 0 => {
                        let cur = fb.list_state.selected().unwrap_or(0);
                        fb.list_state.select(Some((cur + total - 1) % total));
                    }
                    KeyCode::Down if total > 0 => {
                        let cur = fb.list_state.selected().unwrap_or(0);
                        fb.list_state.select(Some((cur + 1) % total));
                    }
                    KeyCode::Left => {
                        fb.go_up();
                    }
                    KeyCode::Enter if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        // Ctrl+Enter confirms the current directory.
                        let chosen = fb.current_path.clone();
                        self.confirm_file_browser(chosen, tx);
                    }
                    KeyCode::Right | KeyCode::Enter => {
                        if let Some(idx) = fb.list_state.selected() {
                            if fb.has_parent && idx == 0 {
                                fb.go_up();
                            } else if let Some(entry) = fb.entries.get(idx - offset).cloned() {
                                fb.navigate_into(entry);
                            }
                        }
                    }
                    KeyCode::Char('c') if key.modifiers.is_empty() => {
                        let chosen = fb.current_path.clone();
                        self.confirm_file_browser(chosen, tx);
                    }
                    // Shift is fine (uppercase jump targets); Ctrl/Alt chords
                    // must not be mistaken for plain letters.
                    KeyCode::Char(c)
                        if !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                    {
                        fb.jump_to_char(c);
                    }
                    _ => {}
                }
                return EventState::Consumed;
            }

            Overlay::ConfirmFullReindex { focused_button } => {
                let InputEvent::Key(key) = event else {
                    return EventState::NotConsumed;
                };
                match key.code {
                    KeyCode::Esc => {
                        self.overlay = Overlay::None;
                    }
                    KeyCode::Left | KeyCode::Char('h') => {
                        *focused_button = ConfirmButton::Cancel;
                    }
                    KeyCode::Right | KeyCode::Char('l') => {
                        *focused_button = ConfirmButton::Confirm;
                    }
                    KeyCode::Enter => {
                        if *focused_button == ConfirmButton::Confirm {
                            let target = prefs::reindex_target(
                                &self.settings.read().expect("settings lock poisoned"),
                            );
                            let Some((workspace, cache_dir)) = target else {
                                self.overlay = Overlay::None;
                                return EventState::Consumed;
                            };
                            self.overlay = Overlay::IndexingProgress(spawn_recreate_index(
                                workspace, cache_dir, tx,
                            ));
                        } else {
                            self.overlay = Overlay::None;
                        }
                    }
                    _ => {}
                }
                return EventState::Consumed;
            }

            Overlay::ConfirmSave { focused_button } => {
                let InputEvent::Key(key) = event else {
                    return EventState::NotConsumed;
                };
                match key.code {
                    KeyCode::Esc => {
                        self.overlay = Overlay::None;
                    }
                    KeyCode::Left | KeyCode::Char('h') => {
                        *focused_button = SaveButton::Save;
                    }
                    KeyCode::Right | KeyCode::Char('l') => {
                        *focused_button = SaveButton::Discard;
                    }
                    KeyCode::Enter => {
                        if *focused_button == SaveButton::Save {
                            self.overlay = Overlay::None;
                            self.do_save(tx);
                        } else {
                            // Discard: section edits were written live into
                            // the shared settings (theme preview, autosave,
                            // editor_backend) — roll them back so a later
                            // save_to_disk can't persist discarded choices.
                            // Workspace changes are on disk already, and the
                            // snapshot holds them: they stay.
                            *self.settings.write().expect("settings lock poisoned") =
                                self.initial_settings.clone();
                            tx.send(self.close_message()).ok();
                        }
                    }
                    _ => {}
                }
                return EventState::Consumed;
            }

            Overlay::IndexingProgress(state) => {
                match state {
                    IndexingProgressState::Running { .. } => {
                        return EventState::Consumed; // block all input while running
                    }
                    IndexingProgressState::Done(_) | IndexingProgressState::Failed(_) => {
                        let InputEvent::Key(key) = event else {
                            return EventState::NotConsumed;
                        };
                        if key.code == KeyCode::Enter || key.code == KeyCode::Esc {
                            self.overlay = Overlay::None;
                        }
                        return EventState::Consumed;
                    }
                }
            }

            Overlay::VaultConflict(_) => {
                let InputEvent::Key(key) = event else {
                    return EventState::NotConsumed;
                };
                if key.code == KeyCode::Enter || key.code == KeyCode::Esc {
                    self.overlay = Overlay::None;
                }
                return EventState::Consumed;
            }
        }

        // A paste goes to the AI provider section's fields, so a pasted key
        // reaches the masked key field. No other section takes a paste.
        if let InputEvent::Paste(text) = event {
            if self.focus == PreferencesFocus::Content && self.section == PreferencesSection::Llm {
                return self.llm_section.handle_paste(text, &mut self.llm);
            }
            return EventState::NotConsumed;
        }

        // No active overlay — handle global keys.
        let InputEvent::Key(key) = event else {
            return EventState::NotConsumed;
        };
        match key.code {
            KeyCode::Esc => {
                if !self.changed() {
                    tx.send(self.close_message()).ok();
                } else {
                    self.overlay = Overlay::ConfirmSave {
                        focused_button: SaveButton::Save,
                    };
                }
                EventState::Consumed
            }
            // In the Wiki section Tab and Shift+Tab walk its fields and button;
            // past either end they hand the keyboard back to the section list.
            KeyCode::Tab | KeyCode::BackTab
                if self.focus == PreferencesFocus::Content
                    && self.section == PreferencesSection::Wiki =>
            {
                if !self.wiki_section.handle_input(event, tx).is_consumed() {
                    self.focus = PreferencesFocus::Sidebar;
                }
                EventState::Consumed
            }
            KeyCode::Tab => {
                self.focus = match self.focus {
                    PreferencesFocus::Sidebar => PreferencesFocus::Content,
                    PreferencesFocus::Content => PreferencesFocus::Sidebar,
                };
                EventState::Consumed
            }
            _ => match self.focus {
                PreferencesFocus::Sidebar => match key.code {
                    KeyCode::Down | KeyCode::Char('j') => {
                        let next = match self.section {
                            PreferencesSection::Workspaces => PreferencesSection::Appearance,
                            PreferencesSection::Appearance => PreferencesSection::Display,
                            PreferencesSection::Display => PreferencesSection::Sorting,
                            PreferencesSection::Sorting => PreferencesSection::Indexing,
                            PreferencesSection::Indexing => PreferencesSection::Editor,
                            PreferencesSection::Editor => PreferencesSection::Llm,
                            PreferencesSection::Llm => PreferencesSection::Wiki,
                            PreferencesSection::Wiki => PreferencesSection::Workspaces,
                        };
                        self.goto(next, tx);
                        EventState::Consumed
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        let prev = match self.section {
                            PreferencesSection::Workspaces => PreferencesSection::Wiki,
                            PreferencesSection::Appearance => PreferencesSection::Workspaces,
                            PreferencesSection::Display => PreferencesSection::Appearance,
                            PreferencesSection::Sorting => PreferencesSection::Display,
                            PreferencesSection::Indexing => PreferencesSection::Sorting,
                            PreferencesSection::Editor => PreferencesSection::Indexing,
                            PreferencesSection::Llm => PreferencesSection::Editor,
                            PreferencesSection::Wiki => PreferencesSection::Llm,
                        };
                        self.goto(prev, tx);
                        EventState::Consumed
                    }
                    KeyCode::Enter => {
                        self.focus = PreferencesFocus::Content;
                        EventState::Consumed
                    }
                    _ => EventState::NotConsumed,
                },
                PreferencesFocus::Content => {
                    let app_event = InputEvent::Key(*key);
                    match self.section {
                        PreferencesSection::Appearance => {
                            let r = self.appearance_section.handle_input(
                                &app_event,
                                &mut self.model,
                                tx,
                            );
                            // Live theme preview on every navigation step.
                            if r.is_consumed() {
                                self.sync_section();
                            }
                            r
                        }
                        PreferencesSection::Display => {
                            let r =
                                self.display_section
                                    .handle_input(&app_event, &mut self.model, tx);
                            self.sync_section();
                            r
                        }
                        PreferencesSection::Sorting => {
                            let r =
                                self.sorting_section
                                    .handle_input(&app_event, &mut self.model, tx);
                            self.sync_section();
                            r
                        }
                        PreferencesSection::Workspaces => {
                            // Capture pre-action state for rename/delete
                            let pre_mode = self.workspaces_section.mode().clone();
                            let pre_selected = self
                                .workspaces_section
                                .selected_name()
                                .map(|s| s.to_string());

                            let r = self.workspaces_section.handle_input(&app_event, tx);

                            let post_mode = self.workspaces_section.mode().clone();

                            // Creating: section collected a name and sent OpenFileBrowser.
                            // The section stays in Creating mode after Enter; store the name
                            // for when the file browser confirms a path, then reset.
                            if pre_mode == WorkspaceMode::Creating
                                && post_mode == WorkspaceMode::Creating
                                && key.code == KeyCode::Enter
                            {
                                let checked = prefs::check_new_workspace_name(
                                    &self.settings.read().expect("settings lock poisoned"),
                                    self.workspaces_section.input(),
                                );
                                match checked {
                                    Ok(name) => {
                                        self.pending_create_name = Some(name);
                                        self.workspaces_section.reset_mode();
                                    }
                                    // An empty name: nothing to create yet.
                                    Err(WorkspaceError::Registry(RegistryError::EmptyName)) => {}
                                    Err(e) => self.workspaces_section.set_error(e.to_string()),
                                }
                            }

                            // Renaming: section was in Renaming, Enter pressed — apply rename.
                            if pre_mode == WorkspaceMode::Renaming
                                && post_mode == WorkspaceMode::Renaming
                                && key.code == KeyCode::Enter
                            {
                                // Written at once. Refused: the error shows
                                // and the field stays open.
                                let renamed = pre_selected.clone().is_some_and(|old| {
                                    let edit = WorkspaceEdit::Rename {
                                        old,
                                        new: self.workspaces_section.input().to_string(),
                                    };
                                    self.write_workspace_edit(&edit).is_some()
                                });
                                if renamed {
                                    self.workspaces_section.reset_mode();
                                }
                            }

                            // Delete confirmation: section stays in ConfirmDelete after 'y'.
                            if pre_mode == WorkspaceMode::ConfirmDelete
                                && post_mode == WorkspaceMode::ConfirmDelete
                                && key.code == KeyCode::Char('y')
                            {
                                self.workspaces_section.reset_mode();
                                if let Some(name) = pre_selected.as_deref() {
                                    self.delete_workspace(name);
                                }
                            }

                            r
                        }
                        PreferencesSection::Indexing => {
                            self.indexing_section.handle_input(&app_event, tx)
                        }
                        PreferencesSection::Editor => {
                            let r =
                                self.editor_section
                                    .handle_input(&app_event, &mut self.model, tx);
                            self.sync_section();
                            r
                        }
                        PreferencesSection::Llm => self.llm_section.handle_input(
                            &app_event,
                            &mut self.llm,
                            &mut self.retrieval,
                        ),
                        PreferencesSection::Wiki => self.wiki_section.handle_input(&app_event, tx),
                    }
                }
            },
        }
    }

    async fn handle_app_message(&mut self, msg: AppMessage, tx: &AppTx) {
        match msg {
            AppMessage::OpenFileBrowser => {
                let starting_dir = self
                    .settings
                    .read()
                    .expect("settings lock poisoned")
                    .resolve_workspace_path()
                    .or_else(|| kimun_core::system::browse_root().ok())
                    .map(|p| p.into_path_buf())
                    .unwrap_or_else(|| PathBuf::from("/"));
                self.overlay = Overlay::FileBrowser(FileBrowserState::load(starting_dir));
            }
            AppMessage::TriggerFastReindex => {
                // Fast reindex starts immediately (no confirmation overlay) — it is a
                // low-cost incremental operation unlike full reindex.
                let target =
                    prefs::reindex_target(&self.settings.read().expect("settings lock poisoned"));
                let Some((workspace, cache_dir)) = target else {
                    IndexOutcome::Failed("No workspace set".to_string()).send(tx);
                    return;
                };
                let tx2 = tx.clone();
                let handle = tokio::spawn(async move {
                    let result = prefs::fast_reindex(workspace, cache_dir).await;
                    IndexOutcome::from(result).send(&tx2);
                });
                self.overlay = Overlay::IndexingProgress(spawn_running(handle, tx));
            }
            AppMessage::TriggerFullReindex => {
                self.overlay = Overlay::ConfirmFullReindex {
                    focused_button: ConfirmButton::Cancel,
                };
            }
            AppMessage::WikiLoaded { workspace, loaded } => {
                if self.names_vault(&workspace) {
                    self.wiki_section.on_loaded(&workspace, loaded);
                } else {
                    self.wiki_section.stale_result();
                }
            }
            AppMessage::WikiApplied { workspace, result } => {
                if self.names_vault(&workspace) {
                    self.wiki_section.on_applied(&workspace, result, tx);
                } else {
                    self.wiki_section.stale_result();
                }
            }
            AppMessage::VaultIndexed(outcome) => match outcome {
                IndexOutcome::Done(duration) => match self.pending_move.take() {
                    Some(edit) => self.move_indexed(edit, tx),
                    None => {
                        self.settings
                            .write()
                            .expect("settings lock poisoned")
                            .report_indexed();
                        self.overlay =
                            Overlay::IndexingProgress(IndexingProgressState::Done(duration));
                    }
                },
                IndexOutcome::Failed(msg) => {
                    if self.pending_move.take().is_some() {
                        // Nothing was written: the workspace keeps its folder.
                        self.overlay = Overlay::None;
                        self.workspaces_section
                            .set_error(format!("Couldn't index the workspace: {msg}"));
                    } else {
                        self.overlay =
                            Overlay::IndexingProgress(IndexingProgressState::Failed(msg));
                    }
                }
                // The app owns a conflict: it swaps in a fresh Preferences
                // screen with the error, so there is nothing to do here.
                IndexOutcome::Conflict(_) => {}
            },
            _ => {}
        }
    }

    fn render(&mut self, f: &mut Frame) {
        // Each screen starts its frame's click targets empty.
        crate::components::clickable::clear();
        let theme = self.theme.clone();
        f.render_widget(Block::default().style(theme.base_style()), f.area());

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(0),
                Constraint::Length(1),
            ])
            .split(f.area());

        let header = Block::default()
            .title("Preferences")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(theme.resting_border().to_ratatui()))
            .style(theme.base_style())
            .title_style(Style::default().fg(theme.accent.to_ratatui()));
        f.render_widget(header, rows[0]);

        // Footer hint — clickable chips.
        self.footer.render(
            f,
            rows[2],
            Style::default()
                .fg(theme.gray.to_ratatui())
                .bg(theme.bg.to_ratatui()),
            &theme,
        );

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(20), Constraint::Min(0)])
            .split(rows[1]);

        // Sidebar navigation
        let sidebar_focused = self.focus == PreferencesFocus::Sidebar;
        let active_idx = match self.section {
            PreferencesSection::Workspaces => 0,
            PreferencesSection::Appearance => 1,
            PreferencesSection::Display => 2,
            PreferencesSection::Sorting => 3,
            PreferencesSection::Indexing => 4,
            PreferencesSection::Editor => 5,
            PreferencesSection::Llm => 6,
            PreferencesSection::Wiki => 7,
        };
        let items: Vec<ListItem> = [
            "Workspaces",
            "Appearance",
            "Display",
            "Sorting",
            "Indexing",
            "Editor",
            "AI provider",
            "Wiki",
        ]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let prefix = if i == active_idx { "> " } else { "  " };
            let fg = if i == active_idx {
                theme.accent.to_ratatui()
            } else {
                theme.fg.to_ratatui()
            };
            ListItem::new(format!("{}{}", prefix, name))
                .style(Style::default().fg(fg).bg(theme.bg_panel.to_ratatui()))
        })
        .collect();
        let sidebar_block = Block::default()
            .borders(Borders::ALL)
            .border_style(theme.border_style(sidebar_focused))
            .style(theme.panel_style());
        self.sidebar_rows = sidebar_block.inner(cols[0]);
        let sidebar_list = List::new(items).block(sidebar_block);
        f.render_widget(sidebar_list, cols[0]);
        self.content_rect = cols[1];

        // Content panel
        let content_focused = self.focus == PreferencesFocus::Content;
        match self.section {
            PreferencesSection::Appearance => {
                self.appearance_section
                    .render(f, cols[1], &theme, content_focused, &self.model)
            }
            PreferencesSection::Display => {
                self.display_section
                    .render(f, cols[1], &theme, content_focused, &self.model)
            }
            PreferencesSection::Sorting => {
                self.sorting_section
                    .render(f, cols[1], &theme, content_focused, &self.model)
            }
            PreferencesSection::Workspaces => {
                self.workspaces_section
                    .render(f, cols[1], &theme, content_focused)
            }
            PreferencesSection::Indexing => {
                self.indexing_section
                    .render(f, cols[1], &theme, content_focused)
            }
            PreferencesSection::Editor => {
                self.editor_section
                    .render(f, cols[1], &theme, content_focused, &self.model)
            }
            PreferencesSection::Llm => self.llm_section.render(
                f,
                cols[1],
                &theme,
                content_focused,
                &self.llm,
                &self.retrieval,
            ),
            PreferencesSection::Wiki => {
                self.wiki_section
                    .render(f, cols[1], &theme, content_focused)
            }
        }

        // An overlay is modal: what it covers is not clickable, so it
        // must not light up on hover either.
        let shown =
            (!matches!(self.overlay, Overlay::None)).then(|| std::mem::discriminant(&self.overlay));
        if shown.is_some() {
            crate::components::clickable::clear();
        }
        if std::mem::replace(&mut self.shown_overlay, shown) != shown {
            match shown {
                Some(_) => self.open_guard.opened(std::time::Instant::now()),
                None => self.open_guard.closed(),
            }
        }
        self.render_overlay(f, &theme);
        crate::components::clickable::apply_hover(f.buffer_mut(), self.pointer, &theme);
    }
}

impl PreferencesScreen {
    fn render_overlay(&mut self, f: &mut Frame, theme: &Theme) {
        match &mut self.overlay {
            Overlay::None => {}

            Overlay::FileBrowser(fb) => {
                let area = crate::components::centered_rect(60, 80, f.area());
                self.overlay_rect = area;
                f.render_widget(Clear, area);
                let block = Block::default()
                    .title("Select Vault Directory")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(theme.accent.to_ratatui()))
                    .style(theme.base_style());
                let inner = block.inner(area);
                f.render_widget(block, area);

                let rows = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([
                        Constraint::Length(1),
                        Constraint::Min(0),
                        Constraint::Length(1),
                    ])
                    .split(inner);

                let path_str = fb.current_path.to_string_lossy().into_owned();
                f.render_widget(Paragraph::new(path_str).style(theme.base_style()), rows[0]);

                let mut items: Vec<ListItem> = Vec::new();
                if fb.has_parent {
                    items.push(
                        ListItem::new("  ../").style(
                            Style::default()
                                .fg(theme.fg_secondary.to_ratatui())
                                .bg(theme.bg.to_ratatui()),
                        ),
                    );
                }
                for e in &fb.entries {
                    let name = e.file_name().unwrap_or_default().to_string_lossy();
                    items.push(
                        ListItem::new(format!("  {}/", name)).style(
                            Style::default()
                                .fg(theme.fg.to_ratatui())
                                .bg(theme.bg.to_ratatui()),
                        ),
                    );
                }
                let list = List::new(items)
                    .highlight_symbol("▶ ")
                    .highlight_style(Style::default().add_modifier(Modifier::BOLD));
                f.render_stateful_widget(list, rows[1], &mut fb.list_state);
                self.browser_rows = rows[1];
                self.browser_hints
                    .render(f, rows[2], theme.base_style(), theme);
            }

            Overlay::ConfirmFullReindex { focused_button } => {
                let area = fixed_centered_rect(44, 6, f.area());
                self.overlay_rect = area;
                f.render_widget(Clear, area);
                let block = Block::default()
                    .title("Full Reindex")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(theme.accent.to_ratatui()))
                    .style(theme.base_style());
                let inner = block.inner(area);
                f.render_widget(block, area);
                f.render_widget(
                    Paragraph::new("\n  This may take a while.").style(theme.base_style()),
                    inner,
                );
                let focused = match focused_button {
                    ConfirmButton::Cancel => 0,
                    ConfirmButton::Confirm => 1,
                };
                self.reindex_buttons.set_focused(Some(focused));
                self.reindex_buttons.render(f, button_line(inner), theme);
            }

            Overlay::ConfirmSave { focused_button } => {
                let area = fixed_centered_rect(44, 6, f.area());
                self.overlay_rect = area;
                f.render_widget(Clear, area);
                let block = Block::default()
                    .title("Save Preferences?")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(theme.accent.to_ratatui()))
                    .style(theme.base_style());
                let inner = block.inner(area);
                f.render_widget(block, area);
                f.render_widget(
                    Paragraph::new("\n  You have unsaved changes.").style(theme.base_style()),
                    inner,
                );
                let focused = match focused_button {
                    SaveButton::Save => 0,
                    SaveButton::Discard => 1,
                };
                self.save_buttons.set_focused(Some(focused));
                self.save_buttons.render(f, button_line(inner), theme);
            }

            Overlay::IndexingProgress(state) => {
                render_indexing_overlay(
                    f,
                    state,
                    &mut self.throbber_state,
                    theme,
                    "Reindex in progress…",
                );
            }

            Overlay::VaultConflict(msg) => {
                let area = fixed_centered_rect(60, 9, f.area());
                f.render_widget(Clear, area);
                let block = Block::default()
                    .title("Vault Error")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(theme.accent.to_ratatui()))
                    .style(theme.base_style());
                let inner = block.inner(area);
                f.render_widget(block, area);
                f.render_widget(
                    Paragraph::new(format!("\n  {}\n\n  [ OK ]", msg))
                        .style(theme.base_style())
                        .wrap(Wrap { trim: false }),
                    inner,
                );
            }
        }
    }
}

#[cfg(test)]
mod file_browser_tests {
    use super::*;
    use std::fs;

    fn make_temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("kimun_test_{}", name));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn load_returns_only_directories() {
        let root = make_temp_dir("fb_only_dirs");
        fs::create_dir(root.join("alpha")).unwrap();
        fs::create_dir(root.join("beta")).unwrap();
        fs::write(root.join("note.md"), b"text").unwrap();
        let state = FileBrowserState::load(root.clone());
        assert_eq!(state.entries.len(), 2);
        assert!(state.entries.iter().all(|e| e.is_dir()));
    }

    #[test]
    fn load_sorts_alphabetically() {
        let root = make_temp_dir("fb_sorted");
        fs::create_dir(root.join("zebra")).unwrap();
        fs::create_dir(root.join("alpha")).unwrap();
        fs::create_dir(root.join("mango")).unwrap();
        let state = FileBrowserState::load(root.clone());
        let names: Vec<_> = state
            .entries
            .iter()
            .map(|e| e.file_name().unwrap().to_str().unwrap().to_string())
            .collect();
        assert_eq!(names, vec!["alpha", "mango", "zebra"]);
    }

    #[test]
    fn load_handles_empty_directory() {
        let root = make_temp_dir("fb_empty");
        let state = FileBrowserState::load(root.clone());
        assert_eq!(state.current_path, root);
        assert!(state.entries.is_empty());
        // has_parent is true for a temp dir, so the ".." entry exists → selected = Some(0)
        assert!(state.has_parent);
        assert_eq!(state.list_state.selected(), Some(0));
    }

    #[test]
    fn load_root_has_no_parent_entry() {
        let state = FileBrowserState::load(PathBuf::from("/"));
        assert!(!state.has_parent);
        // Only real entries; if none, selection is None
        if state.entries.is_empty() {
            assert_eq!(state.list_state.selected(), None);
        } else {
            assert_eq!(state.list_state.selected(), Some(0));
        }
    }

    #[test]
    fn navigate_into_updates_path_and_reloads() {
        let root = make_temp_dir("fb_nav");
        let sub = root.join("sub");
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir(sub.join("child")).unwrap();
        let mut state = FileBrowserState::load(root.clone());
        state.navigate_into(sub.clone());
        assert_eq!(state.current_path, sub);
        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.entries[0].file_name().unwrap(), "child");
    }

    #[test]
    fn go_up_updates_to_parent() {
        let root = make_temp_dir("fb_go_up");
        let sub = root.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let mut state = FileBrowserState::load(sub.clone());
        state.go_up();
        assert_eq!(state.current_path, root);
    }
}

#[cfg(test)]
mod settings_screen_tests {
    use std::sync::{Arc, RwLock};
    use std::time::Duration;

    use super::*;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
    use tokio::sync::mpsc::unbounded_channel;

    fn key(code: KeyCode) -> InputEvent {
        InputEvent::Key(KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        })
    }

    fn shared_defaults() -> SharedSettings {
        Arc::new(RwLock::new(AppSettings::default()))
    }

    fn make_screen() -> PreferencesScreen {
        PreferencesScreen::new(shared_defaults())
    }

    #[tokio::test]
    async fn the_ai_provider_and_wiki_sections_follow_editor_in_the_sidebar() {
        let (tx, _rx) = unbounded_channel();
        let mut screen = make_screen();
        assert_eq!(SECTIONS.last(), Some(&PreferencesSection::Wiki));
        screen.section = PreferencesSection::Editor;
        screen.focus = PreferencesFocus::Sidebar;
        screen.handle_input(&key(KeyCode::Down), &tx);
        assert_eq!(screen.section, PreferencesSection::Llm);
        screen.handle_input(&key(KeyCode::Down), &tx);
        assert_eq!(screen.section, PreferencesSection::Wiki);
        screen.handle_input(&key(KeyCode::Down), &tx);
        assert_eq!(screen.section, PreferencesSection::Workspaces);
        screen.handle_input(&key(KeyCode::Up), &tx);
        assert_eq!(screen.section, PreferencesSection::Wiki);
    }

    #[tokio::test]
    async fn an_ai_provider_edit_asks_to_save_on_esc() {
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        screen.section = PreferencesSection::Llm;
        screen.focus = PreferencesFocus::Content;
        // Provider row, then the model field.
        screen.handle_input(&key(KeyCode::Right), &tx);
        screen.handle_input(&key(KeyCode::Down), &tx);
        for c in "gpt".chars() {
            screen.handle_input(&key(KeyCode::Char(c)), &tx);
        }
        assert!(screen.llm.dirty());
        screen.handle_input(&key(KeyCode::Esc), &tx);
        assert!(matches!(screen.overlay, Overlay::ConfirmSave { .. }));
        assert!(rx.try_recv().is_err(), "nothing closed or saved yet");
    }

    /// A screen on temp files only: the config, `llm.toml`, and a vault
    /// named `main` that is the current workspace.
    fn screen_on_temp_files(dir: &tempfile::TempDir) -> PreferencesScreen {
        let vault = dir.path().join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        let mut settings = AppSettings::default();
        settings.config_file = Some(dir.path().join("config.toml"));
        settings.llm_path = Some(
            kimun_core::system::SystemPath::try_absolute(dir.path().join("llm.toml")).unwrap(),
        );
        let mut wc = crate::settings::workspace_config::WorkspaceConfig::new_empty();
        wc.registry.add("main", vault).unwrap();
        settings.workspace_config = Some(wc);
        let mut screen = PreferencesScreen::new(Arc::new(RwLock::new(settings)));
        screen.section = PreferencesSection::Llm;
        screen.focus = PreferencesFocus::Content;
        screen
    }

    #[tokio::test]
    async fn the_card_checkbox_alone_makes_the_screen_dirty() {
        let (tx, _rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut screen = screen_on_temp_files(&dir);
        assert!(screen.retrieval.enabled());
        assert!(!screen.changed());
        // Up from the provider row wraps to the card row.
        screen.handle_input(&key(KeyCode::Up), &tx);
        screen.handle_input(&key(KeyCode::Char(' ')), &tx);
        assert!(!screen.retrieval.write_cards());
        assert!(screen.changed());
        screen.handle_input(&key(KeyCode::Esc), &tx);
        assert!(matches!(screen.overlay, Overlay::ConfirmSave { .. }));
    }

    #[tokio::test]
    async fn entering_the_section_reads_the_switch_of_the_current_workspace() {
        let (tx, _rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut screen = screen_on_temp_files(&dir);
        let other = tempfile::TempDir::new().unwrap();
        {
            let mut s = screen.settings.write().unwrap();
            let wc = s.workspace_config.as_mut().unwrap();
            wc.registry
                .add("other", other.path().to_path_buf())
                .unwrap();
            wc.registry.switch("other").unwrap();
        }
        screen.goto(PreferencesSection::Editor, &tx);
        screen.goto(PreferencesSection::Llm, &tx);
        let expected = kimun_core::system::SystemPath::try_absolute(other.path()).unwrap();
        assert_eq!(screen.retrieval_workspace, Some(expected));
    }

    /// A card change made for one vault is dropped when the workspace
    /// changes inside Preferences before Save, and the row says so. The
    /// next change of the switch takes the notice away.
    #[tokio::test]
    async fn a_dropped_card_change_says_so() {
        let (tx, _rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut screen = screen_on_temp_files(&dir);
        screen.handle_input(&key(KeyCode::Up), &tx);
        screen.handle_input(&key(KeyCode::Char(' ')), &tx);
        assert!(screen.retrieval.dirty());
        assert_eq!(screen.retrieval.notice(), None);
        let other = tempfile::TempDir::new().unwrap();
        {
            let mut s = screen.settings.write().unwrap();
            let wc = s.workspace_config.as_mut().unwrap();
            wc.registry
                .add("other", other.path().to_path_buf())
                .unwrap();
            wc.registry.switch("other").unwrap();
        }
        screen.goto(PreferencesSection::Editor, &tx);
        screen.goto(PreferencesSection::Llm, &tx);
        assert!(!screen.retrieval.dirty(), "the change is dropped");
        assert_eq!(screen.retrieval.notice(), Some(prefs::WRITE_CARDS_DROPPED));
        let flat = drawn(&mut screen);
        assert!(flat.contains("unsaved change to this switch"), "{flat}");
        // A vault change with nothing unsaved says nothing.
        {
            let mut s = screen.settings.write().unwrap();
            let wc = s.workspace_config.as_mut().unwrap();
            wc.registry.switch("main").unwrap();
        }
        screen.goto(PreferencesSection::Editor, &tx);
        screen.goto(PreferencesSection::Llm, &tx);
        assert_eq!(screen.retrieval.notice(), None);
    }

    #[tokio::test]
    async fn a_paste_reaches_the_key_field_through_the_screen() {
        let (tx, _rx) = unbounded_channel();
        let mut screen = make_screen();
        screen.section = PreferencesSection::Llm;
        screen.focus = PreferencesFocus::Content;
        // The model field: type a model, then move to the key field.
        screen.handle_input(&key(KeyCode::Down), &tx);
        screen.handle_input(&key(KeyCode::Char('m')), &tx);
        screen.handle_input(&key(KeyCode::Down), &tx);
        let r = screen.handle_input(&InputEvent::Paste("sk-1\n".into()), &tx);
        assert_eq!(r, EventState::Consumed);
        assert!(screen.llm.dirty());
        assert!(screen.changed());
    }

    #[tokio::test]
    async fn save_writes_the_key_and_the_card_switch() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let (tx, mut rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut screen = screen_on_temp_files(&dir);
        // Model, then the key field, then the card row (no saved key, so no
        // "Remove key" row).
        screen.handle_input(&key(KeyCode::Down), &tx);
        screen.handle_input(&key(KeyCode::Char('m')), &tx);
        screen.handle_input(&key(KeyCode::Down), &tx);
        for c in "sk-1".chars() {
            screen.handle_input(&key(KeyCode::Char(c)), &tx);
        }
        screen.handle_input(&key(KeyCode::Down), &tx);
        screen.handle_input(&key(KeyCode::Char(' ')), &tx);
        assert!(screen.changed());

        screen.do_save(&tx);
        assert!(matches!(rx.try_recv(), Ok(AppMessage::PreferencesSaved)));
        let llm_path = screen.settings.read().unwrap().llm_path.clone().unwrap();
        let view = crate::agent::config::load_file_at(&llm_path)
            .unwrap()
            .expect("llm.toml written");
        assert_eq!(view.fields.model, "m");
        assert!(view.has_file_key, "the key went into the same write");
        let vault = kimun_core::system::SystemPath::try_absolute(dir.path().join("vault")).unwrap();
        assert!(
            !kimun_core::read_retrieval_settings_blocking(&vault)
                .unwrap()
                .write_cards
        );
        assert!(!screen.changed());

        // The typed key left the field.
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        terminal.draw(|f| screen.render(f)).unwrap();
        let flat: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(
            !flat.contains(crate::components::single_line_input::MASK_CHAR),
            "{flat}"
        );
        assert!(flat.contains(prefs::KEY_PLACEHOLDER_SAVED), "{flat}");
    }

    /// Make the card switch's write fail: a folder sits where
    /// `.kimun/retrieval.toml` goes, so core cannot read or replace it.
    fn block_card_write(dir: &tempfile::TempDir) -> PathBuf {
        let blocker = dir
            .path()
            .join("vault")
            .join(".kimun")
            .join("retrieval.toml");
        std::fs::create_dir_all(&blocker).unwrap();
        blocker
    }

    /// The screen drawn, as one string.
    fn drawn(screen: &mut PreferencesScreen) -> String {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        terminal.draw(|f| screen.render(f)).unwrap();
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    /// A Save that writes `llm.toml` and then fails on the card switch shows
    /// the error, writes no settings and keeps the screen open. The typed key
    /// is saved, so its field is cleared. The card change stays: Esc asks
    /// to save it, and Discard closes, which opens a new editor that reads
    /// the new `llm.toml`. A retried Save writes the card change.
    #[tokio::test]
    async fn a_failed_card_write_after_the_key_shows_the_error_and_keeps_the_edit() {
        use crate::components::single_line_input::MASK_CHAR;
        let (tx, mut rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut screen = screen_on_temp_files(&dir);
        screen.handle_input(&key(KeyCode::Down), &tx);
        screen.handle_input(&key(KeyCode::Char('m')), &tx);
        screen.handle_input(&key(KeyCode::Down), &tx);
        for c in "sk-1".chars() {
            screen.handle_input(&key(KeyCode::Char(c)), &tx);
        }
        screen.handle_input(&key(KeyCode::Down), &tx);
        screen.handle_input(&key(KeyCode::Char(' ')), &tx);
        let blocker = block_card_write(&dir);

        screen.do_save(&tx);
        let msg = rx.try_recv().expect("the failure is reported");
        assert!(rx.try_recv().is_err(), "no PreferencesSaved");
        screen.handle_app_message(msg, &tx).await;
        assert!(matches!(
            screen.overlay,
            Overlay::IndexingProgress(IndexingProgressState::Failed(_))
        ));
        assert!(
            !dir.path().join("config.toml").exists(),
            "the settings are not written"
        );
        let llm_path = screen.settings.read().unwrap().llm_path.clone().unwrap();
        let view = crate::agent::config::load_file_at(&llm_path)
            .unwrap()
            .expect("llm.toml written");
        assert!(view.has_file_key);
        assert!(!screen.llm.dirty());
        assert!(screen.retrieval.dirty(), "the card change stays");
        screen.handle_input(&key(KeyCode::Esc), &tx);
        assert!(matches!(screen.overlay, Overlay::None));
        let flat = drawn(&mut screen);
        assert!(
            !flat.contains(MASK_CHAR),
            "the key field is cleared: {flat}"
        );
        assert!(flat.contains(prefs::KEY_PLACEHOLDER_SAVED), "{flat}");

        // Esc asks, Discard closes: the app opens a new editor on close.
        screen.handle_input(&key(KeyCode::Esc), &tx);
        assert!(matches!(screen.overlay, Overlay::ConfirmSave { .. }));
        screen.handle_input(&key(KeyCode::Right), &tx);
        screen.handle_input(&key(KeyCode::Enter), &tx);
        assert!(matches!(rx.try_recv(), Ok(AppMessage::ClosePreferences)));

        // A retry instead writes the card change and saves.
        std::fs::remove_dir(&blocker).unwrap();
        screen.do_save(&tx);
        assert!(matches!(rx.try_recv(), Ok(AppMessage::PreferencesSaved)));
        let vault = kimun_core::system::SystemPath::try_absolute(dir.path().join("vault")).unwrap();
        assert!(
            !kimun_core::read_retrieval_settings_blocking(&vault)
                .unwrap()
                .write_cards
        );
    }

    #[tokio::test]
    async fn the_wiki_section_without_a_vault_says_so_and_tab_returns_to_the_sidebar() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        screen.section = PreferencesSection::Llm;
        screen.handle_input(&key(KeyCode::Down), &tx);
        screen.handle_input(&key(KeyCode::Enter), &tx);
        assert_eq!(screen.focus, PreferencesFocus::Content);
        let mut terminal = Terminal::new(TestBackend::new(100, 50)).unwrap();
        terminal.draw(|f| screen.render(f)).unwrap();
        let flat: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(flat.contains("Needs an open workspace."));
        // The section is off without a vault: Tab leaves it.
        screen.handle_input(&key(KeyCode::Tab), &tx);
        assert_eq!(screen.focus, PreferencesFocus::Sidebar);
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn tab_walks_the_wiki_fields_before_it_leaves_the_section() {
        let dir = tempfile::TempDir::new().unwrap();
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        let target = kimun_core::system::SystemPath::try_absolute(dir.path()).unwrap();
        screen.section = PreferencesSection::Wiki;
        screen.wiki_section.enter(
            Some((
                kimun_core::workspace::Workspace::new("test", target.clone()),
                target,
            )),
            &tx,
        );
        let Some(AppMessage::WikiLoaded { workspace, loaded }) = rx.recv().await else {
            panic!("expected a read result");
        };
        screen.wiki_section.on_loaded(&workspace, loaded);
        screen.focus = PreferencesFocus::Content;
        for want in 1..=5 {
            screen.handle_input(&key(KeyCode::Tab), &tx);
            assert_eq!(screen.focus, PreferencesFocus::Content);
            assert_eq!(screen.wiki_section.focus(), want);
        }
        screen.handle_input(&key(KeyCode::Tab), &tx);
        assert_eq!(screen.focus, PreferencesFocus::Sidebar);
    }

    #[tokio::test]
    async fn esc_after_typing_in_a_wiki_field_leaves_without_applying() {
        let dir = tempfile::TempDir::new().unwrap();
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        let target = kimun_core::system::SystemPath::try_absolute(dir.path()).unwrap();
        screen.section = PreferencesSection::Wiki;
        screen.wiki_section.enter(
            Some((
                kimun_core::workspace::Workspace::new("test", target.clone()),
                target,
            )),
            &tx,
        );
        let Some(AppMessage::WikiLoaded { workspace, loaded }) = rx.recv().await else {
            panic!("expected a read result");
        };
        screen.wiki_section.on_loaded(&workspace, loaded);
        screen.focus = PreferencesFocus::Content;
        screen.handle_input(&key(KeyCode::Char('x')), &tx);
        assert!(screen.wiki_section.settings().is_edited());
        let before = screen.settings.read().unwrap().clone();
        screen.handle_input(&key(KeyCode::Esc), &tx);
        assert_eq!(*screen.settings.read().unwrap(), before);
        assert!(matches!(rx.try_recv(), Ok(AppMessage::ClosePreferences)));
        assert!(rx.try_recv().is_err(), "nothing applied, no error");
        assert!(!dir.path().join(".kimun/wiki.toml").exists());
    }

    #[tokio::test]
    async fn a_wiki_result_for_a_vault_the_settings_no_longer_name_unlocks_the_section() {
        let dir = tempfile::TempDir::new().unwrap();
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        let target = kimun_core::system::SystemPath::try_absolute(dir.path()).unwrap();
        screen.section = PreferencesSection::Wiki;
        screen.wiki_section.enter(
            Some((
                kimun_core::workspace::Workspace::new("test", target.clone()),
                target,
            )),
            &tx,
        );
        let msg = rx.recv().await.unwrap();
        // The settings name no vault, so the screen drops every result.
        screen.handle_app_message(msg, &tx).await;
        assert!(!screen.wiki_section.busy(), "a dropped read unlocks");
    }

    // ── Workspace changes are written at once ───────────────────────────────

    /// A config on disk in `dir` with workspace "a" (current, folder `a`)
    /// and "b" (folder `b`), and its shared settings.
    fn settings_on_disk(dir: &tempfile::TempDir) -> SharedSettings {
        let mut s = AppSettings::load_from_file(dir.path().join("config.toml")).unwrap();
        for name in ["a", "b"] {
            let folder = dir.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            s.update_registry(|r| r.add(name, folder)).unwrap();
        }
        Arc::new(RwLock::new(s))
    }

    /// A screen over `settings`, on the Workspaces section's list.
    fn workspaces_screen(settings: SharedSettings) -> PreferencesScreen {
        let mut screen = PreferencesScreen::new(settings);
        screen.section = PreferencesSection::Workspaces;
        screen.focus = PreferencesFocus::Content;
        screen
    }

    /// The config in `dir` as it is on disk now.
    fn on_disk(dir: &tempfile::TempDir) -> AppSettings {
        AppSettings::load_from_file(dir.path().join("config.toml")).unwrap()
    }

    /// The folder of workspace `name` in `s`.
    fn folder_of(s: &AppSettings, name: &str) -> Option<PathBuf> {
        s.registry().get(name).map(|e| e.effective_path().clone())
    }

    /// Select the row of workspace `name`.
    fn select(screen: &mut PreferencesScreen, name: &str, tx: &AppTx) {
        for _ in 0..10 {
            if screen.workspaces_section.selected_name() == Some(name) {
                return;
            }
            screen.handle_input(&key(KeyCode::Down), tx);
        }
        panic!("no row for '{name}'");
    }

    fn type_text(screen: &mut PreferencesScreen, text: &str, tx: &AppTx) {
        for c in text.chars() {
            screen.handle_input(&key(KeyCode::Char(c)), tx);
        }
    }

    /// Add workspace `name` at `folder` through the section: the name, then
    /// the folder the picker chose.
    fn add_through_the_section(
        screen: &mut PreferencesScreen,
        name: &str,
        folder: PathBuf,
        tx: &AppTx,
    ) {
        std::fs::create_dir_all(&folder).unwrap();
        screen.handle_input(&key(KeyCode::Char('n')), tx);
        type_text(screen, name, tx);
        screen.handle_input(&key(KeyCode::Enter), tx);
        screen.confirm_file_browser(folder, tx);
    }

    /// Point the selected workspace at `folder` through the picker.
    fn choose_folder_for(screen: &mut PreferencesScreen, name: &str, folder: PathBuf, tx: &AppTx) {
        std::fs::create_dir_all(&folder).unwrap();
        select(screen, name, tx);
        screen.handle_input(&key(KeyCode::Char('b')), tx);
        screen.confirm_file_browser(folder, tx);
    }

    #[tokio::test]
    async fn a_new_workspace_is_on_disk_before_save() {
        let (tx, _rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut screen = workspaces_screen(settings_on_disk(&dir));

        add_through_the_section(&mut screen, "new", dir.path().join("new"), &tx);

        assert!(on_disk(&dir).registry().contains("new"));
        assert!(
            !screen.changed(),
            "Save and Discard see no workspace change"
        );
    }

    /// Delete the row of workspace `name` through the section: `d`, then `y`.
    fn delete_through_the_section(screen: &mut PreferencesScreen, name: &str, tx: &AppTx) {
        select(screen, name, tx);
        screen.handle_input(&key(KeyCode::Char('d')), tx);
        screen.handle_input(&key(KeyCode::Char('y')), tx);
    }

    /// Another app (the CLI, the GUI) points the disk at workspace `name`.
    fn another_app_switches_to(dir: &tempfile::TempDir, name: &str) {
        on_disk(dir).switch_workspace(name).unwrap();
    }

    #[tokio::test]
    async fn the_open_workspace_is_refused_when_the_disk_points_elsewhere() {
        let (tx, _rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let settings = settings_on_disk(&dir);
        let mut screen = workspaces_screen(settings);
        another_app_switches_to(&dir, "b");

        delete_through_the_section(&mut screen, "a", &tx);

        assert_eq!(
            screen.workspaces_section.error(),
            Some("Workspace 'a' is the current workspace. Switch to another one first.")
        );
        assert!(on_disk(&dir).registry().contains("a"));
        assert!(screen.settings.read().unwrap().registry().contains("a"));
    }

    #[tokio::test]
    async fn a_workspace_current_only_on_disk_is_deleted() {
        let (tx, _rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let settings = settings_on_disk(&dir);
        let mut screen = workspaces_screen(settings);
        another_app_switches_to(&dir, "b");

        delete_through_the_section(&mut screen, "b", &tx);

        assert_eq!(screen.workspaces_section.error(), None);
        let disk = on_disk(&dir);
        assert!(!disk.registry().contains("b"));
        assert_eq!(disk.registry().current_name(), Some("a"));
        let own = screen.settings.read().unwrap();
        assert!(!own.registry().contains("b"));
        assert_eq!(own.registry().current_name(), Some("a"));
    }

    #[tokio::test]
    async fn discard_keeps_a_removed_workspace_removed() {
        let (tx, mut rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let settings = settings_on_disk(&dir);
        let index = settings.read().unwrap().index_for("b");
        std::fs::write(index.path().as_path(), b"index").unwrap();
        let mut screen = workspaces_screen(settings);

        select(&mut screen, "b", &tx);
        screen.handle_input(&key(KeyCode::Char('d')), &tx);
        screen.handle_input(&key(KeyCode::Char('y')), &tx);
        // Another change, so Esc asks, then Discard.
        screen
            .settings
            .write()
            .unwrap()
            .set_theme("Gruvbox Light".to_string());
        screen.handle_input(&key(KeyCode::Esc), &tx);
        screen.handle_input(&key(KeyCode::Right), &tx);
        screen.handle_input(&key(KeyCode::Enter), &tx);

        assert!(matches!(rx.try_recv(), Ok(AppMessage::ClosePreferences)));
        assert!(!screen.settings.read().unwrap().registry().contains("b"));
        assert!(!on_disk(&dir).registry().contains("b"));
        assert!(!index.exists(), "the Index file is gone");
    }

    #[tokio::test]
    async fn a_rename_refused_for_a_name_in_use_shows_the_error() {
        let (tx, _rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut screen = workspaces_screen(settings_on_disk(&dir));

        select(&mut screen, "a", &tx);
        screen.handle_input(&key(KeyCode::Char('r')), &tx);
        screen.handle_input(&key(KeyCode::Backspace), &tx);
        type_text(&mut screen, "b", &tx);
        screen.handle_input(&key(KeyCode::Enter), &tx);

        assert_eq!(
            screen.workspaces_section.error(),
            Some("Workspace 'b' already exists.")
        );
        let disk = on_disk(&dir);
        assert!(disk.registry().contains("a") && disk.registry().contains("b"));
    }

    #[tokio::test]
    async fn moving_the_current_workspace_writes_only_after_indexing() {
        let (tx, mut rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut screen = workspaces_screen(settings_on_disk(&dir));
        let old = folder_of(&on_disk(&dir), "a");
        let moved = dir.path().join("moved");
        std::fs::create_dir_all(&moved).unwrap();
        std::fs::write(moved.join("note.md"), "# Note\n").unwrap();

        choose_folder_for(&mut screen, "a", moved, &tx);

        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let indexed = loop {
            let msg = tokio::time::timeout_at(deadline, rx.recv())
                .await
                .expect("timed out: the new folder was never indexed")
                .expect("channel closed");
            if let AppMessage::VaultIndexed(outcome) = msg {
                break outcome;
            }
        };
        assert!(matches!(indexed, IndexOutcome::Done(_)), "{indexed:?}");
        assert_eq!(folder_of(&on_disk(&dir), "a"), old, "nothing written yet");

        screen
            .handle_app_message(AppMessage::VaultIndexed(indexed), &tx)
            .await;

        let after = folder_of(&on_disk(&dir), "a").unwrap();
        assert!(after.ends_with("moved"), "{after:?}");
        assert_eq!(
            folder_of(&screen.settings.read().unwrap(), "a").as_ref(),
            Some(&after)
        );
        assert!(!screen.settings.read().unwrap().needs_indexing());
        let mut reopened = false;
        while let Ok(msg) = rx.try_recv() {
            reopened |= matches!(msg, AppMessage::PreferencesSaved);
        }
        assert!(reopened, "the app opens the vault again");
    }

    #[tokio::test]
    async fn a_failed_index_pass_leaves_the_path_unchanged() {
        let (tx, mut rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut screen = workspaces_screen(settings_on_disk(&dir));
        let old = folder_of(&on_disk(&dir), "a");

        choose_folder_for(&mut screen, "a", dir.path().join("moved"), &tx);
        screen
            .handle_app_message(
                AppMessage::VaultIndexed(IndexOutcome::Failed("disk error".to_string())),
                &tx,
            )
            .await;

        assert_eq!(folder_of(&on_disk(&dir), "a"), old);
        assert_eq!(folder_of(&screen.settings.read().unwrap(), "a"), old);
        let error = screen.workspaces_section.error().unwrap_or_default();
        assert!(error.contains("disk error"), "{error:?}");
        while let Ok(msg) = rx.try_recv() {
            assert!(!matches!(msg, AppMessage::PreferencesSaved));
        }
    }

    /// The row's switch goes through the app (`WorkspaceSwitched`), which
    /// switches on disk: a workspace added a moment ago must be there.
    #[tokio::test]
    async fn switching_to_a_workspace_just_added_in_preferences_works() {
        let (tx, mut rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut app = crate::app::App::from_settings(settings_on_disk(&dir)).await;
        let mut screen = workspaces_screen(app.settings.clone());

        add_through_the_section(&mut screen, "new", dir.path().join("new"), &tx);
        select(&mut screen, "new", &tx);
        while rx.try_recv().is_ok() {}
        screen.handle_input(&key(KeyCode::Enter), &tx);
        let switched = rx.try_recv().expect("the row's switch");
        assert!(matches!(&switched, AppMessage::WorkspaceSwitched(n) if n == "new"));
        crate::app::handle_app_message(switched, &mut app, &tx)
            .await
            .unwrap();

        assert_eq!(
            app.settings.read().unwrap().current_workspace_name(),
            Some("new".to_string())
        );
        assert_eq!(on_disk(&dir).registry().current_name(), Some("new"));
    }

    #[test]
    fn esc_sends_close_settings_when_no_changes() {
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        screen.handle_input(&key(KeyCode::Esc), &tx);
        let msg = rx.try_recv().expect("expected message");
        assert!(matches!(msg, AppMessage::ClosePreferences));
    }

    #[test]
    fn esc_shows_confirm_save_when_settings_changed() {
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        screen
            .settings
            .write()
            .unwrap()
            .set_theme("Gruvbox Light".to_string());
        screen.handle_input(&key(KeyCode::Esc), &tx);
        assert!(rx.try_recv().is_err(), "no message should be sent yet");
        assert!(matches!(screen.overlay, Overlay::ConfirmSave { .. }));
    }

    #[test]
    fn confirm_save_discard_sends_close_settings() {
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        screen
            .settings
            .write()
            .unwrap()
            .set_theme("Gruvbox Light".to_string());
        screen.overlay = Overlay::ConfirmSave {
            focused_button: SaveButton::Discard,
        };
        screen.handle_input(&key(KeyCode::Enter), &tx);
        let msg = rx.try_recv().expect("expected message");
        assert!(matches!(msg, AppMessage::ClosePreferences));
    }

    #[test]
    fn confirm_save_save_sends_settings_saved() {
        let (tx, mut rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let settings = AppSettings::load_from_file(dir.path().join("config.toml")).unwrap();
        let mut screen = PreferencesScreen::new(Arc::new(RwLock::new(settings)));
        screen
            .settings
            .write()
            .unwrap()
            .set_theme("Gruvbox Light".to_string());
        screen.overlay = Overlay::ConfirmSave {
            focused_button: SaveButton::Save,
        };
        screen.handle_input(&key(KeyCode::Enter), &tx);
        let msg = rx.try_recv().expect("expected message");
        assert!(matches!(msg, AppMessage::PreferencesSaved));
        assert!(rx.try_recv().is_err());
    }

    /// A Full reindex that fails says so in its overlay.
    #[tokio::test]
    async fn vault_indexed_failed_without_a_move_shows_failed() {
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        screen.overlay = Overlay::IndexingProgress(IndexingProgressState::Running {
            work: tokio::spawn(async {}),
            ticker: tokio::spawn(async {}),
        });
        screen
            .handle_app_message(
                AppMessage::VaultIndexed(IndexOutcome::Failed("disk error".to_string())),
                &tx,
            )
            .await;
        assert!(rx.try_recv().is_err(), "nothing saved or closed");
        assert!(matches!(
            screen.overlay,
            Overlay::IndexingProgress(IndexingProgressState::Failed(_))
        ));
    }

    #[tokio::test]
    async fn vault_indexed_done_without_a_move_shows_done() {
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        screen.overlay = Overlay::IndexingProgress(IndexingProgressState::Running {
            work: tokio::spawn(async {}),
            ticker: tokio::spawn(async {}),
        });
        screen
            .handle_app_message(
                AppMessage::VaultIndexed(IndexOutcome::Done(Duration::from_secs(2))),
                &tx,
            )
            .await;
        assert!(rx.try_recv().is_err(), "no auto-close without a move");
        assert!(matches!(
            screen.overlay,
            Overlay::IndexingProgress(IndexingProgressState::Done(_))
        ));
    }

    /// The app owns a conflict (it swaps in a fresh Preferences with the
    /// error): this screen neither saves nor reports anything for it.
    #[tokio::test]
    async fn vault_indexed_conflict_neither_saves_nor_reports() {
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        screen
            .handle_app_message(
                AppMessage::VaultIndexed(IndexOutcome::Conflict("a vs A".to_string())),
                &tx,
            )
            .await;
        assert!(rx.try_recv().is_err(), "no PreferencesSaved on a conflict");
    }

    /// A new folder with a case clash: the move is refused and said, and the
    /// app keeps its open vault (no `Conflict` reaches it).
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_move_onto_a_clashing_folder_is_refused() {
        let (tx, mut rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let mut screen = workspaces_screen(settings_on_disk(&dir));
        let old = folder_of(&on_disk(&dir), "a");
        let clash = dir.path().join("clash");
        std::fs::create_dir_all(&clash).unwrap();
        std::fs::write(clash.join("note.md"), "a").unwrap();
        std::fs::write(clash.join("Note.md"), "b").unwrap();

        screen.choose_folder("a", clash, &tx);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let outcome = loop {
            let msg = tokio::time::timeout_at(deadline, rx.recv())
                .await
                .expect("timed out waiting for the index pass")
                .expect("channel closed");
            if let AppMessage::VaultIndexed(outcome) = msg {
                break outcome;
            }
        };
        assert!(matches!(outcome, IndexOutcome::Failed(_)), "{outcome:?}");
        screen
            .handle_app_message(AppMessage::VaultIndexed(outcome), &tx)
            .await;

        assert_eq!(folder_of(&on_disk(&dir), "a"), old);
        assert!(
            screen
                .workspaces_section
                .error()
                .is_some_and(|e| e.starts_with("Couldn't index the workspace")),
            "{:?}",
            screen.workspaces_section.error()
        );
    }

    /// The first workspace is current at once. Leaving the screen opens it,
    /// as a Save did.
    #[tokio::test]
    async fn closing_after_the_first_workspace_opens_it() {
        let (tx, mut rx) = unbounded_channel();
        let dir = tempfile::TempDir::new().unwrap();
        let settings = AppSettings::load_from_file(dir.path().join("config.toml")).unwrap();
        let mut screen = workspaces_screen(Arc::new(RwLock::new(settings)));

        // The field starts with the first workspace's name.
        add_through_the_section(&mut screen, "", dir.path().join("notes"), &tx);
        while rx.try_recv().is_ok() {}
        screen.handle_input(&key(KeyCode::Esc), &tx);

        assert!(matches!(rx.try_recv(), Ok(AppMessage::PreferencesSaved)));
        assert_eq!(
            on_disk(&dir).registry().current_name(),
            Some(prefs::FIRST_WORKSPACE_NAME)
        );
    }

    /// A reindex with no workspace reports `Failed`, as `VaultIndexed`.
    #[tokio::test]
    async fn fast_reindex_without_a_workspace_sends_vault_indexed_failed() {
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        screen
            .handle_app_message(AppMessage::TriggerFastReindex, &tx)
            .await;
        assert!(matches!(
            rx.try_recv(),
            Ok(AppMessage::VaultIndexed(IndexOutcome::Failed(_)))
        ));
    }

    #[test]
    fn esc_blocked_while_indexing_running() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, mut rx) = unbounded_channel();
        let mut screen = make_screen();
        screen.overlay = Overlay::IndexingProgress(IndexingProgressState::Running {
            work: rt.spawn(async {}),
            ticker: rt.spawn(async {}),
        });
        screen.handle_input(&key(KeyCode::Esc), &tx);
        assert!(rx.try_recv().is_err(), "Esc must be blocked while indexing");
    }

    #[tokio::test]
    async fn confirm_full_reindex_esc_closes_overlay() {
        let (tx, _rx) = unbounded_channel();
        let mut screen = make_screen();
        screen.overlay = Overlay::ConfirmFullReindex {
            focused_button: ConfirmButton::Cancel,
        };
        screen.handle_input(&key(KeyCode::Esc), &tx);
        assert!(matches!(screen.overlay, Overlay::None));
    }

    #[test]
    fn new_with_error_sets_vault_conflict_overlay_with_message() {
        let screen =
            PreferencesScreen::new_with_error(shared_defaults(), "test error msg".to_string());
        match screen.overlay {
            Overlay::VaultConflict(ref msg) => {
                assert_eq!(msg, "test error msg");
            }
            _ => panic!("expected Overlay::VaultConflict(...)"),
        }
    }
}

#[cfg(test)]
mod mouse_tests {
    use std::sync::{Arc, RwLock};

    use super::*;
    use crate::logic::message::AppMessage;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    fn screen() -> PreferencesScreen {
        PreferencesScreen::new(Arc::new(RwLock::new(AppSettings::default())))
    }

    fn draw(s: &mut PreferencesScreen) -> ratatui::buffer::Buffer {
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        t.draw(|f| s.render(f)).unwrap();
        t.backend().buffer().clone()
    }

    /// Render, then left-click the first cell of `text` shifted by `dx`.
    fn click(s: &mut PreferencesScreen, text: &str, dx: u16) -> UnboundedReceiver<AppMessage> {
        let buf = draw(s);
        let (x, y) = crate::test_support::find_text(&buf, text)
            .unwrap_or_else(|| panic!("{text:?} not drawn"));
        let (tx, rx) = unbounded_channel();
        s.handle_input(&crate::test_support::mouse_down_at(x + dx, y), &tx);
        rx
    }

    /// Let an overlay that just opened accept clicks (past the guard that
    /// drops the tail of the gesture which opened it).
    fn settle_overlay(s: &mut PreferencesScreen) {
        draw(s);
        s.open_guard.closed();
    }

    #[test]
    fn clicking_a_section_switches_to_it() {
        let mut s = screen();
        click(&mut s, "Display", 0);
        assert_eq!(s.section, PreferencesSection::Display);
        assert_eq!(s.focus, PreferencesFocus::Sidebar);
    }

    #[test]
    fn display_checkbox_and_stepper_write_settings() {
        let mut s = screen();
        s.section = PreferencesSection::Display;
        let before = s.settings.read().unwrap().use_nerd_fonts;
        // `  Use Nerd Fonts  [x]` — the checkbox sits 16 cells after the label.
        click(&mut s, "Use Nerd Fonts", 16);
        assert_eq!(s.settings.read().unwrap().use_nerd_fonts, !before);
        assert_eq!(s.focus, PreferencesFocus::Content);

        let delay = s.settings.read().unwrap().leader_timeout_ms;
        click(&mut s, "▶", 0);
        assert_eq!(s.settings.read().unwrap().leader_timeout_ms, delay + 50);
    }

    #[test]
    fn clicking_a_theme_previews_it() {
        let mut s = screen();
        s.section = PreferencesSection::Appearance;
        let current = s.settings.read().unwrap().theme.clone();
        let other = s
            .settings
            .read()
            .unwrap()
            .theme_list()
            .into_iter()
            .map(|t| t.name)
            .find(|n| *n != current)
            .unwrap();
        click(&mut s, &other, 0);
        assert_eq!(s.settings.read().unwrap().theme, other);
    }

    #[test]
    fn sorting_value_cycles_on_click() {
        let mut s = screen();
        s.section = PreferencesSection::Sorting;
        let before = s.settings.read().unwrap().default_sort_field;
        click(&mut s, "[Name]", 1);
        assert_ne!(s.settings.read().unwrap().default_sort_field, before);
    }

    #[test]
    fn editor_backend_steps_on_click() {
        let mut s = screen();
        s.section = PreferencesSection::Editor;
        let before = s.settings.read().unwrap().editor_backend;
        // The second `▶` on screen is the backend's.
        let buf = draw(&mut s);
        let (_, y) = crate::test_support::find_text(&buf, "Editor Backend").unwrap();
        let col = (0..100u16)
            .find(|&c| buf[(c, y + 1)].symbol() == "▶")
            .unwrap();
        let (tx, _rx) = unbounded_channel();
        s.handle_input(&crate::test_support::mouse_down_at(col, y + 1), &tx);
        assert_ne!(s.settings.read().unwrap().editor_backend, before);
    }

    #[test]
    fn reindex_buttons_run_their_reindex() {
        let mut s = screen();
        s.section = PreferencesSection::Indexing;
        s.indexing_section = IndexingSection::new(true);
        let mut rx = click(&mut s, "Full Reindex", 0);
        assert!(matches!(rx.try_recv(), Ok(AppMessage::TriggerFullReindex)));
        let mut rx = click(&mut s, "Fast Reindex", 0);
        assert!(matches!(rx.try_recv(), Ok(AppMessage::TriggerFastReindex)));
    }

    /// The folder picker: a click selects a folder, clicking it again opens
    /// it, and `[c] Choose this folder` picks the folder being shown.
    #[test]
    fn folder_picker_rows_and_choose_chip() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join("inner")).unwrap();
        let mut s = screen();
        s.overlay = Overlay::FileBrowser(FileBrowserState::load(dir.path().to_path_buf()));
        settle_overlay(&mut s);
        click(&mut s, "inner/", 0);
        click(&mut s, "inner/", 0);
        let Overlay::FileBrowser(fb) = &s.overlay else {
            panic!("picker still open")
        };
        assert!(fb.current_path.ends_with("inner"), "re-click opened it");

        click(&mut s, "[c] Choose this folder", 0);
        assert!(
            matches!(s.overlay, Overlay::None),
            "choosing closes the picker"
        );
    }

    /// Moving the pointer over a section is not an edit: settings stay
    /// untouched, so Esc does not ask to save.
    #[test]
    fn hovering_sections_changes_no_settings() {
        let mut s = screen();
        for section in SECTIONS {
            s.section = section;
            draw(&mut s);
            let (tx, _rx) = unbounded_channel();
            for y in (0..30u16).step_by(3) {
                for x in (0..100u16).step_by(7) {
                    s.handle_input(
                        &InputEvent::Mouse(ratatui::crossterm::event::MouseEvent {
                            kind: MouseEventKind::Moved,
                            column: x,
                            row: y,
                            modifiers: KeyModifiers::NONE,
                        }),
                        &tx,
                    );
                }
            }
        }
        assert_eq!(*s.settings.read().unwrap(), s.initial_settings);
    }

    #[test]
    fn workspace_new_chip_starts_creating() {
        let mut s = screen();
        click(&mut s, "[n] New", 0);
        assert_eq!(*s.workspaces_section.mode(), WorkspaceMode::Creating);
    }

    /// The footer's `[Esc]` closes when nothing changed; with a change the
    /// save prompt opens, and its `Discard` button rolls the change back.
    #[test]
    fn footer_esc_and_discard_button() {
        let mut s = screen();
        let mut rx = click(&mut s, "[Esc] Save & Close", 0);
        assert!(matches!(rx.try_recv(), Ok(AppMessage::ClosePreferences)));

        s.section = PreferencesSection::Display;
        click(&mut s, "Use Nerd Fonts", 16);
        click(&mut s, "[Esc] Save & Close", 0);
        assert!(matches!(s.overlay, Overlay::ConfirmSave { .. }));
        settle_overlay(&mut s);
        let mut rx = click(&mut s, "Discard", 0);
        assert!(matches!(rx.try_recv(), Ok(AppMessage::ClosePreferences)));
        assert_eq!(*s.settings.read().unwrap(), s.initial_settings);
    }

    /// Only a left click presses a button: a right-click on `Discard` must
    /// not throw the changes away.
    #[test]
    fn a_right_click_presses_no_button() {
        let mut s = screen();
        s.overlay = Overlay::ConfirmSave {
            focused_button: SaveButton::Save,
        };
        settle_overlay(&mut s);
        let buf = draw(&mut s);
        let (x, y) = crate::test_support::find_text(&buf, "Discard").unwrap();
        let (tx, mut rx) = unbounded_channel();
        s.handle_input(
            &InputEvent::Mouse(ratatui::crossterm::event::MouseEvent {
                kind: MouseEventKind::Down(ratatui::crossterm::event::MouseButton::Right),
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            }),
            &tx,
        );
        assert!(rx.try_recv().is_err());
        assert!(matches!(s.overlay, Overlay::ConfirmSave { .. }));
    }

    /// The second press of the double-click that opened an overlay must not
    /// land on it; a press outside a settled overlay cancels it.
    #[test]
    fn overlay_guard_and_outside_press() {
        let mut s = screen();
        // A click opened it (the guard arms only for mouse opens).
        s.open_guard
            .observe_input(&crate::test_support::mouse_down_at(5, 5));
        s.overlay = Overlay::ConfirmSave {
            focused_button: SaveButton::Save,
        };
        let mut rx = click(&mut s, "Discard", 0);
        assert!(
            rx.try_recv().is_err(),
            "the opening gesture's tail is dropped"
        );
        assert!(matches!(s.overlay, Overlay::ConfirmSave { .. }));

        settle_overlay(&mut s);
        let (tx, _rx) = unbounded_channel();
        s.handle_input(&crate::test_support::mouse_down_at(0, 0), &tx);
        assert!(matches!(s.overlay, Overlay::None), "outside press cancels");
    }

    #[test]
    fn hovering_a_control_highlights_it() {
        let mut s = screen();
        let buf = draw(&mut s);
        let (x, y) = crate::test_support::find_text(&buf, "[n] New").unwrap();
        let (tx, _rx) = unbounded_channel();
        s.handle_input(
            &InputEvent::Mouse(ratatui::crossterm::event::MouseEvent {
                kind: MouseEventKind::Moved,
                column: x + 1,
                row: y,
                modifiers: KeyModifiers::NONE,
            }),
            &tx,
        );
        let buf = draw(&mut s);
        assert_eq!(buf[(x, y)].bg, s.theme.hover().bg.unwrap());
    }
}
