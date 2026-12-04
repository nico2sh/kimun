use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

use crate::components::event_state::EventState;
use crate::components::events::InputEvent;
use crate::components::single_line_input::{InputOutcome, SingleLineInput};
use crate::logic::preferences::{
    BASE_URL_HINT, KEY_LABEL, LlmDraft, REMOVE_KEY_LABEL, RetrievalDraft, UNDO_REMOVE_KEY_LABEL,
    WRITE_CARDS_HINT, WRITE_CARDS_LABEL,
};
use crate::settings::themes::Theme;

use super::{ClickMap, text_rect};

/// The section's selectable rows, in screen order. The click map names a row
/// by its index in [`Row::ALL`], so an id stays the same when a row hides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Provider,
    Model,
    BaseUrl,
    Key,
    RemoveKey,
    Cards,
}

impl Row {
    /// Gives `value`, the text of this row's field, to the draft. Only the
    /// text rows have a field: the others are never passed here.
    fn commit(self, value: &str, draft: &mut LlmDraft) {
        match self {
            Row::Model => draft.set_model(value),
            Row::BaseUrl => draft.set_base_url(value),
            Row::Key => draft.set_key_text(value),
            Row::Provider | Row::RemoveKey | Row::Cards => {}
        }
    }

    const ALL: [Row; 6] = [
        Row::Provider,
        Row::Model,
        Row::BaseUrl,
        Row::Key,
        Row::RemoveKey,
        Row::Cards,
    ];

    fn id(self) -> usize {
        self as usize
    }

    fn from_id(id: usize) -> Row {
        Row::ALL.get(id).copied().unwrap_or(Row::Provider)
    }

    /// Whether the row shows for `draft`. The base URL is for `openai` only.
    /// "Remove key" needs a saved key for the draft's endpoint, or a marked
    /// removal to take back. A `llm.toml` that cannot be read leaves only the
    /// card row: the card switch lives in the vault, not in that file.
    fn shown(self, draft: &LlmDraft) -> bool {
        if draft.load_error.is_some() {
            return self == Row::Cards;
        }
        match self {
            Row::BaseUrl => draft.shows_base_url(),
            Row::RemoveKey => draft.has_saved_key() || draft.removing_key(),
            Row::Provider | Row::Model | Row::Key | Row::Cards => true,
        }
    }
}

/// Preferences section for the AI provider Ask uses: the fields of
/// `llm.toml` ([`LlmDraft`]) and the card switch of the open vault
/// ([`RetrievalDraft`]). Provider is a `◀ ▶` choice, model and base URL are
/// fields. The base URL row is there for `openai` only. The API key is a
/// masked field that only takes a new key: the saved key is never shown, and
/// the field draws one `•` per typed character. "Remove key" marks the saved
/// key for removal. Every edit commits to the drafts, which the screen saves
/// with the settings.
pub struct LlmSection {
    selected: Row,
    model_input: SingleLineInput,
    base_url_input: SingleLineInput,
    key_input: SingleLineInput,
    clicks: ClickMap,
}

impl LlmSection {
    /// The fields, prefilled with the draft's values. The key field starts
    /// empty: an empty field keeps the saved key.
    pub fn new(draft: &LlmDraft) -> Self {
        Self {
            selected: Row::Provider,
            model_input: SingleLineInput::with_value(draft.model.clone()),
            base_url_input: SingleLineInput::with_value(draft.base_url.clone()),
            key_input: SingleLineInput::masked(),
            clicks: ClickMap::default(),
        }
    }

    /// Empties the key field. The screen calls this after a save that
    /// worked, when the draft keeps the saved key again.
    pub fn clear_key(&mut self) {
        self.key_input.clear();
    }

    /// The text field of `row`. `None` for a row without one.
    fn input_mut(&mut self, row: Row) -> Option<&mut SingleLineInput> {
        match row {
            Row::Model => Some(&mut self.model_input),
            Row::BaseUrl => Some(&mut self.base_url_input),
            Row::Key => Some(&mut self.key_input),
            Row::Provider | Row::RemoveKey | Row::Cards => None,
        }
    }

    /// The rows that show for `draft`, in screen order.
    fn rows(draft: &LlmDraft) -> Vec<Row> {
        Row::ALL.into_iter().filter(|r| r.shown(draft)).collect()
    }

    /// Keeps the selection on a row that shows. An edit can hide the
    /// selected row, as a provider change hides the base URL. The selection
    /// then moves to the nearest row above it.
    fn settle_selection(&mut self, draft: &LlmDraft) {
        if !self.selected.shown(draft) {
            self.selected = Row::ALL[..self.selected.id()]
                .iter()
                .rev()
                .copied()
                .find(|r| r.shown(draft))
                .or_else(|| Row::ALL.into_iter().find(|r| r.shown(draft)))
                .unwrap_or(Row::Provider);
        }
    }

    /// Resolve a click: a row selects it, `◀`/`▶` change the provider, and
    /// `[Remove key]` and the checkbox act. Clicking the selected "Remove
    /// key" or card row acts too.
    pub fn handle_mouse(&mut self, m: &MouseEvent) -> Option<KeyEvent> {
        let activate =
            matches!(self.selected, Row::RemoveKey | Row::Cards).then_some(KeyCode::Enter);
        self.clicks
            .resolve(m, Some(self.selected.id()), activate)
            .into_key(|row| self.selected = Row::from_id(row))
    }

    pub fn handle_input(
        &mut self,
        event: &InputEvent,
        draft: &mut LlmDraft,
        cards: &mut RetrievalDraft,
    ) -> EventState {
        let InputEvent::Key(key) = event else {
            return EventState::NotConsumed;
        };
        self.settle_selection(draft);
        let rows = Self::rows(draft);
        let at = rows.iter().position(|r| *r == self.selected).unwrap_or(0);
        match key.code {
            KeyCode::Up => {
                self.selected = rows[(at + rows.len() - 1) % rows.len()];
                return EventState::Consumed;
            }
            KeyCode::Down => {
                self.selected = rows[(at + 1) % rows.len()];
                return EventState::Consumed;
            }
            _ => {}
        }
        let row = self.selected;
        let input = match row {
            Row::Provider => {
                return match key.code {
                    KeyCode::Left | KeyCode::Char('h') => {
                        draft.cycle_provider(false);
                        EventState::Consumed
                    }
                    KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                        draft.cycle_provider(true);
                        EventState::Consumed
                    }
                    _ => EventState::NotConsumed,
                };
            }
            Row::RemoveKey => {
                return match key.code {
                    KeyCode::Enter | KeyCode::Char(' ') => {
                        if draft.removing_key() {
                            draft.undo_remove_key();
                        } else {
                            // The removal drops a typed key, so the field
                            // must not keep showing its dots.
                            draft.remove_key();
                            self.key_input.clear();
                        }
                        EventState::Consumed
                    }
                    _ => EventState::NotConsumed,
                };
            }
            Row::Cards => {
                return match key.code {
                    // A disabled switch ignores the toggle, and the key is
                    // still taken, so Enter does not save and close.
                    KeyCode::Enter | KeyCode::Char(' ') => {
                        cards.set_write_cards(!cards.write_cards());
                        EventState::Consumed
                    }
                    _ => EventState::NotConsumed,
                };
            }
            Row::Model | Row::BaseUrl | Row::Key => {
                self.input_mut(row).expect("a text row has a field")
            }
        };
        match input.handle_key(key) {
            InputOutcome::Changed => {
                row.commit(input.value(), draft);
                EventState::Consumed
            }
            InputOutcome::Consumed => EventState::Consumed,
            // Enter/Esc bubble up so the screen keeps its save/close flow.
            InputOutcome::Submit | InputOutcome::Cancel | InputOutcome::NotConsumed => {
                EventState::NotConsumed
            }
        }
    }

    /// Paste into the selected field: the model, the base URL or the key.
    /// Newlines are dropped, since each field holds one line. Other rows
    /// ignore a paste. A pasted key shows as dots, like a typed one.
    pub fn handle_paste(&mut self, text: &str, draft: &mut LlmDraft) -> EventState {
        self.settle_selection(draft);
        let row = self.selected;
        let Some(input) = self.input_mut(row) else {
            return EventState::NotConsumed;
        };
        let line: String = text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
        input.insert_str(&line);
        row.commit(input.value(), draft);
        EventState::Consumed
    }

    pub fn render(
        &mut self,
        f: &mut Frame,
        rect: Rect,
        theme: &Theme,
        focused: bool,
        draft: &LlmDraft,
        cards: &RetrievalDraft,
    ) {
        let block = Block::default()
            .title("AI provider")
            .borders(Borders::ALL)
            .border_style(theme.border_style(focused))
            .style(theme.base_style());
        let inner = block.inner(rect);
        f.render_widget(block, rect);
        self.clicks.clear();

        let gray = Style::default()
            .fg(theme.gray.to_ratatui())
            .bg(theme.bg.to_ratatui());

        self.settle_selection(draft);
        let value_style = |selected: Row, row: Row| {
            if focused && selected == row {
                Style::default()
                    .fg(theme.accent.to_ratatui())
                    .bg(theme.bg.to_ratatui())
            } else {
                theme.base_style()
            }
        };

        if let Some(error) = &draft.load_error {
            // The error, then the card switch, which does not depend on the
            // file.
            let text = format!(
                "{error}\n\nFix the file by hand (it may hold your key), or delete it and run `kimun llm set`."
            );
            let parts = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(6),
                    Constraint::Length(1),
                    Constraint::Min(0),
                ])
                .split(inner);
            f.render_widget(
                Paragraph::new(text)
                    .style(theme.base_style())
                    .wrap(Wrap { trim: false }),
                parts[0],
            );
            let style = value_style(self.selected, Row::Cards);
            self.render_cards(f, parts[1], parts[2], theme, style, cards);
            return;
        }

        let shows_base_url = Row::BaseUrl.shown(draft);
        let shows_remove = Row::RemoveKey.shown(draft);
        let key_hint = draft.key_hint();
        let override_line = draft.override_line();
        let on = |shown: bool| Constraint::Length(u16::from(shown));
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                on(true),                    // 0 provider label
                on(true),                    // 1 provider value
                on(true),                    // 2 spacer
                on(true),                    // 3 model label
                on(true),                    // 4 model value
                on(true),                    // 5 spacer
                on(shows_base_url),          // 6 base URL label
                on(shows_base_url),          // 7 base URL value
                on(shows_base_url),          // 8 spacer
                on(true),                    // 9 key label
                on(true),                    // 10 key value
                on(key_hint.is_some()),      // 11 key hint
                on(true),                    // 12 key line
                on(override_line.is_some()), // 13 override line
                on(shows_remove),            // 14 Remove key
                on(true),                    // 15 provider hint
                on(true),                    // 16 spacer
                on(true),                    // 17 card checkbox
                Constraint::Min(0),          // 18 card reason and hint
            ])
            .split(inner);

        let selected = self.selected;
        let value_style = |row: Row| value_style(selected, row);

        // Provider.
        self.clicks.row(rows[0], Row::Provider.id());
        self.clicks.row(rows[1], Row::Provider.id());
        f.render_widget(
            Paragraph::new("Provider").style(theme.base_style()),
            rows[0],
        );
        let label = draft.provider.label();
        let right_col = format!("  ◀  {label}  ").width() as u16;
        self.clicks
            .control(text_rect(rows[1], 2, 1), Row::Provider.id(), KeyCode::Left);
        self.clicks.control(
            text_rect(rows[1], right_col, 1),
            Row::Provider.id(),
            KeyCode::Right,
        );
        let line = Line::from(vec![
            Span::raw("  "),
            Span::styled("◀", theme.action()),
            Span::raw(format!("  {label}  ")),
            Span::styled("▶", theme.action()),
            Span::raw("   (←/→ to change)"),
        ]);
        f.render_widget(
            Paragraph::new(line).style(value_style(Row::Provider)),
            rows[1],
        );

        // Model, base URL and key.
        let mut fields = vec![(3, 4, Row::Model, "Model", "model name")];
        if shows_base_url {
            fields.push((
                6,
                7,
                Row::BaseUrl,
                "Base URL (OpenAI-compatible server, optional)",
                BASE_URL_HINT,
            ));
        }
        fields.push((9, 10, Row::Key, KEY_LABEL, draft.key_placeholder()));
        for (label_row, value_row, row, label, placeholder) in fields {
            self.clicks.row(rows[label_row], row.id());
            self.clicks.row(rows[value_row], row.id());
            f.render_widget(
                Paragraph::new(label).style(theme.base_style()),
                rows[label_row],
            );
            let caret = focused && self.selected == row;
            let input = self.input_mut(row).expect("a text row has a field");
            if input.is_empty() {
                f.render_widget(
                    Paragraph::new(format!("  {placeholder}")).style(gray),
                    rows[value_row],
                );
                if caret {
                    f.set_cursor_position(ratatui::layout::Position {
                        x: rows[value_row].x + 2,
                        y: rows[value_row].y,
                    });
                }
            } else {
                input.render(f, rows[value_row], value_style(row), 2, caret);
            }
        }
        if let Some(hint) = key_hint {
            f.render_widget(Paragraph::new(format!("  {hint}")).style(gray), rows[11]);
        }
        f.render_widget(
            Paragraph::new(format!("  {}", draft.key_line())).style(theme.base_style()),
            rows[12],
        );
        if let Some(line) = override_line {
            f.render_widget(Paragraph::new(format!("  {line}")).style(gray), rows[13]);
        }
        if shows_remove {
            let label = if draft.removing_key() {
                UNDO_REMOVE_KEY_LABEL
            } else {
                REMOVE_KEY_LABEL
            };
            let button = format!("[{label}]");
            self.clicks.row(rows[14], Row::RemoveKey.id());
            self.clicks.control(
                text_rect(rows[14], 2, button.width() as u16),
                Row::RemoveKey.id(),
                KeyCode::Enter,
            );
            let line = Line::from(vec![Span::raw("  "), Span::styled(button, theme.action())]);
            f.render_widget(
                Paragraph::new(line).style(value_style(Row::RemoveKey)),
                rows[14],
            );
        }
        f.render_widget(
            Paragraph::new("Ask uses this provider when it is set.").style(gray),
            rows[15],
        );

        self.render_cards(f, rows[17], rows[18], theme, value_style(Row::Cards), cards);
    }

    /// The card switch in `checkbox_row`, with its reason and hint below it
    /// in `hint_area`.
    fn render_cards(
        &mut self,
        f: &mut Frame,
        checkbox_row: Rect,
        hint_area: Rect,
        theme: &Theme,
        row_style: Style,
        cards: &RetrievalDraft,
    ) {
        let gray = Style::default()
            .fg(theme.gray.to_ratatui())
            .bg(theme.bg.to_ratatui());
        // The card switch: label, then `[x]`, as the Display section draws
        // its checkboxes. A disabled switch draws gray and takes no click.
        let label = format!("{WRITE_CARDS_LABEL}  ");
        let checkbox = if cards.write_cards() { "[x]" } else { "[ ]" };
        self.clicks.row(checkbox_row, Row::Cards.id());
        if cards.enabled() {
            self.clicks.control(
                text_rect(checkbox_row, label.width() as u16, 3),
                Row::Cards.id(),
                KeyCode::Enter,
            );
        }
        let box_style = if cards.enabled() {
            theme.action()
        } else {
            gray
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(label),
                Span::styled(checkbox, box_style),
            ]))
            .style(row_style),
            checkbox_row,
        );
        let mut text = vec![];
        if let Some(reason) = cards.disabled_reason() {
            text.push(Line::styled(reason.to_string(), theme.base_style()));
        }
        if let Some(notice) = cards.notice() {
            text.push(Line::styled(notice, theme.base_style()));
        }
        text.push(Line::styled(WRITE_CARDS_HINT, gray));
        f.render_widget(
            Paragraph::new(text)
                .style(theme.base_style())
                .wrap(Wrap { trim: false }),
            hint_area,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::config::{ConfigError, LlmFields, LlmFileView};
    use crate::agent::llm::Provider;
    use crate::logic::preferences::KEY_LINE_REMOVED;
    use kimun_core::system::SystemPath;
    use ratatui::crossterm::event::{KeyEventKind, KeyEventState, KeyModifiers};

    fn key(code: KeyCode) -> InputEvent {
        InputEvent::Key(KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        })
    }

    fn draft_with_key(provider: Provider, has_file_key: bool) -> LlmDraft {
        LlmDraft::from_loaded(Ok(Some(LlmFileView {
            fields: LlmFields {
                provider,
                model: "m".into(),
                base_url: None,
            },
            has_file_key,
        })))
    }

    fn draft(provider: Provider) -> LlmDraft {
        draft_with_key(provider, true)
    }

    /// A card switch with no workspace: disabled.
    fn no_cards() -> RetrievalDraft {
        RetrievalDraft::load_for(None)
    }

    fn workspace(dir: &tempfile::TempDir) -> SystemPath {
        SystemPath::try_absolute(dir.path()).unwrap()
    }

    fn render_with(section: &mut LlmSection, d: &LlmDraft, cards: &RetrievalDraft) -> String {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let mut terminal = Terminal::new(TestBackend::new(80, 32)).unwrap();
        let theme = Theme::gruvbox_dark();
        terminal
            .draw(|f| section.render(f, f.area(), &theme, true, d, cards))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    fn render(section: &mut LlmSection, d: &LlmDraft) -> String {
        render_with(section, d, &no_cards())
    }

    /// Move the selection down `n` rows.
    fn down(s: &mut LlmSection, d: &mut LlmDraft, c: &mut RetrievalDraft, n: usize) {
        for _ in 0..n {
            s.handle_input(&key(KeyCode::Down), d, c);
        }
    }

    #[test]
    fn right_changes_the_provider_and_typing_edits_the_model() {
        let mut d = draft(Provider::Anthropic);
        let mut c = no_cards();
        let mut s = LlmSection::new(&d);
        s.handle_input(&key(KeyCode::Right), &mut d, &mut c);
        assert_eq!(d.provider, Provider::OpenAi);
        down(&mut s, &mut d, &mut c, 1);
        s.handle_input(&key(KeyCode::Char('x')), &mut d, &mut c);
        assert_eq!(d.model, "mx");
        assert!(d.dirty());
    }

    #[test]
    fn the_base_url_row_is_there_for_openai_only() {
        let mut d = draft(Provider::OpenAi);
        let mut c = no_cards();
        let mut s = LlmSection::new(&d);
        assert!(render(&mut s, &d).contains("Base URL"));
        down(&mut s, &mut d, &mut c, 2);
        s.handle_input(&key(KeyCode::Char('h')), &mut d, &mut c);
        assert_eq!(d.base_url, "h", "the third row is the base URL");
        d.set_provider(Provider::Mistral);
        assert!(!render(&mut s, &d).contains("Base URL"));
        // The hidden base URL row hands the selection to the model row
        // above it, so Down goes to the key field.
        down(&mut s, &mut d, &mut c, 1);
        s.handle_input(&key(KeyCode::Char('k')), &mut d, &mut c);
        assert_eq!(d.model, "m");
        assert!(render(&mut s, &d).contains("•"));
    }

    #[test]
    fn typing_a_key_renders_only_dots_and_the_key_source() {
        let mut d = draft_with_key(Provider::Anthropic, false);
        let mut c = no_cards();
        let mut s = LlmSection::new(&d);
        let flat = render(&mut s, &d);
        assert!(flat.contains("Anthropic"), "{flat}");
        assert!(flat.contains(KEY_LABEL), "{flat}");
        assert!(flat.contains(d.key_placeholder()), "{flat}");
        // Provider, model, then the key field (no base URL, no saved key).
        down(&mut s, &mut d, &mut c, 2);
        for ch in "sk-secret".chars() {
            s.handle_input(&key(KeyCode::Char(ch)), &mut d, &mut c);
        }
        assert!(d.dirty(), "the typed key reaches the draft");
        let flat = render(&mut s, &d);
        assert!(flat.contains("•••••••••"), "{flat}");
        assert!(!flat.contains("sk-secret"), "{flat}");
        assert!(!flat.contains("secret"), "{flat}");
        assert!(flat.contains(&d.key_line()), "{flat}");
        assert!(flat.contains("key: "), "{flat}");
        // No saved key: "Remove key" is not offered.
        assert!(!flat.contains(REMOVE_KEY_LABEL), "{flat}");
    }

    #[test]
    fn a_pasted_key_renders_only_dots_and_makes_the_draft_dirty() {
        let mut d = draft_with_key(Provider::Anthropic, false);
        let mut c = no_cards();
        let mut s = LlmSection::new(&d);
        // Provider, model, then the key field.
        down(&mut s, &mut d, &mut c, 2);
        assert_eq!(
            s.handle_paste("sk-pasted\r\n", &mut d),
            EventState::Consumed
        );
        assert!(d.dirty(), "the model is set, so the pasted key counts");
        let flat = render(&mut s, &d);
        assert!(flat.contains("•••••••••"), "{flat}");
        assert!(
            !flat.contains("••••••••••"),
            "the newlines were dropped: {flat}"
        );
        assert!(!flat.contains("pasted"), "{flat}");
        // Key, cards, then the provider row, which ignores a paste.
        down(&mut s, &mut d, &mut c, 2);
        assert_eq!(s.handle_paste("x", &mut d), EventState::NotConsumed);
    }

    #[test]
    fn remove_key_changes_the_key_line_and_undo_takes_it_back() {
        let mut d = draft(Provider::Anthropic);
        let mut c = no_cards();
        let mut s = LlmSection::new(&d);
        assert!(render(&mut s, &d).contains(REMOVE_KEY_LABEL));
        // Type a key first: the removal drops it and clears the field.
        down(&mut s, &mut d, &mut c, 2);
        s.handle_input(&key(KeyCode::Char('z')), &mut d, &mut c);
        down(&mut s, &mut d, &mut c, 1);
        s.handle_input(&key(KeyCode::Enter), &mut d, &mut c);
        assert!(d.removing_key());
        let flat = render(&mut s, &d);
        assert!(flat.contains(KEY_LINE_REMOVED), "{flat}");
        assert!(flat.contains(UNDO_REMOVE_KEY_LABEL), "{flat}");
        assert!(!flat.contains('•'), "the field was cleared: {flat}");
        assert!(
            flat.contains(crate::logic::preferences::KEY_PLACEHOLDER_REMOVING),
            "the empty field matches the removal: {flat}"
        );
        s.handle_input(&key(KeyCode::Char(' ')), &mut d, &mut c);
        assert!(!d.removing_key());
        assert!(!d.dirty());
        let flat = render(&mut s, &d);
        assert!(!flat.contains(KEY_LINE_REMOVED), "{flat}");
        assert!(flat.contains(REMOVE_KEY_LABEL), "{flat}");
    }

    #[test]
    fn the_checkbox_toggles_the_card_switch() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut c = RetrievalDraft::load_for(Some(&workspace(&dir)));
        let mut d = draft(Provider::Anthropic);
        let mut s = LlmSection::new(&d);
        let flat = render_with(&mut s, &d, &c);
        assert!(
            flat.contains(&format!("{WRITE_CARDS_LABEL}  [x]")),
            "{flat}"
        );
        // Provider, model, key, Remove key, then the cards row. Up wraps.
        s.handle_input(&key(KeyCode::Up), &mut d, &mut c);
        s.handle_input(&key(KeyCode::Char(' ')), &mut d, &mut c);
        assert!(!c.write_cards());
        assert!(c.dirty());
        let flat = render_with(&mut s, &d, &c);
        assert!(
            flat.contains(&format!("{WRITE_CARDS_LABEL}  [ ]")),
            "{flat}"
        );
        s.handle_input(&key(KeyCode::Enter), &mut d, &mut c);
        assert!(c.write_cards());
        assert!(!c.dirty());
    }

    #[test]
    fn a_broken_retrieval_file_disables_the_checkbox() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join(".kimun").join("retrieval.toml");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "write_cards = 3\n").unwrap();
        let mut c = RetrievalDraft::load_for(Some(&workspace(&dir)));
        let mut d = draft(Provider::Anthropic);
        let mut s = LlmSection::new(&d);
        s.handle_input(&key(KeyCode::Up), &mut d, &mut c);
        assert_eq!(
            s.handle_input(&key(KeyCode::Enter), &mut d, &mut c),
            EventState::Consumed,
            "Enter on the disabled row does not save and close"
        );
        assert!(c.write_cards(), "a disabled switch takes no toggle");
        assert!(!c.dirty());
        let flat = render_with(&mut s, &d, &c);
        assert!(flat.contains("retrieval.toml"), "the reason shows: {flat}");
    }

    #[test]
    fn no_workspace_shows_why_the_checkbox_is_disabled() {
        let d = draft(Provider::Anthropic);
        let mut s = LlmSection::new(&d);
        let flat = render(&mut s, &d);
        assert!(
            flat.contains(crate::logic::preferences::WRITE_CARDS_NO_WORKSPACE),
            "{flat}"
        );
    }

    #[test]
    fn a_broken_file_shows_its_error_and_takes_no_keys() {
        let mut d = LlmDraft::from_loaded(Err(ConfigError::Invalid {
            path: "llm.toml".into(),
            message: "bad".into(),
        }));
        let mut c = no_cards();
        let mut s = LlmSection::new(&d);
        assert_eq!(
            s.handle_input(&key(KeyCode::Right), &mut d, &mut c),
            EventState::NotConsumed
        );
        let flat = render(&mut s, &d);
        assert!(flat.contains("llm.toml"), "{flat}");
        // The hint wraps in 80 columns; the words are there either way.
        assert!(flat.contains("delete it and run `kimun llm"), "{flat}");
        assert!(flat.contains("may hold your key"), "{flat}");
    }

    #[test]
    fn a_broken_file_still_shows_the_card_switch() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut d = LlmDraft::from_loaded(Err(ConfigError::Invalid {
            path: "llm.toml".into(),
            message: "bad".into(),
        }));
        let mut c = RetrievalDraft::load_for(Some(&workspace(&dir)));
        let mut s = LlmSection::new(&d);
        let flat = render_with(&mut s, &d, &c);
        assert!(flat.contains("llm.toml"), "{flat}");
        assert!(
            flat.contains(&format!("{WRITE_CARDS_LABEL}  [x]")),
            "{flat}"
        );
        // The card row is the only row, so the selection lands on it.
        assert_eq!(
            s.handle_input(&key(KeyCode::Char(' ')), &mut d, &mut c),
            EventState::Consumed
        );
        assert!(!c.write_cards());
        assert!(c.dirty());
        assert!(!d.dirty(), "the broken file is never written");
        assert_eq!(
            s.handle_paste("text", &mut d),
            EventState::NotConsumed,
            "the card row takes no paste"
        );
    }

    #[test]
    fn enter_and_esc_bubble_up_from_the_fields() {
        let mut d = draft(Provider::Anthropic);
        let mut c = no_cards();
        let mut s = LlmSection::new(&d);
        // The model field, then the key field.
        for _ in 0..2 {
            down(&mut s, &mut d, &mut c, 1);
            assert_eq!(
                s.handle_input(&key(KeyCode::Enter), &mut d, &mut c),
                EventState::NotConsumed
            );
            assert_eq!(
                s.handle_input(&key(KeyCode::Esc), &mut d, &mut c),
                EventState::NotConsumed
            );
        }
    }
}
