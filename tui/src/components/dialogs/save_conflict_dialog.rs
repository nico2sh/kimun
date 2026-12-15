//! The choice a refused save asks for (ADR 0091, rules 9 and 10). The
//! person's text stays in the editor while the dialog is open; Esc closes
//! the dialog and leaves the conflict open, so the next save attempt asks
//! again.
//!
//! ```text
//! ┌─ This note changed on disk ──────────────────────────┐
//! │                                                      │
//! │  notes/todo.md                                       │
//! │──────────────────────────────────────────────────────│
//! │  Another program changed this note.                  │
//! │  Your text is not saved yet.                         │
//! │                                                      │
//! │ [ Reload ]  [ Overwrite ]  [ Keep both ]             │
//! │  [Esc] Decide later                                  │
//! └──────────────────────────────────────────────────────┘
//! ```

use kimun_core::nfs::VaultPath;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::widgets::Paragraph;

use crate::components::Component;
use crate::components::button_row::ButtonRow;
use crate::components::event_state::EventState;
use crate::components::hint_row::HintRow;
use crate::components::panel::{ModalSpec, modal_chrome};
use crate::logic::message::{AppMessage, AppTx};
use crate::logic::session::{ConflictChoice, SaveConflict};
use crate::settings::themes::Theme;

/// Popup width, border included.
const WIDTH: u16 = 58;
/// Popup height, border included.
const HEIGHT: u16 = 10;

pub struct SaveConflictDialog {
    kind: SaveConflict,
    /// Pre-computed `"  {path}"`.
    path_display: String,
    /// The choice behind each button, in button order.
    choices: &'static [ConflictChoice],
    buttons: ButtonRow,
    hints: HintRow,
}

impl SaveConflictDialog {
    pub fn new(kind: SaveConflict, path: &VaultPath) -> Self {
        let (labels, choices, default): (&[&str], &'static [ConflictChoice], usize) = match kind {
            SaveConflict::Changed => (
                &["Reload", "Overwrite", "Keep both"],
                &[
                    ConflictChoice::Reload,
                    ConflictChoice::Overwrite,
                    ConflictChoice::KeepBoth,
                ],
                // Keep both loses nothing.
                2,
            ),
            SaveConflict::Gone => (
                &["Save again", "Discard"],
                &[ConflictChoice::SaveAgain, ConflictChoice::Discard],
                0,
            ),
        };
        let mut buttons = ButtonRow::new(labels);
        buttons.set_focused(Some(default));
        Self {
            kind,
            path_display: format!("  {path}"),
            choices,
            buttons,
            hints: HintRow::new(&[(KeyCode::Esc, "Esc", "Decide later")]),
        }
    }

    /// The conflict this dialog asks about.
    pub fn kind(&self) -> SaveConflict {
        self.kind
    }

    fn title(&self) -> &'static str {
        match self.kind {
            SaveConflict::Changed => " This note changed on disk ",
            SaveConflict::Gone => " This note was deleted or moved ",
        }
    }

    fn message(&self) -> &'static str {
        match self.kind {
            SaveConflict::Changed => "  Another program changed this note.",
            SaveConflict::Gone => "  Another program deleted or moved this note.",
        }
    }

    fn press(&self, idx: usize, tx: &AppTx) {
        if let Some(choice) = self.choices.get(idx) {
            tx.send(AppMessage::ResolveConflict(*choice)).ok();
        }
    }

    /// Left/Right (and Tab) move between the buttons, Enter picks the
    /// focused one, Esc closes and leaves the conflict open. Every key is
    /// swallowed: the dialog is modal.
    pub fn handle_key(&mut self, key: KeyEvent, tx: &AppTx) -> EventState {
        match key.code {
            KeyCode::Left | KeyCode::BackTab => {
                if !self.buttons.focus_prev() {
                    self.buttons.set_focused(Some(self.choices.len() - 1));
                }
            }
            KeyCode::Right | KeyCode::Tab => {
                if !self.buttons.focus_next() {
                    self.buttons.set_focused(Some(0));
                }
            }
            KeyCode::Enter => {
                if let Some(idx) = self.buttons.focused() {
                    self.press(idx, tx);
                }
            }
            KeyCode::Esc => {
                tx.send(AppMessage::CloseOverlay).ok();
            }
            _ => {}
        }
        EventState::Consumed
    }

    /// A click on a button picks it; a click on the hint runs its key.
    /// Every other mouse event is swallowed.
    pub fn handle_mouse(&mut self, m: &MouseEvent, tx: &AppTx) -> EventState {
        if let Some(idx) = self.buttons.hit(m) {
            self.press(idx, tx);
        } else if let Some(key) = self.hints.hit(m) {
            self.handle_key(key, tx);
        }
        EventState::Consumed
    }
}

impl Component for SaveConflictDialog {
    fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, _focused: bool) {
        let popup_area = super::fixed_centered_rect(WIDTH, HEIGHT, rect);
        let inner = modal_chrome(
            f,
            popup_area,
            theme,
            ModalSpec {
                title: Some(self.title()),
                border: Some(Style::default().fg(theme.yellow.to_ratatui())),
                ..Default::default()
            },
        );

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // 0: spacer
                Constraint::Length(1), // 1: path
                Constraint::Length(1), // 2: separator
                Constraint::Length(1), // 3: what happened
                Constraint::Length(1), // 4: the text is safe
                Constraint::Length(1), // 5: spacer
                Constraint::Length(1), // 6: buttons
                Constraint::Length(1), // 7: hint
                Constraint::Min(0),
            ])
            .split(inner);

        let bg = theme.bg_panel.to_ratatui();
        let fg = theme.fg.to_ratatui();
        let gray = theme.gray.to_ratatui();

        super::render_path_row(f, rows[1], &self.path_display, fg, bg);
        super::render_separator(f, rows[2], gray, bg);
        f.render_widget(
            Paragraph::new(self.message()).style(Style::default().fg(fg).bg(bg)),
            rows[3],
        );
        f.render_widget(
            Paragraph::new("  Your text is not saved yet.").style(Style::default().fg(fg).bg(bg)),
            rows[4],
        );
        self.buttons.render(f, rows[6], theme);
        self.hints
            .render(f, rows[7], Style::default().fg(gray).bg(bg), theme);
    }
}

impl_dialog!(SaveConflictDialog);

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use tokio::sync::mpsc;

    fn drawn(d: &mut SaveConflictDialog) -> String {
        let mut terminal = Terminal::new(TestBackend::new(70, 14)).unwrap();
        let theme = Theme::gruvbox_dark();
        terminal
            .draw(|f| d.render(f, f.area(), &theme, true))
            .unwrap();
        let buf = terminal.backend().buffer();
        let area = buf.area;
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn a_changed_note_offers_reload_overwrite_and_keep_both() {
        let mut d = SaveConflictDialog::new(SaveConflict::Changed, &VaultPath::new("todo.md"));
        let screen = drawn(&mut d);
        assert!(screen.contains("This note changed on disk"), "{screen}");
        assert!(screen.contains("todo.md"), "{screen}");
        assert!(screen.contains("[ Reload ]"), "{screen}");
        assert!(screen.contains("[ Overwrite ]"), "{screen}");
        assert!(screen.contains("[ Keep both ]"), "{screen}");
        assert!(!screen.contains("Discard"), "{screen}");
    }

    #[test]
    fn a_gone_note_offers_save_again_and_discard() {
        let mut d = SaveConflictDialog::new(SaveConflict::Gone, &VaultPath::new("todo.md"));
        let screen = drawn(&mut d);
        assert!(
            screen.contains("This note was deleted or moved"),
            "{screen}"
        );
        assert!(screen.contains("[ Save again ]"), "{screen}");
        assert!(screen.contains("[ Discard ]"), "{screen}");
        assert!(!screen.contains("Overwrite"), "{screen}");
    }

    #[test]
    fn enter_picks_the_focused_choice_and_esc_closes() {
        let (tx, mut rx) = mpsc::unbounded_channel::<AppMessage>();
        let mut d = SaveConflictDialog::new(SaveConflict::Changed, &VaultPath::new("n.md"));
        // Keep both is focused first: it loses nothing.
        d.handle_key(KeyEvent::from(KeyCode::Enter), &tx);
        assert!(matches!(
            rx.try_recv(),
            Ok(AppMessage::ResolveConflict(ConflictChoice::KeepBoth))
        ));
        d.handle_key(KeyEvent::from(KeyCode::Right), &tx);
        d.handle_key(KeyEvent::from(KeyCode::Enter), &tx);
        assert!(matches!(
            rx.try_recv(),
            Ok(AppMessage::ResolveConflict(ConflictChoice::Reload))
        ));
        d.handle_key(KeyEvent::from(KeyCode::Left), &tx);
        d.handle_key(KeyEvent::from(KeyCode::Enter), &tx);
        assert!(matches!(
            rx.try_recv(),
            Ok(AppMessage::ResolveConflict(ConflictChoice::KeepBoth))
        ));
        d.handle_key(KeyEvent::from(KeyCode::Esc), &tx);
        assert!(matches!(rx.try_recv(), Ok(AppMessage::CloseOverlay)));
    }

    #[test]
    fn a_gone_note_saves_again_by_default() {
        let (tx, mut rx) = mpsc::unbounded_channel::<AppMessage>();
        let mut d = SaveConflictDialog::new(SaveConflict::Gone, &VaultPath::new("n.md"));
        d.handle_key(KeyEvent::from(KeyCode::Enter), &tx);
        assert!(matches!(
            rx.try_recv(),
            Ok(AppMessage::ResolveConflict(ConflictChoice::SaveAgain))
        ));
    }
}
