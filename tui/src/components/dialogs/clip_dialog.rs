//! The clip web page dialog: an address field, the address on the clipboard
//! offered under it, where the clip goes, and the keys. The rules (the
//! suggestion, the destination, what Enter asks for) live in
//! [`ClipPrompt`]; this file draws them and runs the keys.
//!
//! The clipboard is read once, when the dialog opens. A vault with a wiki
//! declaration can clip to a source or a plain note (F2 switches); any other
//! vault can only make plain notes and the dialog says nothing about wikis.
//! F3 changes the folder of a plain note with the same directory choice the
//! new-entry dialog uses. Enter closes the dialog and starts the clip in the
//! background ([`start_clip`]).

use std::sync::Arc;

use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::clip::ClipDestination;
use crate::components::Component;
use crate::components::dialogs::ValidationState;
use crate::components::dialogs::directory_picker::{DirectoryPicker, PickerEvent};
use crate::components::event_state::EventState;
use crate::components::hint_row::HintRow;
use crate::components::panel::{ModalSpec, modal_chrome};
use crate::components::single_line_input::{InputOutcome, SingleLineInput};
use crate::logic::clip_flow::{
    ADDRESS_LABEL, ClipPrompt, ClipRequest, FOLDER_LEAD, PLAIN_NOTE_LABEL, SUGGESTION_LEAD,
    SUGGESTION_TAIL, Submit, WIKI_SOURCE_LABEL, read_declaration, start_clip,
};
use crate::logic::message::{AppMessage, AppTx, OverlayData};
use crate::settings::themes::Theme;

/// Which part of the dialog has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Address,
    Folder,
}

pub struct ClipDialog {
    vault: Arc<NoteVault>,
    prompt: ClipPrompt,
    /// Why the last Enter was refused, until the field changes.
    error: Option<String>,
    /// The folder of a plain note (absolute): the one the dialog opened on
    /// until another is chosen.
    folder: VaultPath,
    input: SingleLineInput,
    picker: DirectoryPicker,
    focus: Focus,
    /// The folder line from the last render, a click target.
    folder_rect: Rect,
    /// The suggestion's text from the last render, a click target (empty
    /// when none is shown).
    suggestion_rect: Rect,
    hints: HintRow,
    folder_hints: HintRow,
}

impl ClipDialog {
    /// A dialog for `vault` that puts plain notes in `base`. It reads the
    /// clipboard now, and asks for the vault's wiki declaration and its
    /// directories in the background.
    pub fn new(base: VaultPath, vault: Arc<NoteVault>, tx: &AppTx) -> Self {
        let folder = base.absolute();
        let mut prompt = ClipPrompt::new(folder.clone());
        prompt.set_clipboard(
            crate::clipboard::with_app_clipboard(|clip| clip.peek_text()).as_deref(),
        );
        spawn_declaration_check(&vault, tx);
        super::new_entry_dialog::spawn_directory_load(&vault, tx);
        let mut dialog = Self {
            vault,
            prompt,
            error: None,
            folder,
            input: SingleLineInput::new(),
            picker: DirectoryPicker::new(),
            focus: Focus::Address,
            folder_rect: Rect::default(),
            suggestion_rect: Rect::default(),
            hints: HintRow::new(&[]),
            folder_hints: HintRow::new(&[
                (KeyCode::Enter, "Enter", "Choose"),
                (KeyCode::Tab, "Tab", "Address"),
                (KeyCode::Esc, "Esc", "Back"),
            ])
            .with_gap(3),
        };
        dialog.rebuild_hints();
        dialog
    }

    /// The text in the address field.
    #[cfg(test)]
    fn field(&self) -> &str {
        self.input.value()
    }

    /// The vault's wiki declaration was looked up: with one, a clip can go
    /// to a source, and it does by default. A broken one leaves plain notes
    /// and its message on the error line. Until this arrives Enter, F2 and F3
    /// do nothing, so a quick key cannot clip to the wrong place.
    pub fn on_declaration(&mut self, read: Result<bool, String>) {
        self.prompt.apply_declaration(read);
        self.rebuild_hints();
    }

    /// The vault's directories arrived for the folder choice.
    pub fn on_directories(&mut self, directories: Result<Vec<VaultPath>, String>) {
        self.picker.set_directories(directories, &self.folder);
    }

    /// The chips for the state now: only the keys that do something.
    fn rebuild_hints(&mut self) {
        let mut chips = vec![(KeyCode::Enter, "Enter", "Clip")];
        if self.prompt.suggestion.is_some() {
            chips.push((KeyCode::Tab, "Tab", "Paste"));
        }
        if self.prompt.can_toggle() {
            chips.push((KeyCode::F(2), "F2", "Destination"));
        }
        if self.folder_applies() {
            chips.push((KeyCode::F(3), "F3", "Folder"));
        }
        chips.push((KeyCode::Esc, "Esc", "Cancel"));
        self.hints = HintRow::new(&chips).with_gap(3);
    }

    /// Put the suggested address in the field (Tab, or a click on it).
    fn accept_suggestion(&mut self) {
        if let Some(address) = self.prompt.suggestion.clone() {
            self.prompt.accept_suggestion();
            self.input.set_value(address);
            self.error = None;
            self.rebuild_hints();
        }
    }

    /// True when the clip would be a plain note, which has a folder.
    fn folder_applies(&self) -> bool {
        matches!(self.prompt.destination(), ClipDestination::Note { .. })
    }

    fn set_focus(&mut self, focus: Focus) {
        if focus == Focus::Folder {
            if !self.folder_applies() {
                return;
            }
            self.picker.reset(&self.folder);
        }
        self.focus = focus;
    }

    fn choose_folder(&mut self, directory: VaultPath) {
        self.folder = directory.absolute();
        self.prompt.set_folder(self.folder.clone());
        self.set_focus(Focus::Address);
    }

    /// The request Enter makes, when it may be made now. A bad address sets
    /// the error line and keeps the text.
    fn try_submit(&mut self) -> Option<ClipRequest> {
        if !self.prompt.ready() {
            return None;
        }
        self.prompt.field = self.input.value().to_string();
        match self.prompt.submit() {
            Submit::Empty => None,
            Submit::Refused(reason) => {
                self.error = Some(reason);
                None
            }
            Submit::Ready(request) => Some(request),
        }
    }

    fn confirm(&mut self, tx: &AppTx) {
        let Some(request) = self.try_submit() else {
            return;
        };
        tx.send(AppMessage::CloseOverlay).ok();
        start_clip(Arc::clone(&self.vault), request, tx);
    }

    /// A click on a chip runs its key. Modal: every mouse event is consumed.
    pub fn handle_mouse(&mut self, m: &MouseEvent, tx: &AppTx) -> EventState {
        let chips = match self.focus {
            Focus::Address => &self.hints,
            Focus::Folder => &self.folder_hints,
        };
        if let Some(key) = chips.hit(m) {
            self.handle_key(key, tx);
            return EventState::Consumed;
        }
        match self.focus {
            Focus::Folder => {
                if let PickerEvent::Chosen(dir) = self.picker.handle_mouse(m) {
                    self.choose_folder(dir);
                }
            }
            Focus::Address => {
                if self.prompt.suggestion.is_some()
                    && crate::components::clickable::rect_hit(self.suggestion_rect, m)
                    && crate::components::clickable::is_left_press(m)
                {
                    self.accept_suggestion();
                } else if self.folder_applies()
                    && crate::components::clickable::rect_hit(self.folder_rect, m)
                    && crate::components::clickable::is_left_press(m)
                {
                    self.set_focus(Focus::Folder);
                }
            }
        }
        EventState::Consumed
    }

    pub fn handle_key(&mut self, key: KeyEvent, tx: &AppTx) -> EventState {
        if self.focus == Focus::Folder {
            if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
                self.set_focus(Focus::Address);
                return EventState::Consumed;
            }
            match self.picker.handle_key(key) {
                PickerEvent::Chosen(dir) => self.choose_folder(dir),
                PickerEvent::Back => self.set_focus(Focus::Address),
                PickerEvent::None => {}
            }
            return EventState::Consumed;
        }
        match key.code {
            KeyCode::Tab => {
                self.accept_suggestion();
                return EventState::Consumed;
            }
            KeyCode::F(2) if self.prompt.ready() => {
                self.prompt.toggle_destination();
                self.rebuild_hints();
                return EventState::Consumed;
            }
            KeyCode::F(3) if self.prompt.ready() => {
                self.set_focus(Focus::Folder);
                return EventState::Consumed;
            }
            _ => {}
        }
        match self.input.handle_key(&key) {
            InputOutcome::Submit => {
                self.confirm(tx);
                EventState::Consumed
            }
            InputOutcome::Cancel => {
                tx.send(AppMessage::CloseOverlay).ok();
                EventState::Consumed
            }
            InputOutcome::Changed => {
                self.prompt.field = self.input.value().to_string();
                self.error = None;
                EventState::Consumed
            }
            InputOutcome::Consumed => EventState::Consumed,
            InputOutcome::NotConsumed => EventState::NotConsumed,
        }
    }
}

fn width(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

/// `text` cut at its end to fit `budget` cells, with `...` where it was cut.
fn fit_end(text: &str, budget: usize) -> String {
    if width(text) <= budget {
        return text.to_string();
    }
    let keep = budget.saturating_sub(3);
    let mut out = String::new();
    for c in text.chars() {
        if width(&out) + unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) > keep {
            break;
        }
        out.push(c);
    }
    out.push_str("...");
    out
}

/// Look up, off the UI thread, whether the vault has a wiki declaration.
fn spawn_declaration_check(vault: &Arc<NoteVault>, tx: &AppTx) {
    let (vault, tx) = (Arc::clone(vault), tx.clone());
    tokio::spawn(async move {
        let read = read_declaration(&vault).await;
        tx.send(AppMessage::OverlayData(OverlayData::ClipDeclaration(read)))
            .ok();
    });
}

impl Component for ClipDialog {
    fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, _focused: bool) {
        let choosing = self.focus == Focus::Folder;
        let fixed = 13;
        // The choice takes up to 8 rows, fewer on a short terminal (it needs
        // 3: the filter line and two rows).
        let picker_height: u16 = if choosing {
            rect.height.saturating_sub(fixed + 2).clamp(3, 8)
        } else {
            0
        };
        let popup_area = super::fixed_centered_rect(72, fixed + picker_height, rect);
        let inner = modal_chrome(
            f,
            popup_area,
            theme,
            ModalSpec {
                title: Some(" Clip web page "),
                border: Some(Style::default().fg(theme.fg.to_ratatui())),
                ..Default::default()
            },
        );
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),             // 0: spacer
                Constraint::Length(1),             // 1: label
                Constraint::Length(3),             // 2: input
                Constraint::Length(1),             // 3: error
                Constraint::Length(1),             // 4: suggestion
                Constraint::Length(1),             // 5: destination
                Constraint::Length(1),             // 6: folder
                Constraint::Length(picker_height), // 7: folder choice
                Constraint::Length(1),             // 8: spacer
                Constraint::Length(1),             // 9: hint
                Constraint::Min(0),
            ])
            .split(inner);

        let bg = theme.bg_panel.to_ratatui();
        let fg = theme.fg.to_ratatui();
        let gray = theme.gray.to_ratatui();

        f.render_widget(
            Paragraph::new(format!("  {}", ADDRESS_LABEL.to_uppercase()))
                .style(Style::default().fg(gray).bg(bg)),
            rows[1],
        );
        super::render_name_field(f, rows[2], &mut self.input, ValidationState::Idle, theme);

        let shown = self
            .error
            .as_deref()
            .or_else(|| self.prompt.declaration_problem());
        if let Some(reason) = shown {
            f.render_widget(
                Paragraph::new(format!("  {reason}"))
                    .style(Style::default().fg(theme.red.to_ratatui()).bg(bg)),
                rows[3],
            );
        }
        self.suggestion_rect = Rect::default();
        if let Some(address) = &self.prompt.suggestion {
            // Dim, with the phrase and address (the click target) in the
            // action style. Cut at the end to fit the row, never wrapped.
            let (lead, label, tail) = ("  ", SUGGESTION_LEAD, SUGGESTION_TAIL);
            let budget = (rows[4].width as usize)
                .saturating_sub(width(lead) + width(label) + width(tail))
                .max(1);
            let shown = fit_end(address, budget);
            let target = Rect::new(
                rows[4].x + width(lead) as u16,
                rows[4].y,
                ((width(label) + width(&shown)) as u16).min(rows[4].width),
                1,
            );
            crate::components::clickable::register(target);
            self.suggestion_rect = target;
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(lead, Style::default().fg(gray)),
                    Span::styled(
                        format!("{label}{shown}"),
                        Style::default().bg(bg).patch(theme.action()),
                    ),
                    Span::styled(tail, Style::default().fg(gray)),
                ]))
                .style(Style::default().bg(bg)),
                rows[4],
            );
        }
        if self.prompt.can_toggle() {
            let kind = if self.folder_applies() {
                PLAIN_NOTE_LABEL
            } else {
                WIKI_SOURCE_LABEL
            };
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled("  Save as: ", Style::default().fg(gray)),
                    Span::styled(kind, Style::default().fg(fg)),
                ]))
                .style(Style::default().bg(bg)),
                rows[5],
            );
        }
        self.folder_rect = rows[6];
        if self.folder_applies() {
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!("  {FOLDER_LEAD}"), Style::default().fg(gray)),
                    Span::styled(self.folder.to_string(), Style::default().fg(fg)),
                ]))
                .style(Style::default().bg(bg)),
                rows[6],
            );
        }
        if choosing {
            self.picker.render(f, rows[7], theme);
            self.folder_hints
                .render(f, rows[9], Style::default().fg(gray).bg(bg), theme);
        } else {
            let can_clip = self.prompt.ready() && self.prompt.has_address();
            super::render_confirm_hints(f, rows[9], &mut self.hints, can_clip, can_clip, fg, theme);
        }
    }
}

impl_dialog!(ClipDialog);

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kimun_core::NoteVault;
    use kimun_core::nfs::VaultPath;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{Terminal, backend::TestBackend};
    use tokio::sync::mpsc;

    use super::*;
    use crate::clipboard::test_clipboard;
    use crate::components::Component;
    use crate::logic::message::{AppMessage, AppTx};
    use crate::settings::themes::Theme;

    /// Set what this thread's test clipboard holds: a text, or a read
    /// that fails with a reason.
    fn hold(text: Result<String, String>) {
        test_clipboard(|fake| fake.text = Some(text.map_err(Some)));
    }

    fn clipboard_reads() -> usize {
        test_clipboard(|fake| fake.reads)
    }

    const ADDRESS: &str = "https://example.com/a";

    async fn open(
        vault: Arc<NoteVault>,
    ) -> (ClipDialog, AppTx, mpsc::UnboundedReceiver<AppMessage>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let d = ClipDialog::new(VaultPath::new("/notes"), vault, &tx);
        (d, tx, rx)
    }

    fn press(d: &mut ClipDialog, code: KeyCode, tx: &AppTx) {
        d.handle_key(KeyEvent::new(code, KeyModifiers::NONE), tx);
    }

    fn screen(d: &mut ClipDialog) -> String {
        let theme = Theme::gruvbox_dark();
        let mut t = Terminal::new(TestBackend::new(100, 40)).unwrap();
        t.draw(|f| d.render(f, f.area(), &theme, true)).unwrap();
        let buf = t.backend().buffer();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The editor and the clip dialog share the app's one clipboard: an
    /// address copied in the editor is the dialog's suggestion.
    #[tokio::test]
    async fn an_address_copied_in_the_editor_is_the_suggestion() {
        use crate::components::events::InputEvent;
        use crate::components::text_editor::TextEditorComponent;
        let (tx, _editor_rx) = mpsc::unbounded_channel();
        let mut editor = TextEditorComponent::new(
            crate::keys::KeyBindings::empty(),
            &crate::settings::AppSettings::default(),
        );
        editor.set_text(ADDRESS.to_string());
        for (code, mods) in [
            (KeyCode::End, KeyModifiers::SHIFT),
            (KeyCode::Char('c'), KeyModifiers::CONTROL),
        ] {
            editor.handle_input(&InputEvent::Key(KeyEvent::new(code, mods)), &tx);
        }
        assert_eq!(test_clipboard(|fake| fake.writes.clone()), vec![ADDRESS]);
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, _tx, _rx) = open(vault).await;
        let text = screen(&mut d);
        assert!(
            text.contains(&format!("Paste from clipboard: {ADDRESS} (Tab)")),
            "{text}"
        );
    }

    #[tokio::test]
    async fn the_suggestion_shows_and_tab_fills_the_field() {
        hold(Ok(ADDRESS.to_string()));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, _rx) = open(vault).await;
        assert!(d.field().is_empty());
        let text = screen(&mut d);
        assert!(
            text.contains(&format!("Paste from clipboard: {ADDRESS} (Tab)")),
            "{text}"
        );
        press(&mut d, KeyCode::Tab, &tx);
        assert_eq!(d.field(), ADDRESS);
    }

    fn row_of(text: &str, needle: &str) -> usize {
        text.lines()
            .position(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("no {needle:?} in\n{text}"))
    }

    #[tokio::test]
    async fn the_suggestion_renders_below_the_field_and_the_caption_is_shared() {
        hold(Ok(ADDRESS.to_string()));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, _rx) = open(vault).await;
        let text = screen(&mut d);
        assert!(text.contains("WEB ADDRESS"), "{text}");
        assert!(!text.contains("WEB PAGE"), "{text}");
        let label = row_of(&text, "WEB ADDRESS");
        let suggestion = row_of(&text, "Paste from clipboard");
        // The caption, the three rows of the field, then the error row (empty
        // here), then the suggestion.
        assert_eq!(suggestion, label + 5, "{text}");
        // A bad address puts its reason directly under the field, above the
        // suggestion, and nothing moves.
        d.on_declaration(Ok(false));
        for c in "http://x.test".chars() {
            press(&mut d, KeyCode::Char(c), &tx);
        }
        press(&mut d, KeyCode::Enter, &tx);
        let text = screen(&mut d);
        assert_eq!(row_of(&text, "Only https addresses"), label + 4, "{text}");
        assert_eq!(row_of(&text, "Paste from clipboard"), suggestion, "{text}");
    }

    #[tokio::test]
    async fn a_click_on_the_suggestion_fills_the_field() {
        hold(Ok(ADDRESS.to_string()));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, _rx) = open(vault).await;
        let theme = Theme::gruvbox_dark();
        let mut t = Terminal::new(TestBackend::new(100, 40)).unwrap();
        t.draw(|f| d.render(f, f.area(), &theme, true)).unwrap();
        let (col, row) =
            crate::test_support::find_text(t.backend().buffer(), "Paste from clipboard").unwrap();
        let crate::components::events::InputEvent::Mouse(click) =
            crate::test_support::mouse_down_at(col + 2, row)
        else {
            unreachable!()
        };
        d.handle_mouse(&click, &tx);
        assert_eq!(d.field(), ADDRESS);
    }

    #[tokio::test]
    async fn a_long_address_is_cut_to_the_line() {
        let long = format!("https://example.com/{}", "a".repeat(300));
        hold(Ok(long));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, _tx, _rx) = open(vault).await;
        let text = screen(&mut d);
        let line = text.lines().find(|l| l.contains("Paste from")).unwrap();
        assert!(line.contains("(Tab)"), "{line}");
    }

    #[tokio::test]
    async fn enter_on_an_empty_field_does_nothing() {
        hold(Err("no clipboard".into()));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, mut rx) = open(vault).await;
        press(&mut d, KeyCode::Enter, &tx);
        tokio::task::yield_now().await;
        // The dialog's own background tasks may report back. Only a close or
        // a flash would mean the Enter did something.
        let did_something = drain(&mut rx)
            .iter()
            .any(|m| matches!(m, AppMessage::CloseOverlay | AppMessage::FlashMessage(_)));
        assert!(!did_something);
        assert!(!screen(&mut d).contains("Paste from clipboard"));
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<AppMessage>) -> Vec<AppMessage> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    async fn type_text(d: &mut ClipDialog, text: &str, tx: &AppTx) {
        for c in text.chars() {
            press(d, KeyCode::Char(c), tx);
        }
    }

    #[tokio::test]
    async fn a_bad_address_stays_in_the_dialog_with_its_reason_and_the_text() {
        hold(Err("none".into()));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, mut rx) = open(vault).await;
        d.on_declaration(Ok(false));
        type_text(&mut d, "http://example.com/a", &tx).await;
        press(&mut d, KeyCode::Enter, &tx);
        tokio::task::yield_now().await;
        let sent = drain(&mut rx);
        assert!(
            !sent
                .iter()
                .any(|m| matches!(m, AppMessage::CloseOverlay | AppMessage::FlashMessage(_))),
            "{sent:?}"
        );
        assert_eq!(d.field(), "http://example.com/a");
        let text = screen(&mut d);
        assert!(
            text.contains("Only https addresses can be clipped"),
            "{text}"
        );
        // Editing the field clears the reason.
        press(&mut d, KeyCode::Char('b'), &tx);
        let text = screen(&mut d);
        assert!(!text.contains("Only https addresses"), "{text}");
    }

    #[tokio::test]
    async fn enter_before_the_declaration_is_known_does_nothing() {
        hold(Err("none".into()));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, mut rx) = open(vault).await;
        type_text(&mut d, ADDRESS, &tx).await;
        assert!(d.try_submit().is_none());
        press(&mut d, KeyCode::Enter, &tx);
        tokio::task::yield_now().await;
        assert!(
            !drain(&mut rx)
                .iter()
                .any(|m| matches!(m, AppMessage::CloseOverlay | AppMessage::FlashMessage(_)))
        );
        // F3 does not move the keyboard to the folder choice yet.
        press(&mut d, KeyCode::F(3), &tx);
        assert_eq!(d.focus, Focus::Address);
    }

    #[tokio::test]
    async fn in_a_wiki_vault_enter_after_the_declaration_asks_for_a_source() {
        hold(Err("none".into()));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, _rx) = open(vault).await;
        type_text(&mut d, ADDRESS, &tx).await;
        d.on_declaration(Ok(true));
        let request = d.try_submit().expect("a request");
        assert_eq!(request.destination, ClipDestination::Source);
        assert_eq!(request.address, ADDRESS);
    }

    #[tokio::test]
    async fn a_vault_without_a_declaration_shows_no_toggle_and_no_wiki() {
        hold(Ok(ADDRESS.to_string()));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, mut rx) = open(vault).await;
        // The declaration check reports back through the overlay data.
        loop {
            let msg = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
                .await
                .unwrap()
                .unwrap();
            if let AppMessage::OverlayData(crate::logic::message::OverlayData::ClipDeclaration(w)) =
                msg
            {
                d.on_declaration(w);
                break;
            }
        }
        let text = screen(&mut d).to_lowercase();
        assert!(!text.contains("wiki"), "{text}");
        assert!(!text.contains("[f2]"), "{text}");
        assert!(text.contains("saving in: /notes"), "{text}");
        // The toggle key does nothing here.
        press(&mut d, KeyCode::F(2), &tx);
        assert!(!screen(&mut d).to_lowercase().contains("wiki"));
    }

    #[tokio::test]
    async fn a_wiki_vault_offers_the_toggle() {
        hold(Err("none".into()));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, _rx) = open(vault).await;
        d.on_declaration(Ok(true));
        let text = screen(&mut d);
        assert!(text.contains("Wiki source"), "{text}");
        assert!(text.contains("[F2]"), "{text}");
        assert!(
            !text.contains("Saving in:"),
            "a source has no folder: {text}"
        );
        press(&mut d, KeyCode::F(2), &tx);
        let text = screen(&mut d);
        assert!(text.contains("Plain note"), "{text}");
        assert!(text.contains("Saving in: /notes"), "{text}");
    }

    #[tokio::test]
    async fn the_clipboard_is_read_once_at_open() {
        hold(Ok(ADDRESS.to_string()));
        let before = clipboard_reads();
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, _rx) = open(vault).await;
        press(&mut d, KeyCode::Char('x'), &tx);
        screen(&mut d);
        d.on_declaration(Ok(true));
        screen(&mut d);
        assert_eq!(clipboard_reads() - before, 1);
    }

    #[tokio::test]
    async fn enter_closes_flashes_the_host_and_clips_in_the_background() {
        hold(Err("none".into()));
        let vault = crate::test_support::temp_vault("clip-dialog").await;
        let (mut d, tx, mut rx) = open(vault).await;
        // A host name passes the address check and the resolver refuses it
        // before any request leaves the machine.
        d.on_declaration(Ok(false));
        for c in "https://localhost/x".chars() {
            press(&mut d, KeyCode::Char(c), &tx);
        }
        press(&mut d, KeyCode::Enter, &tx);
        let mut flashes = Vec::new();
        let mut closed = false;
        let mut result = None;
        while flashes.is_empty() || result.is_none() {
            let msg = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
                .await
                .expect("timed out")
                .expect("closed");
            match msg {
                AppMessage::CloseOverlay => closed = true,
                AppMessage::FlashMessage(m) => flashes.push(m),
                AppMessage::ClipFinished { text, notice, open } => {
                    result = Some((text, notice, open))
                }
                _ => {}
            }
        }
        assert!(closed);
        assert_eq!(flashes[0], "Clipping localhost…");
        let (text, notice, open) = result.unwrap();
        assert!(!text.starts_with("Clipping"), "{text}");
        // A failure is a notice and opens nothing.
        assert!(notice && open.is_none());
    }

    /// A vault whose `.kimun/wiki.toml` does not parse.
    async fn broken_wiki_vault() -> Arc<NoteVault> {
        let dir = tempfile::TempDir::new_in(crate::test_tmp::root())
            .unwrap()
            .keep();
        std::fs::create_dir_all(dir.join(".kimun")).unwrap();
        std::fs::write(dir.join(".kimun").join("wiki.toml"), "not = [valid").unwrap();
        let ws = crate::test_support::sys(&dir);
        Arc::new(
            NoteVault::new(crate::test_support::vault_config(ws))
                .await
                .unwrap(),
        )
    }

    #[tokio::test]
    async fn a_broken_wiki_declaration_shows_its_message_and_still_clips_a_plain_note() {
        hold(Err("none".into()));
        let vault = broken_wiki_vault().await;
        let (mut d, tx, mut rx) = open(vault).await;
        let read = loop {
            let msg = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
                .await
                .unwrap()
                .unwrap();
            if let AppMessage::OverlayData(crate::logic::message::OverlayData::ClipDeclaration(
                read,
            )) = msg
            {
                break read;
            }
        };
        let message = read.clone().expect_err("the declaration is broken");
        assert!(message.contains("wiki.toml"), "{message}");
        d.on_declaration(read);
        type_text(&mut d, ADDRESS, &tx).await;
        // The message stays while the user types.
        let text = screen(&mut d);
        assert!(text.contains(message.lines().next().unwrap()), "{text}");
        assert!(!text.contains("Wiki source"), "{text}");
        assert!(!text.contains("[F2]"), "{text}");
        let request = d.try_submit().expect("a plain note request");
        assert!(matches!(request.destination, ClipDestination::Note { .. }));
    }
}
