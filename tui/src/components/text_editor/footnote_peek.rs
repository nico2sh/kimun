//! The terminal **footnote peek**: a bordered, read-only box at a footnote
//! marker that shows its definition (see `CONTEXT.md`, **Footnote peek**).
//!
//! The peek holds no keyboard claim. The editor component closes it on any
//! key but Esc, Page Up and Page Down, and the screen executor turns the
//! follow shortcut into the jump. The body is a read-only logic [`Editor`]
//! drawn through the same frame path as the note, so it keeps the inline
//! styling.

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use crate::components::autocomplete::popup::{anchored_rect, draw_box, render_overflow_marker};
use crate::components::clickable;
use crate::logic::editor::Editor;
use crate::logic::editor::claim::FollowTarget;
use crate::logic::editor::footnote::peek::{PeekHit, PeekOrigin, PeekRules};
use crate::logic::editor::footnote::{
    GO_TO_DEFINITION, PEEK_MAX_ROWS, PeekContent, missing_message,
};
use crate::logic::editor::markdown::raw_display_width;
use crate::logic::editor::markdown::runs::Role;
use crate::settings::themes::Theme;

use super::view::{PainterState, paint_frame};

const BORDERS: u16 = 2;

/// The open peek and what it drew last frame.
pub(crate) struct FootnotePeek {
    /// The content and the origin: the marker start, the revision and the
    /// caret when the peek opened (see `footnote::peek`).
    rules: PeekRules,
    /// The definition text as a read-only editor. `None` for a broken marker.
    body: Option<Editor>,
    body_painter: PainterState,
    /// The whole box, border included, as drawn last frame.
    rect: Rect,
    /// The body rows, as drawn last frame.
    body_rect: Rect,
    /// The "Go to definition" row, as drawn last frame.
    action_rect: Option<Rect>,
}

impl FootnotePeek {
    /// The peek on `content`, from an editor: `origin` is a
    /// `PeekOrigin::Editor`.
    pub(crate) fn new(content: PeekContent, origin: PeekOrigin) -> Self {
        let body = match &content {
            PeekContent::Definition { text, .. } => {
                let mut editor = Editor::new(false);
                editor.set_text(text.clone());
                // Read-only: the caret row draws styled like every other row.
                editor.session_mut().display.set_reveal_caret_row(false);
                Some(editor)
            }
            PeekContent::Missing { .. } => None,
        };
        Self {
            rules: PeekRules::new(content, origin),
            body,
            body_painter: PainterState::default(),
            rect: Rect::default(),
            body_rect: Rect::default(),
            action_rect: None,
        }
    }

    pub(crate) fn rules(&self) -> &PeekRules {
        &self.rules
    }

    pub(crate) fn content(&self) -> &PeekContent {
        self.rules.content()
    }

    /// Where the marker starts in the note, `(row, col)`. The terminal
    /// opens only editor peeks.
    pub(crate) fn marker(&self) -> (usize, usize) {
        match self.rules.origin() {
            PeekOrigin::Editor { marker, .. } => *marker,
            PeekOrigin::Facet { .. } => (0, 0),
        }
    }

    /// The box as drawn last frame; empty before the first draw.
    pub(crate) fn rect(&self) -> Rect {
        self.rect
    }

    /// Scroll the body by its height, down or up. Whether it moved.
    pub(crate) fn page(&mut self, down: bool) -> bool {
        let rows = self.body_rect.height.max(1) as isize;
        let Some(body) = self.body.as_mut() else {
            return false;
        };
        body.session_mut()
            .display
            .scroll_by(if down { rows } else { -rows })
    }

    /// Scroll the body by `rows`, as a wheel step does. Whether it moved.
    pub(crate) fn scroll(&mut self, rows: isize) -> bool {
        let Some(body) = self.body.as_mut() else {
            return false;
        };
        body.session_mut().display.scroll_by(rows)
    }

    /// What a left press at screen cell (`col`, `row`) hits.
    pub(crate) fn press_at(&self, col: u16, row: u16) -> PeekHit {
        let pos = Position::new(col, row);
        if !self.rect.contains(pos) {
            return PeekHit::Outside;
        }
        if self.action_rect.is_some_and(|r| r.contains(pos)) {
            return PeekHit::GoToDefinition;
        }
        if self.body_rect.contains(pos)
            && let Some(body) = self.body.as_ref()
            && let Some(target) =
                body.follow_target_at_screen(row - self.body_rect.y, col - self.body_rect.x)
            && matches!(target, FollowTarget::Link { .. } | FollowTarget::Label(_))
        {
            return PeekHit::Link(target);
        }
        PeekHit::Body
    }

    /// Forget what was drawn: the peek is not on screen this frame.
    pub(crate) fn hide(&mut self) {
        self.rect = Rect::default();
        self.body_rect = Rect::default();
        self.action_rect = None;
    }

    /// Draw the peek at `anchor` (the marker's screen cell), inside
    /// `screen`: below the anchor, or above it near the bottom edge,
    /// clamped to the right edge.
    pub(crate) fn render(
        &mut self,
        f: &mut Frame,
        anchor: (u16, u16),
        screen: Rect,
        theme: &Theme,
    ) {
        if screen.width < BORDERS + 1 || screen.height < BORDERS + 1 {
            self.hide();
            return;
        }
        // The size rule is the logic layer's (`PeekRules::size`).
        let size = self.rules.size(screen.width, screen.height);
        let heading = self.rules.content().heading();
        let missing = match self.rules.content() {
            PeekContent::Definition { .. } => None,
            PeekContent::Missing { label, .. } => Some(missing_message(label)),
        };
        let inner_width = size.cols - BORDERS;
        let max_inner_rows = PEEK_MAX_ROWS.min(screen.height - BORDERS);
        let heading_rows = u16::from(size.heading);

        // The body's rows: laid out at the inner width, at most the cap of
        // the size rule, and no more than the definition needs.
        let body_rows = match self.body.as_mut() {
            Some(body) => {
                let cap = size.body_rows;
                body.prepare_frame(inner_width, cap);
                let lines = body.session().display.scroll_extent().lines;
                (lines.min(cap as usize) as u16).max(1)
            }
            None => 1,
        };
        let action_rows = u16::from(size.action);
        let inner_height = (heading_rows + body_rows + action_rows).min(max_inner_rows);
        let width = inner_width + BORDERS;
        let height = inner_height + BORDERS;

        let area = anchored_rect(anchor, width, height, screen);
        let inner = draw_box(f, area, theme, None);
        self.rect = area;
        if heading_rows > 0 {
            // Muted, like a sigil: the label is a fact about the marker, not
            // part of the definition.
            let style = super::markdown_style::role_style(Role::Sigil, theme);
            f.render_widget(
                Paragraph::new(Line::styled(heading, style)),
                Rect { height: 1, ..inner },
            );
        }
        let inner = Rect {
            y: inner.y + heading_rows,
            height: inner.height.saturating_sub(heading_rows),
            ..inner
        };

        match (self.body.as_mut(), missing) {
            (Some(body), _) => {
                let body_rect = Rect {
                    height: inner.height.saturating_sub(action_rows),
                    ..inner
                };
                let frame = body.session().display.frame(body_rect.width, false);
                paint_frame(f, body_rect, theme, frame, None, &mut self.body_painter);
                self.body_rect = body_rect;
                // The rows the body holds past what it shows, marked on the
                // border so the user knows Page Up and Page Down have work.
                let extent = body.session().display.scroll_extent();
                let shown = body_rect.height as usize;
                let below = extent.lines.saturating_sub(extent.top + shown);
                if extent.top > 0 {
                    render_overflow_marker(f, area, '▲', true, theme, extent.top);
                }
                if below > 0 {
                    render_overflow_marker(f, area, '▼', false, theme, below);
                }
                let action = Rect {
                    y: body_rect.y + body_rect.height,
                    height: 1,
                    width: raw_display_width(GO_TO_DEFINITION).min(inner.width as usize) as u16,
                    ..inner
                };
                f.render_widget(
                    Paragraph::new(Line::styled(GO_TO_DEFINITION, theme.action())),
                    action,
                );
                clickable::register(action);
                self.action_rect = Some(action);
            }
            (None, Some(message)) => {
                f.render_widget(Paragraph::new(Line::from(message)), inner);
                self.body_rect = Rect::default();
                self.action_rect = None;
            }
            (None, None) => self.hide(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::TextEditorComponent;
    use crate::components::Component;
    use crate::components::event_state::EventState;
    use crate::components::events::InputEvent;
    use crate::keys::KeyBindings;
    use crate::logic::editor::claim::FollowTarget;
    use crate::logic::message::{AppMessage, AppTx};
    use crate::settings::themes::Theme;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };

    fn editor(vim: bool) -> TextEditorComponent {
        let mut settings = crate::settings::AppSettings::default();
        if vim {
            settings.editor_backend = crate::settings::EditorBackendSetting::Vim;
        }
        TextEditorComponent::new(KeyBindings::empty(), &settings)
    }

    fn tx() -> AppTx {
        tokio::sync::mpsc::unbounded_channel().0
    }

    fn term(width: u16, height: u16) -> Terminal<TestBackend> {
        Terminal::new(TestBackend::new(width, height)).unwrap()
    }

    fn draw(editor: &mut TextEditorComponent, t: &mut Terminal<TestBackend>) {
        t.draw(|f| editor.render(f, f.area(), &Theme::default(), true))
            .unwrap();
    }

    fn row_text(t: &Terminal<TestBackend>, row: u16) -> String {
        let buf = t.backend().buffer();
        (0..buf.area.width)
            .map(|x| buf[(x, row)].symbol().to_string())
            .collect()
    }

    fn screen_text(t: &Terminal<TestBackend>) -> String {
        (0..t.backend().buffer().area.height)
            .map(|row| row_text(t, row))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Load `text`, put the cursor at `cursor`, draw once, and open the peek
    /// the way the follow executor does.
    fn open_at(
        editor: &mut TextEditorComponent,
        t: &mut Terminal<TestBackend>,
        text: &str,
        cursor: (usize, usize),
    ) {
        editor.set_text(text.to_string());
        assert!(editor.ta().jump_to(cursor.0, cursor.1));
        draw(editor, t);
        let Some(FollowTarget::FootnoteMarker {
            label, row, col, ..
        }) = editor.follow_target_at_cursor()
        else {
            panic!("the cursor is on no marker");
        };
        let content = editor.footnote_peek_content(&label).unwrap();
        editor.open_footnote_peek(content, (row, col));
        draw(editor, t);
        assert!(editor.footnote_peek_open());
    }

    fn key(editor: &mut TextEditorComponent, code: KeyCode) -> EventState {
        editor.handle_input(
            &InputEvent::Key(KeyEvent::new(code, KeyModifiers::NONE)),
            &tx(),
        )
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> InputEvent {
        InputEvent::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn peek_rect(editor: &TextEditorComponent) -> ratatui::layout::Rect {
        editor.footnote_peek.as_ref().unwrap().rect()
    }

    #[test]
    fn follow_on_a_marker_opens_the_peek_below_it() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(&mut e, &mut t, "a [^woz] b\n\n[^woz]: def text", (0, 3));
        let rect = peek_rect(&e);
        assert!(rect.width <= 60, "{rect:?}");
        assert_eq!(rect.y, 1, "the peek sits below the marker row");
        assert!(row_text(&t, rect.y + 2).contains("def text"));
        assert!(screen_text(&t).contains("Go to definition"));
    }

    #[test]
    fn the_peek_shows_the_heading_above_the_definition() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(&mut e, &mut t, "a [^woz] b\n\n[^woz]: def text", (0, 3));
        let rect = peek_rect(&e);
        let heading = row_text(&t, rect.y + 1);
        assert!(heading.contains("¹ woz"), "{heading}");
        assert!(row_text(&t, rect.y + 2).contains("def text"));
        // The broken marker's peek has the same first line.
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(&mut e, &mut t, "a [^x] b", (0, 3));
        let rect = peek_rect(&e);
        assert!(row_text(&t, rect.y + 1).contains("¹ x"));
        assert!(row_text(&t, rect.y + 2).contains("No definition for `[^x]`"));
    }

    #[test]
    fn the_peek_is_never_wider_than_sixty_columns() {
        let mut e = editor(false);
        let mut t = term(120, 20);
        let long = "word ".repeat(40);
        open_at(&mut e, &mut t, &format!("a [^w] b\n\n[^w]: {long}"), (0, 3));
        assert_eq!(peek_rect(&e).width, 60);
    }

    #[test]
    fn the_peek_opens_above_the_marker_near_the_bottom_edge() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        let mut text: String = (0..18).map(|i| format!("line {i}\n")).collect();
        text.push_str("a [^w] b\n\n[^w]: one\n    two\n    three");
        open_at(&mut e, &mut t, &text, (18, 3));
        let rect = peek_rect(&e);
        assert!(rect.y + rect.height <= 18, "above the marker row: {rect:?}");
    }

    fn long_definition() -> String {
        let more: String = (0..30).map(|i| format!("\n    more {i}")).collect();
        format!("a [^w] b\n\n[^w]: first{more}")
    }

    #[test]
    fn a_wheel_over_the_peek_scrolls_the_definition() {
        // D5: the wheel over the peek scrolls it, and keeps it open.
        let mut e = editor(false);
        let mut t = term(80, 30);
        open_at(&mut e, &mut t, &long_definition(), (0, 3));
        let rect = peek_rect(&e);
        let first = row_text(&t, rect.y + 2);
        assert!(first.contains("first"));
        let state = e.handle_input(
            &mouse(MouseEventKind::ScrollDown, rect.x + 2, rect.y + 3),
            &tx(),
        );
        assert_eq!(state, EventState::Consumed);
        draw(&mut e, &mut t);
        assert!(e.footnote_peek_open());
        assert_ne!(
            row_text(&t, rect.y + 2),
            first,
            "the first shown row changed"
        );
        e.handle_input(
            &mouse(MouseEventKind::ScrollUp, rect.x + 2, rect.y + 3),
            &tx(),
        );
        draw(&mut e, &mut t);
        assert_eq!(row_text(&t, rect.y + 2), first);
        assert_eq!(e.cursor_pos(), (0, 3), "the editor cursor never moved");
    }

    #[test]
    fn a_long_definition_scrolls_with_page_down_and_page_up() {
        let mut e = editor(false);
        let mut t = term(80, 30);
        open_at(&mut e, &mut t, &long_definition(), (0, 3));
        let rect = peek_rect(&e);
        assert_eq!(rect.height, 12, "10 inner rows: {rect:?}");
        // The heading, then 8 rows of the definition, then the action row.
        let heading = row_text(&t, rect.y + 1);
        let first = row_text(&t, rect.y + 2);
        assert!(first.contains("first"));
        assert!(row_text(&t, rect.y + 9).contains("more 6"));
        assert!(row_text(&t, rect.y + 10).contains("Go to definition"));

        assert_eq!(key(&mut e, KeyCode::PageDown), EventState::Consumed);
        draw(&mut e, &mut t);
        assert!(e.footnote_peek_open());
        assert!(!row_text(&t, rect.y + 2).contains("first"));
        assert_eq!(row_text(&t, rect.y + 1), heading, "the heading stays");

        assert_eq!(key(&mut e, KeyCode::PageUp), EventState::Consumed);
        draw(&mut e, &mut t);
        assert_eq!(row_text(&t, rect.y + 2), first);
        assert_eq!(e.cursor_pos(), (0, 3), "the editor cursor never moved");
    }

    #[test]
    fn the_border_shows_how_many_rows_are_hidden() {
        let mut e = editor(false);
        let mut t = term(80, 30);
        open_at(&mut e, &mut t, &long_definition(), (0, 3));
        let rect = peek_rect(&e);
        let bottom = row_text(&t, rect.y + rect.height - 1);
        assert!(bottom.contains("▼ 23 more"), "{bottom}");
        assert!(!row_text(&t, rect.y).contains("more"));

        key(&mut e, KeyCode::PageDown);
        draw(&mut e, &mut t);
        assert!(row_text(&t, rect.y).contains("▲ 8 more"));
    }

    #[test]
    fn esc_closes_the_peek_and_nothing_else() {
        let mut e = editor(true);
        let mut t = term(80, 20);
        e.set_text("a [^woz] b\n\n[^woz]: def".to_string());
        assert!(e.ta().jump_to(0, 3));
        key(&mut e, KeyCode::Char('i'));
        assert_eq!(e.backend.modal_is_insert(), Some(true));
        // A frame first, as the app draws one before any key.
        draw(&mut e, &mut t);
        let content = e.footnote_peek_content("woz").unwrap();
        e.open_footnote_peek(content, (0, 2));
        draw(&mut e, &mut t);

        assert_eq!(key(&mut e, KeyCode::Esc), EventState::Consumed);
        assert!(!e.footnote_peek_open());
        assert_eq!(e.backend.modal_is_insert(), Some(true), "still Insert");
        assert_eq!(e.get_text(), "a [^woz] b\n\n[^woz]: def");
    }

    #[test]
    fn a_typed_key_closes_the_peek_and_types() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(&mut e, &mut t, "a [^woz] b\n\n[^woz]: def", (0, 3));
        key(&mut e, KeyCode::Char('z'));
        assert!(!e.footnote_peek_open());
        assert_eq!(e.get_text(), "a [z^woz] b\n\n[^woz]: def");
    }

    #[test]
    fn a_cursor_move_closes_the_peek() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(&mut e, &mut t, "a [^woz] b\n\n[^woz]: def", (0, 3));
        assert!(e.ta().jump_to(0, 0));
        draw(&mut e, &mut t);
        assert!(!e.footnote_peek_open());
    }

    #[test]
    fn a_click_on_go_to_definition_jumps() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(&mut e, &mut t, "a [^woz] b\n\n[^woz]: def", (0, 3));
        let rect = peek_rect(&e);
        let row = rect.y + rect.height - 2;
        assert!(row_text(&t, row).contains("Go to definition"));
        let state = e.handle_input(
            &mouse(MouseEventKind::Down(MouseButton::Left), rect.x + 2, row),
            &tx(),
        );
        assert_eq!(state, EventState::Consumed);
        assert!(!e.footnote_peek_open());
        assert_eq!(e.cursor_pos(), (2, 8));
    }

    #[test]
    fn a_click_on_a_link_in_the_peek_follows_it() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(
            &mut e,
            &mut t,
            "a [^w] b\n\n[^w]: see [x](https://e.org)",
            (0, 3),
        );
        let rect = peek_rect(&e);
        // Under the heading row.
        let body_row = rect.y + 2;
        let col = row_text(&t, body_row)
            .chars()
            .enumerate()
            .skip(rect.x as usize + 1)
            .find(|(_, c)| *c == 'x')
            .map(|(i, _)| i as u16)
            .unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let state = e.handle_input(
            &mouse(MouseEventKind::Down(MouseButton::Left), col, body_row),
            &tx,
        );
        assert_eq!(state, EventState::Consumed);
        assert!(!e.footnote_peek_open());
        let followed = crate::test_support::drain(&mut rx).into_iter().any(
            |m| matches!(m, AppMessage::FollowLink { target, .. } if target == "https://e.org"),
        );
        assert!(followed);
    }

    #[test]
    fn a_broken_marker_peek_says_no_definition_and_has_no_go_row() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(&mut e, &mut t, "a [^x] b", (0, 3));
        let screen = screen_text(&t);
        assert!(screen.contains("No definition for `[^x]`"), "{screen}");
        assert!(!screen.contains("Go to definition"));
    }

    #[test]
    fn a_press_outside_and_a_wheel_scroll_close_the_peek() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(&mut e, &mut t, "a [^woz] b\n\n[^woz]: def", (0, 3));
        e.handle_input(
            &mouse(MouseEventKind::Down(MouseButton::Left), 70, 15),
            &tx(),
        );
        assert!(!e.footnote_peek_open());

        let content = e.footnote_peek_content("woz").unwrap();
        e.open_footnote_peek(content, (0, 2));
        e.handle_input(&mouse(MouseEventKind::ScrollDown, 70, 15), &tx());
        assert!(!e.footnote_peek_open());
    }

    #[test]
    fn a_press_inside_the_peek_body_is_consumed() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(&mut e, &mut t, "a [^woz] b\n\n[^woz]: def", (0, 3));
        let rect = peek_rect(&e);
        let state = e.handle_input(
            &mouse(
                MouseEventKind::Down(MouseButton::Left),
                rect.x + 1,
                rect.y + 1,
            ),
            &tx(),
        );
        assert_eq!(state, EventState::Consumed);
        assert!(e.footnote_peek_open());
        assert_eq!(e.cursor_pos(), (0, 3));
    }

    #[test]
    fn losing_focus_closes_the_peek() {
        let mut e = editor(false);
        let mut t = term(80, 20);
        open_at(&mut e, &mut t, "a [^woz] b\n\n[^woz]: def", (0, 3));
        e.close_autocomplete();
        assert!(!e.footnote_peek_open());
    }
}
