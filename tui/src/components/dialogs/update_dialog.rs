use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, MouseEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Paragraph;

use super::ModalShell;
use crate::components::Component;
use crate::components::clickable::key_at;
use crate::components::event_state::EventState;
use crate::components::hint_row::HintRow;
use crate::components::panel::{ModalSpec, modal_chrome};
use crate::logic::message::{AppMessage, AppTx, UpdateFlow};
use crate::logic::update::{self, UpdateOffer};
use crate::settings::themes::Theme;
use crate::update::UpdateStatus;
use unicode_width::UnicodeWidthStr;

/// Dialog shown when a newer release is available. On self-update-eligible
/// channels it offers an in-place update. On the `desktop` channel it says
/// that the desktop app updates this terminal app. Otherwise it shows the
/// package manager's upgrade command. Either way the user can skip the
/// version.
///
/// ```text
/// ┌─ Update Available ─────────────────────────────────────┐
/// │                                                        │
/// │  kimün 0.17.0  →  0.18.0                               │
/// │────────────────────────────────────────────────────────│
/// │  [U] Update now         [S] Skip this version          │
/// │                                                        │
/// │  Releases: https://github.com/nico2sh/kimun/releases   │
/// │  [Esc] Close                                           │
/// └────────────────────────────────────────────────────────┘
/// ```
///
/// On the `desktop` channel the note takes the action row, one sentence per
/// line, and the dialog is one row taller:
///
/// ```text
/// │  kimün 0.17.0  →  0.18.0                               │
/// │────────────────────────────────────────────────────────│
/// │  This terminal app comes with the desktop app.         │
/// │  Update the desktop app to update it.                  │
/// │  [S] Skip this version                                 │
/// │  Releases: https://github.com/nico2sh/kimun/releases   │
/// │  [Esc] Close                                           │
/// ```
pub struct UpdateAvailableDialog {
    current: String,
    latest: String,
    /// Whether this channel can self-update in place.
    eligible: bool,
    /// Upgrade command for package-manager channels (e.g. `brew upgrade kimun`).
    upgrade_hint: Option<String>,
    /// A note in place of the upgrade command: on the `desktop` channel,
    /// [`update::WITH_DESKTOP_APP_TEXT`].
    note: Option<&'static str>,
    /// Dismiss-on-outside-press and hint-chip clicks (see [`ModalShell`]).
    shell: ModalShell,
    /// Each drawn `[U]`/`[S]` action with its key, from the last render.
    action_rects: Vec<(Rect, KeyCode)>,
    close_hint: HintRow,
}

impl UpdateAvailableDialog {
    pub fn new(status: &UpdateStatus) -> Self {
        // The offer rules are the logic's, shared with the desktop app.
        let offer = update::offer(&status.route);
        Self {
            current: status.current.clone(),
            latest: status.latest.clone(),
            eligible: offer == UpdateOffer::Install,
            upgrade_hint: match offer {
                UpdateOffer::PackageManager { command } => command.map(str::to_string),
                UpdateOffer::Install | UpdateOffer::Download | UpdateOffer::WithDesktopApp => None,
            },
            note: (offer == UpdateOffer::WithDesktopApp).then_some(update::WITH_DESKTOP_APP_TEXT),
            shell: ModalShell::default(),
            action_rects: Vec::new(),
            close_hint: HintRow::new(&[(KeyCode::Esc, "Esc", "Close")]),
        }
    }

    /// Clicking an action runs its key; a press outside the popup closes it.
    /// Modal: every mouse event is consumed.
    pub fn handle_mouse(&mut self, m: &MouseEvent, tx: &AppTx) -> EventState {
        if let Some(key) = self.shell.pointer_key(m, &[&self.close_hint]) {
            return self.handle_key(key, tx);
        }
        if let Some(key) = key_at(&self.action_rects, m) {
            return self.handle_key(key, tx);
        }
        EventState::Consumed
    }

    pub fn handle_key(
        &mut self,
        key: ratatui::crossterm::event::KeyEvent,
        tx: &AppTx,
    ) -> EventState {
        match key.code {
            KeyCode::Char('u') | KeyCode::Char('U') if self.eligible => {
                tx.send(AppMessage::Update(UpdateFlow::Apply)).ok();
                tx.send(AppMessage::CloseOverlay).ok();
                EventState::Consumed
            }
            KeyCode::Char('s') | KeyCode::Char('S') => {
                tx.send(AppMessage::Update(UpdateFlow::Dismiss(self.latest.clone())))
                    .ok();
                tx.send(AppMessage::CloseOverlay).ok();
                EventState::Consumed
            }
            KeyCode::Esc => {
                tx.send(AppMessage::CloseOverlay).ok();
                EventState::Consumed
            }
            _ => EventState::Consumed, // swallow other keys while open
        }
    }
}

impl Component for UpdateAvailableDialog {
    fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, _focused: bool) {
        // The note needs one row more than the other layouts.
        let height = if self.note.is_some() { 12 } else { 11 };
        let popup_area = super::fixed_centered_rect(58, height, rect);
        self.shell.set(popup_area);
        self.action_rects.clear();

        let inner = modal_chrome(
            f,
            popup_area,
            theme,
            ModalSpec {
                title: Some(" Update Available "),
                border: Some(Style::default().fg(theme.accent.to_ratatui())),
                ..Default::default()
            },
        );

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // 0: spacer
                Constraint::Length(1), // 1: version line
                Constraint::Length(1), // 2: separator
                Constraint::Length(1), // 3: action row, hint or note
                Constraint::Length(1), // 4: spacer, Skip, or the note's second line
                Constraint::Length(1), // 5: releases (Skip after a note)
                Constraint::Length(1), // 6: Esc hint (releases after a note)
                Constraint::Length(1), // 7: Esc hint after a note
                Constraint::Min(0),    // 8: remainder
            ])
            .split(inner);

        let bg = theme.bg_panel.to_ratatui();
        let fg = theme.fg.to_ratatui();
        let gray = theme.gray.to_ratatui();
        let accent = theme.accent.to_ratatui();

        // Row 1: version transition.
        f.render_widget(
            Paragraph::new(format!("  kimün {}  →  {}", self.current, self.latest)).style(
                Style::default()
                    .fg(accent)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            rows[1],
        );

        // Row 2: separator.
        super::render_separator(f, rows[2], gray, bg);

        // Row 3: actions.
        let key_style = Style::default()
            .bg(bg)
            .patch(theme.action())
            .add_modifier(Modifier::BOLD);
        let label_style = Style::default().fg(fg).bg(bg);
        if self.eligible {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(24), Constraint::Min(1)])
                .split(rows[3]);
            let r = render_action(f, cols[0], "  [U]", " Update now", key_style, label_style);
            self.action_rects.push((r, KeyCode::Char('u')));
            let r = render_action(
                f,
                cols[1],
                "[S]",
                " Skip this version",
                key_style,
                label_style,
            );
            self.action_rects.push((r, KeyCode::Char('s')));
        } else if let Some(note) = self.note {
            // The desktop app updates this terminal app: its note, one
            // sentence per line, then Skip.
            let mut lines = note.split_inclusive(". ").map(str::trim_end);
            for row in [rows[3], rows[4]] {
                if let Some(line) = lines.next() {
                    f.render_widget(Paragraph::new(format!("  {line}")).style(label_style), row);
                }
            }
            let r = render_action(
                f,
                rows[5],
                "  [S]",
                " Skip this version",
                key_style,
                label_style,
            );
            self.action_rects.push((r, KeyCode::Char('s')));
        } else {
            // Package-manager channel: show the upgrade command instead.
            let hint = self
                .upgrade_hint
                .clone()
                .unwrap_or_else(|| "Download the latest release manually.".to_string());
            f.render_widget(
                Paragraph::new(format!("  Run: {hint}")).style(label_style),
                rows[3],
            );
            let r = render_action(
                f,
                rows[4],
                "  [S]",
                " Skip this version",
                key_style,
                label_style,
            );
            self.action_rects.push((r, KeyCode::Char('s')));
        }

        for (r, _) in &self.action_rects {
            crate::components::clickable::register(*r);
        }

        // The releases URL and the close hint, one row lower after a note.
        let below = if self.note.is_some() { 6 } else { 5 };
        f.render_widget(
            Paragraph::new(format!("  Releases: {}", crate::update::releases_url()))
                .style(Style::default().fg(gray).bg(bg)),
            rows[below],
        );
        self.close_hint
            .render(f, rows[below + 1], Style::default().fg(gray).bg(bg), theme);
    }
}

/// Draw `key label` into `area` and return the drawn text's rect — the
/// action's click target (leading indent excluded).
fn render_action(
    f: &mut Frame,
    area: Rect,
    key: &str,
    label: &str,
    key_style: Style,
    label_style: Style,
) -> Rect {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(key.len() as u16), Constraint::Min(1)])
        .split(area);
    f.render_widget(Paragraph::new(key.to_string()).style(key_style), chunks[0]);
    f.render_widget(
        Paragraph::new(label.to_string()).style(label_style),
        chunks[1],
    );
    let indent = (key.len() - key.trim_start().len()) as u16;
    let x = area.x.saturating_add(indent);
    let text_w = (key.trim_start().width() + label.trim_end().width()) as u16;
    Rect {
        x,
        y: area.y,
        width: text_w.min(area.right().saturating_sub(x)),
        height: 1,
    }
}

impl_dialog!(UpdateAvailableDialog);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::InstallRoute;
    use ratatui::crossterm::event::{KeyEvent, KeyModifiers};
    use tokio::sync::mpsc;

    fn status(route: InstallRoute) -> UpdateStatus {
        UpdateStatus {
            current: "0.17.0".into(),
            latest: "0.18.0".into(),
            route,
            update_available: true,
            dismissed: false,
        }
    }

    #[test]
    fn skip_sends_dismiss_and_close() {
        let (tx, mut rx) = mpsc::unbounded_channel::<AppMessage>();
        let mut d = UpdateAvailableDialog::new(&status(InstallRoute::ReplaceBinary));
        let state = d.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE), &tx);
        assert_eq!(state, EventState::Consumed);
        assert!(
            matches!(rx.try_recv(), Ok(AppMessage::Update(UpdateFlow::Dismiss(v))) if v == "0.18.0")
        );
        assert!(matches!(rx.try_recv(), Ok(AppMessage::CloseOverlay)));
    }

    /// The dialog drawn on a test terminal, as text.
    fn drawn(d: &mut UpdateAvailableDialog) -> String {
        use ratatui::{Terminal, backend::TestBackend};
        let mut t = Terminal::new(TestBackend::new(100, 20)).unwrap();
        let theme = Theme::default();
        t.draw(|f| d.render(f, f.area(), &theme, true)).unwrap();
        let buf = t.backend().buffer();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn the_desktop_channel_says_to_update_the_desktop_app() {
        let (tx, mut rx) = mpsc::unbounded_channel::<AppMessage>();
        let mut d = UpdateAvailableDialog::new(&status(InstallRoute::WithDesktopApp));
        let text = drawn(&mut d);
        // The sentence wraps nowhere: the dialog draws it on one line or as
        // its two sentences.
        let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        for sentence in update::WITH_DESKTOP_APP_TEXT.split_inclusive(". ") {
            assert!(flat.contains(sentence.trim()), "{sentence:?} in:\n{text}");
        }
        assert!(!text.contains("Update now"), "no install action:\n{text}");
        assert!(!text.contains("Run:"), "no command:\n{text}");
        d.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE), &tx);
        assert!(rx.try_recv().is_err(), "U installs nothing");
    }

    #[test]
    fn update_now_only_on_eligible_channel() {
        let (tx, mut rx) = mpsc::unbounded_channel::<AppMessage>();
        // Eligible: 'u' applies.
        let mut d = UpdateAvailableDialog::new(&status(InstallRoute::ReplaceBinary));
        d.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE), &tx);
        assert!(matches!(
            rx.try_recv(),
            Ok(AppMessage::Update(UpdateFlow::Apply))
        ));

        // Not eligible: 'u' is swallowed, no apply.
        let (tx2, mut rx2) = mpsc::unbounded_channel::<AppMessage>();
        let mut d2 = UpdateAvailableDialog::new(&status(InstallRoute::PackageManager {
            command: Some("brew upgrade kimun"),
        }));
        let state = d2.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE), &tx2);
        assert_eq!(state, EventState::Consumed);
        assert!(rx2.try_recv().is_err());
    }
}
