pub use clip_dialog::ClipDialog;
pub use create_note_dialog::CreateNoteDialog;
pub use delete_dialog::DeleteConfirmDialog;
pub use file_ops_menu::FileOpsMenuDialog;
pub use help_dialog::HelpDialog;
pub use info_dialog::InfoDialog;
pub use modal_shell::ModalShell;
pub use move_dialog::MoveDialog;
pub use new_entry_dialog::NewEntryDialog;
pub use new_menu::NewMenuDialog;
pub use pinned_notes_dialog::PinnedNotesDialog;
pub use properties_dialog::PropertiesDialog;
pub use quick_note_modal::QuickNoteModal;
pub use rename_dialog::RenameDialog;
pub use save_conflict_dialog::SaveConflictDialog;
pub use save_search_dialog::SaveSearchDialog;
pub use sort_dialog::SortDialog;
pub use theme_picker::ThemePickerDialog;
pub use update_dialog::UpdateAvailableDialog;
pub use workspace_switcher::WorkspaceSwitcherModal;

use std::sync::Arc;

use kimun_core::NoteVault;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::widgets::{Block, Borders, Paragraph, Widget};

use crate::components::Component;
use crate::components::event_state::EventState;
use crate::components::events::InputEvent;
use crate::components::hint_row::HintRow;
use crate::components::overlay::{Overlay, OverlayKind, OverlayMsg};
use crate::logic::file_ops::MoveReport;
use crate::logic::message::{AppMessage, AppTx, OverlayData, SaveSource, SortTarget};
use crate::logic::sort::SortState;
use crate::settings::themes::Theme;

/// Load every property key in the background; arrives as
/// [`OverlayData::PropertyKeysLoaded`]. A failed read leaves pickers empty.
pub(crate) fn spawn_property_keys(vault: Arc<NoteVault>, tx: &AppTx) {
    let tx = tx.clone();
    tokio::spawn(async move {
        crate::logic::properties::load_keys(&vault, &tx).await;
    });
}

/// Send what a rename or a move produced: the file operation and, when the wiki
/// declaration followed it, the notice as a long flash. A failure opens the
/// error overlay. Shared by the rename and move dialogs.
pub(crate) fn send_move_result(result: Result<MoveReport, String>, tx: &AppTx) {
    match result {
        Ok(MoveReport { op, notice }) => {
            tx.send(AppMessage::FileOp(op)).ok();
            if let Some(notice) = notice {
                tx.send(AppMessage::LongFlash(notice)).ok();
            }
        }
        Err(e) => {
            tx.send(AppMessage::OverlayData(OverlayData::Error(e))).ok();
        }
    }
}

// `ValidationState` — shared by RenameDialog and MoveDialog — lives in the
// Logic layer so the GUI's dialogs show the same states.
pub use crate::logic::file_ops::ValidationState;

/// `Dialog` for a dialog whose `handle_key` / `handle_mouse` / `render(.., focused)`
/// are the plain forwarders; `, error` also routes `set_error` to its `error` field.
/// Defined ahead of the `mod`s so each dialog file can invoke it.
macro_rules! impl_dialog {
    ($ty:ty) => {
        impl_dialog!(@impl $ty, );
    };
    ($ty:ty, error) => {
        impl_dialog!(@impl $ty, fn set_error(&mut self, msg: String) {
            self.error = Some(msg);
        });
    };
    (@impl $ty:ty, $($extra:tt)*) => {
        impl $crate::components::dialogs::Dialog for $ty {
            fn key(
                &mut self,
                key: ratatui::crossterm::event::KeyEvent,
                tx: &$crate::logic::message::AppTx,
            ) -> $crate::components::event_state::EventState {
                self.handle_key(key, tx)
            }

            fn mouse(
                &mut self,
                m: &ratatui::crossterm::event::MouseEvent,
                tx: &$crate::logic::message::AppTx,
            ) -> $crate::components::event_state::EventState {
                self.handle_mouse(m, tx)
            }

            fn draw(
                &mut self,
                f: &mut ratatui::Frame,
                rect: ratatui::layout::Rect,
                theme: &$crate::settings::themes::Theme,
            ) {
                #[allow(unused_imports)]
                use $crate::components::Component as _;
                self.render(f, rect, theme, true)
            }

            $($extra)*
        }
    };
}

pub mod clip_dialog;
pub mod create_note_dialog;
pub mod delete_dialog;
pub mod directory_picker;
pub mod file_ops_menu;
pub mod help_dialog;
pub mod info_dialog;
pub mod modal_shell;
pub mod move_dialog;
pub mod new_entry_dialog;
pub mod new_menu;
pub mod pinned_notes_dialog;
pub mod properties_dialog;
pub mod quick_note_modal;
pub mod rename_dialog;
pub mod save_conflict_dialog;
pub mod save_search_dialog;
pub mod sort_dialog;
pub mod theme_picker;
pub mod update_dialog;
pub mod workspace_switcher;

pub enum ActiveDialog {
    Menu(FileOpsMenuDialog),
    Delete(DeleteConfirmDialog),
    Rename(RenameDialog),
    Move(MoveDialog),
    CreateNote(CreateNoteDialog),
    NewEntry(NewEntryDialog),
    Clip(ClipDialog),
    NewMenu(NewMenuDialog),
    Help(HelpDialog),
    QuickNote(QuickNoteModal),
    WorkspaceSwitcher(WorkspaceSwitcherModal),
    SaveSearch(SaveSearchDialog),
    Sort(SortDialog),
    PinnedNotes(PinnedNotesDialog),
    ThemePicker(Box<ThemePickerDialog>),
    UpdateAvailable(UpdateAvailableDialog),
    Info(InfoDialog),
    Properties(PropertiesDialog),
    SaveConflict(SaveConflictDialog),
}

impl ActiveDialog {
    /// The one place that maps a variant to its dialog.
    fn inner(&mut self) -> &mut dyn Dialog {
        match self {
            ActiveDialog::Menu(d) => d,
            ActiveDialog::Delete(d) => d,
            ActiveDialog::Rename(d) => d,
            ActiveDialog::Move(d) => d,
            ActiveDialog::CreateNote(d) => d,
            ActiveDialog::NewEntry(d) => d,
            ActiveDialog::Clip(d) => d,
            ActiveDialog::NewMenu(d) => d,
            ActiveDialog::Help(d) => d,
            ActiveDialog::QuickNote(d) => d,
            ActiveDialog::WorkspaceSwitcher(d) => d,
            ActiveDialog::SaveSearch(d) => d,
            ActiveDialog::Sort(d) => d,
            ActiveDialog::PinnedNotes(d) => d,
            ActiveDialog::ThemePicker(d) => d.as_mut(),
            ActiveDialog::UpdateAvailable(d) => d,
            ActiveDialog::Info(d) => d,
            ActiveDialog::Properties(d) => d,
            ActiveDialog::SaveConflict(d) => d,
        }
    }

    pub fn set_error(&mut self, msg: String) {
        self.inner().set_error(msg);
    }

    // Constructors for the dialogs opened by EditorScreen via OverlayHost.
    pub fn help(
        key_bindings: &crate::keys::KeyBindings,
        tree: &crate::keys::leader::LeaderNode,
    ) -> Self {
        ActiveDialog::Help(HelpDialog::new(key_bindings, tree))
    }

    /// The full leader-tree cheatsheet (leader `?`).
    pub fn cheatsheet(settings: &crate::settings::AppSettings) -> Self {
        ActiveDialog::Help(HelpDialog::cheatsheet(settings))
    }

    /// The search query syntax reference (F1 over the Find drawer view).
    pub fn query_syntax() -> Self {
        ActiveDialog::Help(HelpDialog::query_syntax())
    }

    /// The live theme picker (leader `v c`).
    pub fn theme_picker(settings: &crate::settings::AppSettings) -> Self {
        ActiveDialog::ThemePicker(Box::new(ThemePickerDialog::new(settings)))
    }

    /// The update-available dialog.
    pub fn update(status: &crate::update::UpdateStatus) -> Self {
        ActiveDialog::UpdateAvailable(UpdateAvailableDialog::new(status))
    }

    /// A read-only message dialog: `headline`, wrapped `body`, `[Esc] Close`.
    pub fn info(
        title: impl Into<String>,
        headline: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        ActiveDialog::Info(InfoDialog::new(title, headline, body))
    }

    pub fn quick_note(vault: Arc<NoteVault>) -> Self {
        ActiveDialog::QuickNote(QuickNoteModal::new(vault))
    }

    pub fn workspace_switcher(settings: &crate::settings::AppSettings) -> Self {
        ActiveDialog::WorkspaceSwitcher(WorkspaceSwitcherModal::new(settings))
    }

    pub fn create_note(
        path: kimun_core::nfs::VaultPath,
        vault: Arc<NoteVault>,
        content: Option<String>,
    ) -> Self {
        ActiveDialog::CreateNote(CreateNoteDialog::new(path, vault, content))
    }

    /// Open the save-search dialog. `provenance` is the saved-search name the
    /// query came from (the breadcrumb), pre-filled as the default name. The
    /// existing names load in the background and arrive via
    /// [`OverlayData::SavedSearchNamesLoaded`] to drive the dialog's hint.
    pub fn save_search(
        query: String,
        provenance: Option<String>,
        source: SaveSource,
        vault: Arc<NoteVault>,
        tx: &AppTx,
    ) -> Self {
        let tx = tx.clone();
        tokio::spawn(async move {
            if let Ok(searches) = vault.list_saved_searches().await {
                let names = searches.into_iter().map(|s| s.name).collect();
                tx.send(AppMessage::OverlayData(
                    OverlayData::SavedSearchNamesLoaded(names),
                ))
                .ok();
            }
        });
        ActiveDialog::SaveSearch(SaveSearchDialog::new(query, provenance, source))
    }

    /// The sort dialog for `target`, opened on its `state` (shown as
    /// "Unsorted" while `unsorted`). With a `vault`, the property keys load
    /// in the background for the Key picker (pass one exactly when
    /// `allows_property`).
    pub fn sort(
        target: SortTarget,
        state: SortState,
        unsorted: bool,
        allows_property: bool,
        vault: Option<Arc<NoteVault>>,
        tx: &AppTx,
    ) -> Self {
        if let Some(vault) = vault {
            spawn_property_keys(vault, tx);
        }
        ActiveDialog::Sort(SortDialog::new(target, state, allows_property).unsorted(unsorted))
    }

    /// The pinned-notes dialog (leader `f p`). Loads in the background and
    /// arrives via [`OverlayData::PinnedNotesLoaded`].
    pub fn pinned_notes(vault: Arc<NoteVault>, tx: &AppTx) -> Self {
        ActiveDialog::PinnedNotes(PinnedNotesDialog::new(vault, tx))
    }

    pub fn properties(
        path: kimun_core::nfs::VaultPath,
        vault: Arc<NoteVault>,
        key_bindings: &crate::keys::KeyBindings,
        tx: &AppTx,
    ) -> Self {
        ActiveDialog::Properties(PropertiesDialog::new(path, vault, key_bindings, tx))
    }

    /// The choice a refused save of `path` asks for (ADR 0091).
    pub fn save_conflict(
        kind: crate::logic::session::SaveConflict,
        path: &kimun_core::nfs::VaultPath,
    ) -> Self {
        ActiveDialog::SaveConflict(SaveConflictDialog::new(kind, path))
    }

    pub fn file_ops_menu(path: kimun_core::nfs::VaultPath) -> Self {
        ActiveDialog::Menu(FileOpsMenuDialog::new(path))
    }

    pub fn delete(path: kimun_core::nfs::VaultPath, vault: Arc<NoteVault>) -> Self {
        ActiveDialog::Delete(DeleteConfirmDialog::new(path, vault))
    }

    pub fn rename(path: kimun_core::nfs::VaultPath, vault: Arc<NoteVault>) -> Self {
        ActiveDialog::Rename(RenameDialog::new(path, vault))
    }

    /// The new note / new directory dialog for names typed into `base`,
    /// with `initial` typed in already.
    pub fn new_entry(
        kind: crate::logic::file_ops::NewEntryKind,
        base: kimun_core::nfs::VaultPath,
        initial: Option<String>,
        vault: Arc<NoteVault>,
        tx: &AppTx,
    ) -> Self {
        ActiveDialog::NewEntry(NewEntryDialog::new(kind, base, initial, vault, tx))
    }

    /// The clip web page dialog; a plain note goes into `base`.
    pub fn clip(base: kimun_core::nfs::VaultPath, vault: Arc<NoteVault>, tx: &AppTx) -> Self {
        ActiveDialog::Clip(ClipDialog::new(base, vault, tx))
    }

    /// The menu behind FILES' `[+]` chip: a new note or a new directory in
    /// `base`.
    pub fn new_menu(
        base: kimun_core::nfs::VaultPath,
        settings: &crate::settings::AppSettings,
    ) -> Self {
        ActiveDialog::NewMenu(NewMenuDialog::new(base, settings))
    }

    pub fn move_to(path: kimun_core::nfs::VaultPath, vault: Arc<NoteVault>, tx: &AppTx) -> Self {
        ActiveDialog::Move(MoveDialog::new(path, vault, tx))
    }
}

/// What `ActiveDialog` needs from each dialog, so its dispatch is one `inner()`
/// match instead of one match per method. A modal consumes every mouse event
/// (a click must never reach the panels behind it); the impls live next to
/// each dialog.
pub trait Dialog {
    fn key(&mut self, key: KeyEvent, tx: &AppTx) -> EventState;
    fn mouse(&mut self, m: &MouseEvent, tx: &AppTx) -> EventState;
    fn draw(&mut self, f: &mut Frame, rect: Rect, theme: &Theme);
    /// Show a failure inside the dialog; most have no error row.
    fn set_error(&mut self, _msg: String) {}
}

impl Overlay for ActiveDialog {
    fn kind(&self) -> OverlayKind {
        OverlayKind::Dialog
    }

    fn handle_input(&mut self, event: &InputEvent, tx: &AppTx) -> EventState {
        <Self as Component>::handle_input(self, event, tx)
    }

    fn handle_data(
        &mut self,
        data: &OverlayData,
        _vault: &Arc<NoteVault>,
        tx: &AppTx,
    ) -> OverlayMsg {
        match data {
            OverlayData::RenameValidation { available } => {
                if let ActiveDialog::Rename(d) = self {
                    d.validation_state = if *available {
                        ValidationState::Available
                    } else {
                        ValidationState::Taken
                    };
                    d.validation_task = None;
                }
                OverlayMsg::Consumed
            }
            OverlayData::NewEntryDirectories(directories) => {
                match self {
                    ActiveDialog::NewEntry(d) => d.on_directories(directories.clone()),
                    ActiveDialog::Clip(d) => d.on_directories(directories.clone()),
                    _ => {}
                }
                OverlayMsg::Consumed
            }
            OverlayData::ClipDeclaration(declared) => {
                if let ActiveDialog::Clip(d) = self {
                    d.on_declaration(declared.clone());
                }
                OverlayMsg::Consumed
            }
            OverlayData::NewEntryValidation { target, available } => {
                if let ActiveDialog::NewEntry(d) = self {
                    d.on_validation(target, *available);
                }
                OverlayMsg::Consumed
            }
            OverlayData::PropertyKeysLoaded(keys) => {
                match self {
                    ActiveDialog::Sort(d) => d.set_keys(keys.clone()),
                    ActiveDialog::Properties(d) => d.set_keys(keys.clone()),
                    _ => {}
                }
                OverlayMsg::Consumed
            }
            OverlayData::PropertiesLoaded { path, result } => {
                if let ActiveDialog::Properties(d) = self {
                    d.on_loaded(path, result);
                }
                OverlayMsg::Consumed
            }
            OverlayData::PropertyWritten { path, result } => {
                if let ActiveDialog::Properties(d) = self {
                    d.on_written(path, result, tx);
                }
                OverlayMsg::Consumed
            }
            OverlayData::MoveDirectoriesLoaded(directories) => {
                if let ActiveDialog::Move(d) = self {
                    d.on_directories(directories.clone(), tx);
                }
                OverlayMsg::Consumed
            }
            OverlayData::MoveDestValidation { available } => {
                if let ActiveDialog::Move(d) = self {
                    d.dest_validation = if *available {
                        ValidationState::Available
                    } else {
                        ValidationState::Taken
                    };
                    d.validation_task = None;
                }
                OverlayMsg::Consumed
            }
            OverlayData::SavedSearchNamesLoaded(names) => {
                if let ActiveDialog::SaveSearch(d) = self {
                    d.set_existing_names(names.clone());
                }
                OverlayMsg::Consumed
            }
            OverlayData::PinnedNotesLoaded(result) => {
                if let ActiveDialog::PinnedNotes(d) = self {
                    d.handle_loaded(result, tx);
                }
                OverlayMsg::Consumed
            }
            OverlayData::Error(text) => {
                self.set_error(text.clone());
                OverlayMsg::Consumed
            }
        }
    }

    fn render(&mut self, f: &mut Frame, area: Rect, theme: &Theme) {
        <Self as Component>::render(self, f, area, theme, true);
    }

    fn save_conflict(&self) -> Option<crate::logic::session::SaveConflict> {
        match self {
            ActiveDialog::SaveConflict(d) => Some(d.kind()),
            _ => None,
        }
    }
}

impl Component for ActiveDialog {
    fn handle_input(&mut self, event: &InputEvent, tx: &AppTx) -> EventState {
        match event {
            InputEvent::Key(key) => self.inner().key(*key, tx),
            InputEvent::Mouse(m) => self.inner().mouse(m, tx),
            InputEvent::Paste(_) => EventState::NotConsumed,
        }
    }

    fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, _focused: bool) {
        self.inner().draw(f, rect, theme);
    }
}

// ---------------------------------------------------------------------------
// Shared render helpers
// ---------------------------------------------------------------------------

/// Renders a pre-computed path string (should already include leading spaces).
pub(super) fn render_path_row(f: &mut Frame, rect: Rect, path: &str, fg: Color, bg: Color) {
    f.render_widget(
        Paragraph::new(path).style(Style::default().fg(fg).bg(bg)),
        rect,
    );
}

/// Renders a single-line horizontal rule (TOP border only).
pub(super) fn render_separator(f: &mut Frame, rect: Rect, gray: Color, bg: Color) {
    Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(gray))
        .style(Style::default().bg(bg))
        .render(rect, f.buffer_mut());
}

/// The bordered name input with the validation glyph beside it (⏳ / ✓ / ✗),
/// across the 3 rows of `rect`. The shape the rename and new-entry dialogs
/// share.
pub(super) fn render_name_field(
    f: &mut Frame,
    rect: Rect,
    input: &mut crate::components::single_line_input::SingleLineInput,
    state: ValidationState,
    theme: &Theme,
) {
    use ratatui::layout::{Constraint, Direction, Layout};
    let bg = theme.bg_panel.to_ratatui();
    let fg = theme.fg.to_ratatui();
    let gray = theme.gray.to_ratatui();

    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(1),    // input field
            Constraint::Length(3), // validation indicator
        ])
        .split(rect);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(gray))
        .style(Style::default().bg(bg));
    let inner = block.inner(chunks[0]);
    f.render_widget(block, chunks[0]);
    input.render(f, inner, Style::default().fg(fg).bg(bg), 0, true);

    let (glyph, style) = match state {
        ValidationState::Idle => ("   ", Style::default()),
        ValidationState::Pending => (" \u{231b} ", Style::default().fg(gray)),
        ValidationState::Available => (" \u{2713} ", Style::default().fg(theme.green.to_ratatui())),
        ValidationState::Taken => (" \u{2717} ", Style::default().fg(theme.red.to_ratatui())),
    };
    let glyph_rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(chunks[1]);
    f.render_widget(Paragraph::new(glyph).style(style.bg(bg)), glyph_rows[1]);
}

/// The one-line status under a name input: `Checking...`, `Available` or
/// `Already exists` (nothing while idle).
pub(super) fn render_validation_status(
    f: &mut Frame,
    rect: Rect,
    state: ValidationState,
    theme: &Theme,
) {
    let bg = theme.bg_panel.to_ratatui();
    let (text, style) = match state {
        ValidationState::Idle => ("", Style::default().bg(bg)),
        ValidationState::Pending => (
            "  Checking...",
            Style::default().fg(theme.gray.to_ratatui()).bg(bg),
        ),
        ValidationState::Available => (
            "  Available",
            Style::default().fg(theme.green.to_ratatui()).bg(bg),
        ),
        ValidationState::Taken => (
            "  Already exists",
            Style::default().fg(theme.red.to_ratatui()).bg(bg),
        ),
    };
    f.render_widget(Paragraph::new(text).style(style), rect);
}

/// Renders `  Error: {msg}` in the theme's error color on the panel background.
pub(super) fn render_error_row(f: &mut Frame, rect: Rect, msg: &str, theme: &Theme) {
    f.render_widget(
        Paragraph::new(format!("  Error: {msg}")).style(
            Style::default()
                .fg(theme.red.to_ratatui())
                .bg(theme.bg_panel.to_ratatui()),
        ),
        rect,
    );
}

/// The `[Enter] {action}   [Esc] Cancel` row shared by the form dialogs.
/// Each chip is clickable and runs its key.
pub(super) fn confirm_hints(action: &str) -> HintRow {
    HintRow::new(&[
        (KeyCode::Enter, "Enter", action),
        (KeyCode::Esc, "Esc", "Cancel"),
    ])
    .with_gap(3)
}

/// Draw a [`confirm_hints`] row. `enter_active` is only the *look*: `fg`
/// when ready, gray otherwise. `enter_clickable` must mirror exactly when the
/// Enter key acts — a dialog whose Enter still runs while it looks not-ready
/// (Move before validation lands, Save search while names load) passes
/// `true`, so the click never does less than the key.
pub(super) fn render_confirm_hints(
    f: &mut Frame,
    rect: Rect,
    hints: &mut HintRow,
    enter_active: bool,
    enter_clickable: bool,
    fg: Color,
    theme: &Theme,
) {
    let gray = theme.gray.to_ratatui();
    let bg = theme.bg_panel.to_ratatui();
    hints.set_enabled(0, enter_clickable);
    hints.set_style(
        0,
        Some(if enter_active {
            Style::default().fg(fg).bg(bg)
        } else {
            Style::default().fg(gray).bg(bg)
        }),
    );
    hints.render(f, rect, Style::default().fg(gray).bg(bg), theme);
}

// ---------------------------------------------------------------------------
// Layout helper
// ---------------------------------------------------------------------------

/// Centre a dialog of exactly `width` × `height` characters.
pub(super) use crate::components::fixed_centered_rect;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::KeyBindings;

    /// Render `dialog` on a 100×40 screen, left-click the first cell of
    /// `text`, and return the events the click sent. Panics if `text` is not
    /// drawn — a chip that moved off-screen should fail loudly.
    pub(crate) fn click_text(dialog: &mut ActiveDialog, text: &str) -> Vec<AppMessage> {
        let (col, row) = draw_and_find(dialog, text);
        click_at(dialog, col, row)
    }

    /// Render `dialog` and return the cell where `text` starts.
    pub(crate) fn draw_and_find(dialog: &mut ActiveDialog, text: &str) -> (u16, u16) {
        use ratatui::{Terminal, backend::TestBackend};
        let theme = Theme::gruvbox_dark();
        let mut t = Terminal::new(TestBackend::new(100, 40)).unwrap();
        t.draw(|f| <ActiveDialog as Component>::render(dialog, f, f.area(), &theme, true))
            .unwrap();
        crate::test_support::find_text(t.backend().buffer(), text)
            .unwrap_or_else(|| panic!("{text:?} not drawn"))
    }

    /// Left-click (col,row) and return the events sent.
    pub(crate) fn click_at(dialog: &mut ActiveDialog, col: u16, row: u16) -> Vec<AppMessage> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        Overlay::handle_input(dialog, &crate::test_support::mouse_down_at(col, row), &tx);
        crate::test_support::drain(&mut rx)
    }

    fn closed(events: &[AppMessage]) -> bool {
        events.iter().any(|e| matches!(e, AppMessage::CloseOverlay))
    }

    fn has(events: &[AppMessage], pred: impl Fn(&AppMessage) -> bool) -> bool {
        events.iter().any(pred)
    }

    /// The `[+]` menu draws both actions with the chords in effect, and a
    /// click on each asks for its dialog on the menu's directory.
    #[test]
    fn new_menu_actions_are_clickable() {
        use crate::logic::message::FileOp;
        let settings = crate::settings::AppSettings::default();
        let base = kimun_core::nfs::VaultPath::new("/notes");
        let mut d = ActiveDialog::new_menu(base.clone(), &settings);
        assert!(has(&click_text(&mut d, "[N]"), |e| matches!(
            e,
            AppMessage::FileOp(FileOp::ShowNewNote { base: b, initial: None }) if *b == base
        )));
        assert!(has(&click_text(&mut d, "[D]"), |e| matches!(
            e,
            AppMessage::FileOp(FileOp::ShowNewDirectory { base: b }) if *b == base
        )));
        assert!(closed(&click_text(&mut d, "[Esc]")));
    }

    /// The new-entry dialog draws in both states (the directory shown, then
    /// the choice open under it) and its chips and directory line are
    /// clickable.
    #[tokio::test]
    async fn new_entry_directory_choice_opens_and_closes_by_click() {
        use crate::logic::file_ops::NewEntryKind;
        let vault = crate::test_support::temp_vault("new-entry-click").await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut d = ActiveDialog::new_entry(
            NewEntryKind::Note,
            kimun_core::nfs::VaultPath::new("/a"),
            None,
            vault,
            &tx,
        );
        draw_and_find(&mut d, "(Tab to change)");
        draw_and_find(&mut d, "[Tab] Directory");

        click_text(&mut d, "[Tab]");
        draw_and_find(&mut d, "[Enter] Choose");
        draw_and_find(&mut d, "(loading...)");

        click_text(&mut d, "[Esc]");
        draw_and_find(&mut d, "(Tab to change)");

        // The directory line itself opens the choice too.
        click_text(&mut d, "DIRECTORY");
        draw_and_find(&mut d, "[Enter] Choose");
    }

    #[test]
    fn menu_actions_are_clickable() {
        use crate::logic::message::FileOp;
        let path = kimun_core::nfs::VaultPath::new("a.md");
        let mut d = ActiveDialog::Menu(FileOpsMenuDialog::new(path));
        assert!(has(&click_text(&mut d, "[D]"), |e| matches!(
            e,
            AppMessage::FileOp(FileOp::ShowDelete(_))
        )));
        assert!(has(&click_text(&mut d, "Rename"), |e| matches!(
            e,
            AppMessage::FileOp(FileOp::ShowRename(_))
        )));
        assert!(has(&click_text(&mut d, "Move"), |e| matches!(
            e,
            AppMessage::FileOp(FileOp::ShowMove(_))
        )));
        assert!(closed(&click_text(&mut d, "[Esc] Cancel")));
        assert!(closed(&click_at(&mut d, 0, 0)), "outside press cancels");
        assert!(
            !closed(&click_text(&mut d, "a.md")),
            "inside press does not"
        );
    }

    #[tokio::test]
    async fn rename_chips_are_clickable() {
        let vault = crate::test_support::temp_vault("dlg-rename-click").await;
        let mut d = ActiveDialog::Rename(RenameDialog::new(
            kimun_core::nfs::VaultPath::new("a.md"),
            vault,
        ));
        // Enter is inert until the name validates, like the key.
        assert!(click_text(&mut d, "[Enter] Rename").is_empty());
        assert!(closed(&click_text(&mut d, "[Esc] Cancel")));
    }

    #[tokio::test]
    async fn move_list_rows_select_and_cancel_chip_closes() {
        let vault = crate::test_support::temp_vault("dlg-move-click").await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut m = MoveDialog::new(kimun_core::nfs::VaultPath::new("a.md"), vault, &tx);
        m.picker.set_directories(
            Ok(vec![
                kimun_core::nfs::VaultPath::root(),
                kimun_core::nfs::VaultPath::new("projects"),
            ]),
            &kimun_core::nfs::VaultPath::root(),
        );
        let mut d = ActiveDialog::Move(m);
        click_text(&mut d, "projects");
        let ActiveDialog::Move(m) = &d else {
            unreachable!()
        };
        assert_eq!(
            m.picker.highlighted(),
            Some(&kimun_core::nfs::VaultPath::new("projects")),
            "click selects the row"
        );
        assert!(closed(&click_text(&mut d, "[Esc] Cancel")));
    }

    /// The Enter key moves while validation is still Idle/Pending, so the
    /// chip must too — a click may never do less than the key.
    #[tokio::test]
    async fn move_enter_chip_acts_before_validation_lands() {
        let vault = crate::test_support::temp_vault("dlg-move-enter").await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut m = MoveDialog::new(kimun_core::nfs::VaultPath::new("a.md"), vault, &tx);
        m.picker.set_directories(
            Ok(vec![kimun_core::nfs::VaultPath::new("projects")]),
            &kimun_core::nfs::VaultPath::root(),
        );
        assert_eq!(m.dest_validation, ValidationState::Idle);
        let mut d = ActiveDialog::Move(m);
        let (col, row) = draw_and_find(&mut d, "[Enter] Move here");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        Overlay::handle_input(&mut d, &crate::test_support::mouse_down_at(col, row), &tx);
        // The move itself runs on a task; `a.md` does not exist, so it
        // reports an error — proof the click reached the move.
        let ev = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .expect("the click started the move");
        assert!(matches!(
            ev,
            Some(AppMessage::OverlayData(OverlayData::Error(_))) | Some(AppMessage::FileOp(_))
        ));
    }

    #[test]
    fn save_search_chips_are_clickable() {
        use crate::logic::message::SavedSearchFlow;
        let mut d = ActiveDialog::SaveSearch(SaveSearchDialog::new(
            "#tag".into(),
            None,
            SaveSource::QueryPanel,
        ));
        if let ActiveDialog::SaveSearch(s) = &mut d {
            s.set_existing_names(vec![]);
        }
        let ev = click_text(&mut d, "[Enter] Save new");
        assert!(has(&ev, |e| matches!(
            e,
            AppMessage::SavedSearch(SavedSearchFlow::Confirmed { .. })
        )));
        assert!(closed(&click_text(&mut d, "[Esc] Cancel")));
    }

    #[tokio::test]
    async fn create_note_chips_are_clickable() {
        let vault = crate::test_support::temp_vault("dlg-create-click").await;
        let mut d = ActiveDialog::CreateNote(CreateNoteDialog::new(
            kimun_core::nfs::VaultPath::new("new.md"),
            vault,
            None,
        ));
        assert!(closed(&click_text(&mut d, "[Esc] Cancel")));
    }

    #[tokio::test]
    async fn quick_note_chips_are_clickable() {
        let vault = crate::test_support::temp_vault("dlg-quick-click").await;
        let mut d = ActiveDialog::QuickNote(QuickNoteModal::new(vault));
        // Empty input: Enter closes, same as the key.
        assert!(closed(&click_text(&mut d, "[Enter] Save")));
        assert!(closed(&click_text(&mut d, "[Shift+Enter]")));
        assert!(closed(&click_text(&mut d, "[Esc] Cancel")));
    }

    #[test]
    fn workspace_switcher_rows_and_outside_click() {
        let mut d = ActiveDialog::WorkspaceSwitcher(WorkspaceSwitcherModal::with_workspaces(vec![
            ("alpha".into(), true),
            ("beta".into(), false),
        ]));
        assert!(click_text(&mut d, "beta").is_empty(), "first click selects");
        let ev = click_text(&mut d, "beta");
        assert!(
            has(
                &ev,
                |e| matches!(e, AppMessage::WorkspaceSwitched(n) if n == "beta")
            ),
            "clicking the selected row switches"
        );
        assert!(closed(&click_text(&mut d, "[Esc] Cancel")));
        assert!(closed(&click_at(&mut d, 0, 0)), "outside press cancels");
    }

    #[test]
    fn update_actions_are_clickable() {
        use crate::logic::message::UpdateFlow;
        let status = crate::update::UpdateStatus {
            current: "0.1.0".into(),
            latest: "9.9.9".into(),
            route: crate::update::InstallRoute::ReplaceBinary,
            update_available: true,
            dismissed: false,
        };
        let mut d = ActiveDialog::update(&status);
        assert!(has(&click_text(&mut d, "Update now"), |e| matches!(
            e,
            AppMessage::Update(UpdateFlow::Apply)
        )));
        assert!(has(&click_text(&mut d, "[S]"), |e| matches!(
            e,
            AppMessage::Update(UpdateFlow::Dismiss(_))
        )));
        assert!(closed(&click_text(&mut d, "[Esc] Close")));
        assert!(closed(&click_at(&mut d, 0, 0)), "outside press closes");
        assert!(
            !closed(&click_text(&mut d, "Releases:")),
            "inside press does not"
        );
    }

    #[test]
    fn theme_picker_click_previews_then_keeps() {
        let settings = crate::settings::AppSettings::default();
        let mut d = ActiveDialog::theme_picker(&settings);
        // Any theme other than the current one.
        let name = {
            let current = settings.effective_theme_name();
            settings
                .theme_list()
                .into_iter()
                .map(|t| t.name)
                .find(|n| *n != current)
                .expect("more than one theme")
        };
        let ev = click_text(&mut d, &name);
        assert!(has(&ev, |e| matches!(
            e,
            AppMessage::ApplyTheme { persist: false, .. }
        )));
        assert!(!closed(&ev), "first click only previews");
        let ev = click_text(&mut d, &name);
        assert!(has(&ev, |e| matches!(
            e,
            AppMessage::ApplyTheme { persist: true, .. }
        )));
        assert!(closed(&ev), "clicking the previewed theme keeps it");
    }

    #[test]
    fn theme_picker_hints_are_not_truncated() {
        let mut d = ActiveDialog::theme_picker(&crate::settings::AppSettings::default());
        for hint in ["Filter", "Move", "Apply", "Cancel"] {
            draw_and_find(&mut d, hint);
        }
    }

    #[test]
    fn theme_picker_outside_click_reverts() {
        let settings = crate::settings::AppSettings::default();
        let mut d = ActiveDialog::theme_picker(&settings);
        let name = {
            let current = settings.effective_theme_name();
            settings
                .theme_list()
                .into_iter()
                .map(|t| t.name)
                .find(|n| *n != current)
                .expect("more than one theme")
        };
        click_text(&mut d, &name);
        let ev = click_at(&mut d, 0, 0);
        assert!(
            has(&ev, |e| matches!(
                e,
                AppMessage::ApplyTheme { persist: false, .. }
            )),
            "reverts the preview"
        );
        assert!(closed(&ev));
    }

    #[test]
    fn help_close_chip_and_outside_click_close() {
        let mut d = ActiveDialog::cheatsheet(&crate::settings::AppSettings::default());
        assert!(closed(&click_text(&mut d, "[Esc] Close")));
        assert!(
            !closed(&click_text(&mut d, "Scroll")),
            "the scroll hint is inert"
        );
        assert!(closed(&click_at(&mut d, 0, 0)));
    }

    #[test]
    fn help_wheel_scrolls() {
        use ratatui::crossterm::event::{KeyModifiers, MouseEvent, MouseEventKind};
        let mut d = ActiveDialog::cheatsheet(&crate::settings::AppSettings::default());
        let (col, row) = draw_and_find(&mut d, "[Esc] Close");
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        Overlay::handle_input(
            &mut d,
            &InputEvent::Mouse(MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: col,
                row,
                modifiers: KeyModifiers::NONE,
            }),
            &tx,
        );
        let ActiveDialog::Help(h) = &d else {
            unreachable!()
        };
        assert!(h.scroll() > 0);
    }

    #[tokio::test]
    async fn pinned_rows_and_chips_are_clickable() {
        use crate::logic::message::PinnedRow;
        use kimun_core::nfs::VaultPath;
        let vault = crate::test_support::temp_vault("dlg-pinned-click").await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut p = PinnedNotesDialog::new(vault, &tx);
        p.set_rows(vec![
            PinnedRow {
                path: VaultPath::new("alpha.md"),
                missing: false,
            },
            PinnedRow {
                path: VaultPath::new("beta.md"),
                missing: false,
            },
        ]);
        let mut d = ActiveDialog::PinnedNotes(p);
        assert!(
            click_text(&mut d, "beta.md").is_empty(),
            "first click selects"
        );
        let ActiveDialog::PinnedNotes(p) = &d else {
            unreachable!()
        };
        assert_eq!(p.selected, 1);
        assert!(
            !click_text(&mut d, "beta.md").is_empty(),
            "second click opens"
        );
        assert!(closed(&click_text(&mut d, "[Esc] Close")));
        assert!(closed(&click_at(&mut d, 0, 0)));
    }

    fn sidebar_sort() -> ActiveDialog {
        use crate::logic::sort::{SortField, SortOrder};
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let state = SortState {
            field: SortField::Name,
            order: SortOrder::Ascending,
            group_dirs: Some(false),
        };
        ActiveDialog::sort(SortTarget::Sidebar, state, false, false, None, &tx)
    }

    #[test]
    fn sort_footer_chips_save_and_close() {
        let mut d = sidebar_sort();
        assert!(has(&click_text(&mut d, "[s] Save default"), |e| matches!(
            e,
            AppMessage::SortChanged { persist: true, .. }
        )));
        assert!(closed(&click_text(&mut d, "[Esc] Close")));
        assert!(
            click_text(&mut d, "[Space] Toggle").is_empty(),
            "informational chips are inert"
        );
    }

    #[tokio::test]
    async fn delete_cancel_chip_closes() {
        let vault = crate::test_support::temp_vault("dlg-delete-click").await;
        let mut d = ActiveDialog::Delete(DeleteConfirmDialog::new(
            kimun_core::nfs::VaultPath::new("a.md"),
            vault,
        ));
        assert!(closed(&click_text(&mut d, "[Esc] Cancel")));
        assert!(
            !closed(&click_text(&mut d, "This cannot")),
            "body text is inert"
        );
    }

    /// Dialogs holding typed input or confirming a destructive action must
    /// survive a stray click outside — only the read-only popups (which use
    /// `ModalShell`) dismiss on it.
    #[tokio::test]
    async fn input_and_destructive_dialogs_ignore_outside_press() {
        let vault = crate::test_support::temp_vault("dlg-outside-press").await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let path = || kimun_core::nfs::VaultPath::new("a.md");
        let mut dialogs = vec![
            ActiveDialog::delete(path(), vault.clone()),
            ActiveDialog::rename(path(), vault.clone()),
            ActiveDialog::move_to(path(), vault.clone(), &tx),
            ActiveDialog::create_note(path(), vault.clone(), None),
            ActiveDialog::quick_note(vault.clone()),
            ActiveDialog::properties(path(), vault.clone(), &KeyBindings::empty(), &tx),
            ActiveDialog::save_search("q".into(), None, SaveSource::QueryPanel, vault.clone(), &tx),
            sidebar_sort(),
        ];
        for d in &mut dialogs {
            // Render once so a would-be popup rect exists, then press far outside.
            draw_and_find(d, "Esc");
            assert!(!closed(&click_at(d, 0, 0)), "outside press must not close");
        }
    }

    #[test]
    fn active_dialog_help_variant_compiles() {
        let dialog = HelpDialog::new(&KeyBindings::empty(), &crate::keys::leader::leader_tree());
        let _active: ActiveDialog = ActiveDialog::Help(dialog);
    }

    #[test]
    fn active_dialog_sort_variant_compiles() {
        use crate::logic::message::SortTarget;
        use crate::logic::sort::{SortField, SortOrder};
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let state = crate::logic::sort::SortState {
            field: SortField::Name,
            order: SortOrder::Ascending,
            group_dirs: Some(false),
        };
        let _active: ActiveDialog =
            ActiveDialog::sort(SortTarget::Sidebar, state, false, false, None, &tx);
    }

    /// Every dialog test for `PinnedNotesDialog` calls `set_rows` directly,
    /// bypassing the routing this module owns. A regression here (e.g. the
    /// `PinnedNotesLoaded` arm losing its `if let` guard, or matching the
    /// wrong variant) would leave the dialog permanently empty with none of
    /// those tests failing — so this drives the real `handle_data` path.
    #[tokio::test]
    async fn active_dialog_routes_pinned_notes_loaded_rows() {
        use crate::logic::message::PinnedRow;
        use kimun_core::nfs::VaultPath;
        use tokio::sync::mpsc::unbounded_channel;

        let vault = crate::test_support::temp_vault("active-dialog-pinned").await;
        let (tx, _rx) = unbounded_channel();
        let mut active = ActiveDialog::pinned_notes(vault.clone(), &tx);

        let rows = vec![PinnedRow {
            path: VaultPath::new("a.md"),
            missing: false,
        }];
        let msg = active.handle_data(
            &OverlayData::PinnedNotesLoaded(Ok(rows.clone())),
            &vault,
            &tx,
        );
        assert!(matches!(msg, OverlayMsg::Consumed));

        match &active {
            ActiveDialog::PinnedNotes(d) => assert_eq!(d.rows(), rows.as_slice()),
            _ => panic!("expected ActiveDialog::PinnedNotes"),
        }
    }

    /// A foreign `OverlayData::Error` — a rename or paste task failing after
    /// its own dialog closed — must not be routed into the pinned-notes
    /// dialog as if it were the reload it is waiting on: that would clear
    /// its in-flight guard and reopen the overlapping-write race.
    #[tokio::test]
    async fn active_dialog_leaves_pinned_notes_alone_on_a_foreign_error() {
        use tokio::sync::mpsc::unbounded_channel;

        let vault = crate::test_support::temp_vault("active-dialog-pinned-err").await;
        let (tx, mut rx) = unbounded_channel();
        let mut active = ActiveDialog::pinned_notes(vault.clone(), &tx);

        let msg = active.handle_data(
            &OverlayData::Error("rename failed".to_string()),
            &vault,
            &tx,
        );
        assert!(matches!(msg, OverlayMsg::Consumed));
        assert!(
            rx.try_recv().is_err(),
            "a foreign error must not be flashed as a pinned-notes failure"
        );
        match &active {
            ActiveDialog::PinnedNotes(d) => assert!(
                !d.is_loaded(),
                "a foreign error must not settle the dialog's own load"
            ),
            _ => panic!("expected ActiveDialog::PinnedNotes"),
        }
    }
}
