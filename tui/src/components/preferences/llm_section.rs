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
use crate::logic::preferences::{BASE_URL_HINT, LlmDraft};
use crate::settings::themes::Theme;

use super::{ClickMap, text_rect};

const ROW_PROVIDER: usize = 0;
const ROW_MODEL: usize = 1;
const ROW_BASE_URL: usize = 2;

/// Preferences section for the AI provider Ask uses without a server: the
/// fields of `llm.toml` ([`LlmDraft`]). Provider is a `◀ ▶` choice, model
/// and base URL are fields; the base URL row is there for `openai` only. The
/// key is never shown or edited: a line says where it comes from and names
/// `kimun llm key`. Every edit commits to the draft, which the screen saves
/// with the settings.
pub struct LlmSection {
    selected_row: usize,
    model_input: SingleLineInput,
    base_url_input: SingleLineInput,
    clicks: ClickMap,
}

impl LlmSection {
    /// The fields, prefilled with the draft's values.
    pub fn new(draft: &LlmDraft) -> Self {
        Self {
            selected_row: ROW_PROVIDER,
            model_input: SingleLineInput::with_value(draft.model.clone()),
            base_url_input: SingleLineInput::with_value(draft.base_url.clone()),
            clicks: ClickMap::default(),
        }
    }

    fn row_count(draft: &LlmDraft) -> usize {
        if draft.shows_base_url() { 3 } else { 2 }
    }

    /// Resolve a click: a row selects it, `◀`/`▶` change the provider.
    pub fn handle_mouse(&mut self, m: &MouseEvent) -> Option<KeyEvent> {
        self.clicks
            .resolve(m, Some(self.selected_row), None)
            .into_key(|row| self.selected_row = row)
    }

    pub fn handle_input(&mut self, event: &InputEvent, draft: &mut LlmDraft) -> EventState {
        let InputEvent::Key(key) = event else {
            return EventState::NotConsumed;
        };
        if draft.load_error.is_some() {
            return EventState::NotConsumed;
        }
        let rows = Self::row_count(draft);
        // A provider change can hide the base URL row under the selection.
        self.selected_row = self.selected_row.min(rows - 1);
        match key.code {
            KeyCode::Up => {
                self.selected_row = (self.selected_row + rows - 1) % rows;
                return EventState::Consumed;
            }
            KeyCode::Down => {
                self.selected_row = (self.selected_row + 1) % rows;
                return EventState::Consumed;
            }
            _ => {}
        }
        if self.selected_row == ROW_PROVIDER {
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
        let input = if self.selected_row == ROW_MODEL {
            &mut self.model_input
        } else {
            &mut self.base_url_input
        };
        match input.handle_key(key) {
            InputOutcome::Changed => {
                if self.selected_row == ROW_MODEL {
                    draft.set_model(input.value());
                } else {
                    draft.set_base_url(input.value());
                }
                EventState::Consumed
            }
            InputOutcome::Consumed => EventState::Consumed,
            // Enter/Esc bubble up so the screen keeps its save/close flow.
            InputOutcome::Submit | InputOutcome::Cancel | InputOutcome::NotConsumed => {
                EventState::NotConsumed
            }
        }
    }

    pub fn render(
        &mut self,
        f: &mut Frame,
        rect: Rect,
        theme: &Theme,
        focused: bool,
        draft: &LlmDraft,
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

        if let Some(error) = &draft.load_error {
            let text = format!(
                "{error}\n\nFix the file by hand (it may hold your key), or delete it and run `kimun llm set`."
            );
            f.render_widget(
                Paragraph::new(text)
                    .style(theme.base_style())
                    .wrap(Wrap { trim: false }),
                inner,
            );
            return;
        }

        let shows_base_url = draft.shows_base_url();
        self.selected_row = self.selected_row.min(Self::row_count(draft) - 1);
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),                                  // 0 provider label
                Constraint::Length(1),                                  // 1 provider value
                Constraint::Length(1),                                  // 2 spacer
                Constraint::Length(1),                                  // 3 model label
                Constraint::Length(1),                                  // 4 model value
                Constraint::Length(1),                                  // 5 spacer
                Constraint::Length(if shows_base_url { 1 } else { 0 }), // 6 base URL label
                Constraint::Length(if shows_base_url { 1 } else { 0 }), // 7 base URL value
                Constraint::Length(if shows_base_url { 1 } else { 0 }), // 8 spacer
                Constraint::Length(1),                                  // 9 key line
                Constraint::Length(1),                                  // 10 hint
                Constraint::Min(0),
            ])
            .split(inner);

        let value_style = |row: usize| {
            if focused && self.selected_row == row {
                Style::default()
                    .fg(theme.accent.to_ratatui())
                    .bg(theme.bg.to_ratatui())
            } else {
                theme.base_style()
            }
        };

        // Provider.
        self.clicks.row(rows[0], ROW_PROVIDER);
        self.clicks.row(rows[1], ROW_PROVIDER);
        f.render_widget(
            Paragraph::new("Provider").style(theme.base_style()),
            rows[0],
        );
        let label = draft.provider.label();
        let right_col = format!("  ◀  {label}  ").width() as u16;
        self.clicks
            .control(text_rect(rows[1], 2, 1), ROW_PROVIDER, KeyCode::Left);
        self.clicks.control(
            text_rect(rows[1], right_col, 1),
            ROW_PROVIDER,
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
            Paragraph::new(line).style(value_style(ROW_PROVIDER)),
            rows[1],
        );

        // Model and base URL.
        let mut fields = vec![(3, 4, ROW_MODEL, "Model", "model name")];
        if shows_base_url {
            fields.push((
                6,
                7,
                ROW_BASE_URL,
                "Base URL (OpenAI-compatible server, optional)",
                BASE_URL_HINT,
            ));
        }
        for (label_row, value_row, row, label, placeholder) in fields {
            self.clicks.row(rows[label_row], row);
            self.clicks.row(rows[value_row], row);
            f.render_widget(
                Paragraph::new(label).style(theme.base_style()),
                rows[label_row],
            );
            let caret = focused && self.selected_row == row;
            let input = if row == ROW_MODEL {
                &mut self.model_input
            } else {
                &mut self.base_url_input
            };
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

        f.render_widget(
            Paragraph::new(draft.key_line()).style(theme.base_style()),
            rows[9],
        );
        f.render_widget(
            Paragraph::new("Ask uses this provider when it is set.").style(gray),
            rows[10],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::config::{ConfigError, LlmFields, LlmFileView};
    use crate::agent::llm::Provider;
    use ratatui::crossterm::event::{KeyEventKind, KeyEventState, KeyModifiers};

    fn key(code: KeyCode) -> InputEvent {
        InputEvent::Key(KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        })
    }

    fn draft(provider: Provider) -> LlmDraft {
        LlmDraft::from_loaded(Ok(Some(LlmFileView {
            fields: LlmFields {
                provider,
                model: "m".into(),
                base_url: None,
            },
            has_file_key: true,
        })))
    }

    fn render(section: &mut LlmSection, d: &LlmDraft) -> String {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let mut terminal = Terminal::new(TestBackend::new(80, 16)).unwrap();
        let theme = Theme::gruvbox_dark();
        terminal
            .draw(|f| section.render(f, f.area(), &theme, true, d))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    #[test]
    fn right_changes_the_provider_and_typing_edits_the_model() {
        let mut d = draft(Provider::Anthropic);
        let mut s = LlmSection::new(&d);
        s.handle_input(&key(KeyCode::Right), &mut d);
        assert_eq!(d.provider, Provider::OpenAi);
        s.handle_input(&key(KeyCode::Down), &mut d);
        s.handle_input(&key(KeyCode::Char('x')), &mut d);
        assert_eq!(d.model, "mx");
        assert!(d.dirty());
    }

    #[test]
    fn the_base_url_row_is_there_for_openai_only() {
        let mut d = draft(Provider::OpenAi);
        let mut s = LlmSection::new(&d);
        assert!(render(&mut s, &d).contains("Base URL"));
        s.handle_input(&key(KeyCode::Down), &mut d);
        s.handle_input(&key(KeyCode::Down), &mut d);
        s.handle_input(&key(KeyCode::Char('h')), &mut d);
        assert_eq!(d.base_url, "h", "the third row is the base URL");
        d.set_provider(Provider::Mistral);
        assert!(!render(&mut s, &d).contains("Base URL"));
        // Down wraps over two rows now: model, then provider.
        s.handle_input(&key(KeyCode::Down), &mut d);
        s.handle_input(&key(KeyCode::Right), &mut d);
        assert_eq!(d.provider, Provider::OpenRouter);
    }

    #[test]
    fn renders_the_key_source_and_the_command_never_a_key() {
        let d = draft(Provider::Anthropic);
        let mut s = LlmSection::new(&d);
        let flat = render(&mut s, &d);
        assert!(flat.contains("Anthropic"), "{flat}");
        assert!(flat.contains("key: from"), "{flat}");
        assert!(flat.contains("kimun llm key"), "{flat}");
    }

    #[test]
    fn a_broken_file_shows_its_error_and_takes_no_keys() {
        let mut d = LlmDraft::from_loaded(Err(ConfigError::Invalid {
            path: "llm.toml".into(),
            message: "bad".into(),
        }));
        let mut s = LlmSection::new(&d);
        assert_eq!(
            s.handle_input(&key(KeyCode::Right), &mut d),
            EventState::NotConsumed
        );
        let flat = render(&mut s, &d);
        assert!(flat.contains("llm.toml"), "{flat}");
        // The hint wraps in 80 columns; the words are there either way.
        assert!(flat.contains("delete it and run `kimun llm"), "{flat}");
        assert!(flat.contains("may hold your key"), "{flat}");
    }

    #[test]
    fn enter_and_esc_bubble_up_from_the_fields() {
        let mut d = draft(Provider::Anthropic);
        let mut s = LlmSection::new(&d);
        s.handle_input(&key(KeyCode::Down), &mut d);
        assert_eq!(
            s.handle_input(&key(KeyCode::Enter), &mut d),
            EventState::NotConsumed
        );
        assert_eq!(
            s.handle_input(&key(KeyCode::Esc), &mut d),
            EventState::NotConsumed
        );
    }
}
