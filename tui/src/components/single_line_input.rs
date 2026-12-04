//! Reusable single-line text input: the logic [`LineField`] plus its terminal
//! drawing.
//!
//! Used by the dialogs (rename, move, quick-note), the sidebar / note-browser
//! search boxes, and the settings workspace name field. The editing — value,
//! cursor, keys — is the toolkit-free [`LineField`]; this wrapper adds the
//! crossterm key translation and the ratatui rendering ([`FieldView`]: the
//! horizontal scroll and caret placement). Callers add titles, hints,
//! validation visuals, and submit/cancel semantics on top. The editor's find
//! bar paints its logic-owned fields through [`FieldView`] directly.
//!
//! `handle_key` returns [`InputOutcome`] so callers can branch on Submit /
//! Cancel / textual mutation without re-matching the raw key.
//!
//! A masked input ([`SingleLineInput::masked`]) draws one `•` per character
//! instead of the value, for a secret such as an API key. Editing is the
//! same. Only the drawing changes, and the scroll and the caret follow the
//! `•` text.

use ratatui::Frame;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::widgets::Paragraph;

use crate::logic::editor::line_field::{FieldOutcome, LineField};

/// Outcome of [`SingleLineInput::handle_key`] — the logic field's outcome.
pub type InputOutcome = FieldOutcome;

/// The character a masked input draws for each character of its value.
pub const MASK_CHAR: char = '•';

/// The terminal drawing state of one line field: the horizontal scroll that
/// keeps the caret visible, and where the caret was last placed.
#[derive(Debug, Default)]
pub struct FieldView {
    /// Caret screen position (col, row), cached after the most recent
    /// `render` call. Used by overlays anchored on the caret (e.g. the
    /// hashtag autocomplete popup). `None` until the first render.
    last_caret_pos: Option<(u16, u16)>,
    /// Horizontal scroll offset in display columns, updated on render so the
    /// caret stays inside the visible window when the value overflows the
    /// rect. Kept across renders so the cursor can move within the window
    /// without the text shifting under it.
    scroll_x: u16,
}

impl FieldView {
    /// Caret screen position from the last `render` call, or `None` if the
    /// field has not been rendered yet (or was rendered unfocused).
    pub fn last_caret_pos(&self) -> Option<(u16, u16)> {
        self.last_caret_pos
    }

    /// Render `field`'s value at `rect` using `style`. Caller is responsible
    /// for any surrounding chrome. Place the terminal cursor when `focused`.
    /// `value_offset_x` is the display-column offset within `rect` where the
    /// value text starts.
    pub fn render(
        &mut self,
        f: &mut Frame,
        field: &LineField,
        rect: Rect,
        style: Style,
        value_offset_x: u16,
        focused: bool,
    ) {
        let inner = Rect {
            x: rect.x.saturating_add(value_offset_x),
            width: rect.width.saturating_sub(value_offset_x),
            ..rect
        };
        let total = field.display_width();
        let cursor_col = field.cursor_display_col();
        let scroll_x = self.scroll_into_view(total, cursor_col, inner.width);
        f.render_widget(
            Paragraph::new(field.value())
                .style(style)
                .scroll((0, scroll_x)),
            inner,
        );
        self.place_caret(f, cursor_col, inner, focused);
    }

    /// Like [`Self::render`], but draws one [`MASK_CHAR`] per character of
    /// the value, never the value itself. The `•` is one column wide, so the
    /// scroll and the caret count characters, not the value's own widths.
    pub fn render_masked(
        &mut self,
        f: &mut Frame,
        field: &LineField,
        rect: Rect,
        style: Style,
        value_offset_x: u16,
        focused: bool,
    ) {
        let inner = Rect {
            x: rect.x.saturating_add(value_offset_x),
            width: rect.width.saturating_sub(value_offset_x),
            ..rect
        };
        let total = field.value().chars().count();
        let cursor_col = field.cursor_char_offset();
        let scroll_x = self.scroll_into_view(total, cursor_col, inner.width);
        let mask: String = std::iter::repeat_n(MASK_CHAR, total).collect();
        f.render_widget(
            Paragraph::new(mask).style(style).scroll((0, scroll_x)),
            inner,
        );
        self.place_caret(f, cursor_col, inner, focused);
    }

    /// Like [`Self::render`], but with a pre-styled line (e.g. the query
    /// highlighter's output). The line must render the same text as the
    /// field's value, so caret math stays valid. The line fills the whole
    /// `rect`: a caller that draws a label first passes the narrower rect.
    pub fn render_line(
        &mut self,
        f: &mut Frame,
        field: &LineField,
        rect: Rect,
        line: ratatui::text::Line<'static>,
        base_style: Style,
        focused: bool,
    ) {
        let cursor_col = field.cursor_display_col();
        let scroll_x = self.scroll_into_view(field.display_width(), cursor_col, rect.width);
        f.render_widget(
            Paragraph::new(line).style(base_style).scroll((0, scroll_x)),
            rect,
        );
        self.place_caret(f, cursor_col, rect, focused);
    }

    /// Adjust the horizontal scroll so the caret, at display column
    /// `cursor_col` of a text `total` columns wide, falls inside a window of
    /// `width` display columns, and return the resulting offset. Scrolls only
    /// when the caret crosses a window edge, so cursor movement inside the
    /// window leaves the text in place.
    fn scroll_into_view(&mut self, total: usize, cursor_col: usize, width: u16) -> u16 {
        if width == 0 {
            self.scroll_x = 0;
            return 0;
        }
        // The caret can sit one column past the last char, so the maximum
        // useful offset keeps that extra cell — not just the last char —
        // inside the window. Also clamps stale offsets after the value shrank.
        let total = u16::try_from(total).unwrap_or(u16::MAX);
        let max_scroll = total.saturating_add(1).saturating_sub(width);
        self.scroll_x = self.scroll_x.min(max_scroll);
        let cursor_col = u16::try_from(cursor_col).unwrap_or(u16::MAX);
        if cursor_col < self.scroll_x {
            self.scroll_x = cursor_col;
        } else if cursor_col >= self.scroll_x.saturating_add(width) {
            self.scroll_x = cursor_col - (width - 1);
        }
        self.scroll_x
    }

    /// Shared caret placement for every render path. `cursor_col` is the
    /// caret's display column in the drawn text.
    fn place_caret(&mut self, f: &mut Frame, cursor_col: usize, inner: Rect, focused: bool) {
        self.last_caret_pos = None;
        if focused {
            let caret_x = inner
                .x
                .saturating_add((cursor_col as u16).saturating_sub(self.scroll_x))
                .min(inner.x + inner.width.saturating_sub(1));
            f.set_cursor_position(Position {
                x: caret_x,
                y: inner.y,
            });
            self.last_caret_pos = Some((caret_x, inner.y));
        }
    }
}

#[derive(Default)]
pub struct SingleLineInput {
    field: LineField,
    view: FieldView,
    /// Draw one [`MASK_CHAR`] per character instead of the value.
    masked: bool,
}

impl SingleLineInput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_value(value: impl Into<String>) -> Self {
        Self {
            field: LineField::with_value(value),
            ..Self::default()
        }
    }

    /// An empty input that draws one [`MASK_CHAR`] per character, for a
    /// secret. No render path draws its value: [`Self::render`] and
    /// [`Self::render_line`] both draw the mask, and `render_line` ignores
    /// the styled line it is given.
    pub fn masked() -> Self {
        Self {
            masked: true,
            ..Self::default()
        }
    }

    pub fn value(&self) -> &str {
        self.field.value()
    }

    pub fn is_empty(&self) -> bool {
        self.field.is_empty()
    }

    /// Current cursor position as a byte offset.
    pub fn cursor_byte(&self) -> usize {
        self.field.cursor_byte()
    }

    /// Caret screen position from the last `render` call, or `None` if
    /// the widget has not been rendered yet (or was rendered unfocused).
    pub fn last_caret_pos(&self) -> Option<(u16, u16)> {
        self.view.last_caret_pos()
    }

    /// Overwrite a byte `range` of the value with `new_text`, then place
    /// the cursor at byte offset `new_cursor_byte` in the updated value.
    /// Used by the hashtag autocomplete to apply an `AcceptAction`
    /// ([`LineField::replace_range_bytes`]).
    pub fn replace_range_bytes(
        &mut self,
        range: std::ops::Range<usize>,
        new_text: &str,
        new_cursor_byte: usize,
    ) {
        self.field
            .replace_range_bytes(range, new_text, new_cursor_byte);
    }

    /// Insert `text` at the cursor and move the cursor past it.
    pub fn insert_str(&mut self, text: &str) {
        self.field.insert_str(text);
    }

    /// Replace the value; cursor jumps to end.
    pub fn set_value(&mut self, value: impl Into<String>) {
        self.field.set_value(value);
    }

    pub fn clear(&mut self) {
        self.field.clear();
    }

    /// Take the current value, leaving the input empty — a submit path that
    /// consumes the text without a separate `clear()` call.
    pub fn take_text(&mut self) -> String {
        self.field.take_text()
    }

    /// Codepoint count to the left of the cursor. Test-only: callers must use
    /// [`cursor_display_col`](Self::cursor_display_col) for caret placement,
    /// since codepoint count differs from display width for CJK / emoji.
    #[cfg(test)]
    pub(crate) fn cursor_char_offset(&self) -> usize {
        self.field.cursor_char_offset()
    }

    /// Display column to the left of the cursor — accounts for wide (CJK,
    /// emoji) characters via `unicode-width`. Use this for caret placement.
    pub fn cursor_display_col(&self) -> usize {
        self.field.cursor_display_col()
    }

    /// Total display width of the value — accounts for wide characters.
    pub fn display_width(&self) -> usize {
        self.field.display_width()
    }

    /// Translate the crossterm key and apply it ([`LineField::handle_key`]).
    /// A key with no field meaning is [`InputOutcome::NotConsumed`].
    pub fn handle_key(&mut self, key: &KeyEvent) -> InputOutcome {
        match crate::keys::crossterm_input::field_key_input(key) {
            Some(input) => self.field.handle_key(input),
            None => InputOutcome::NotConsumed,
        }
    }

    /// Render the value text at `rect` using `style` ([`FieldView::render`]).
    /// A masked input draws its `•` text instead ([`FieldView::render_masked`]).
    pub fn render(
        &mut self,
        f: &mut Frame,
        rect: Rect,
        style: Style,
        value_offset_x: u16,
        focused: bool,
    ) {
        if self.masked {
            self.view
                .render_masked(f, &self.field, rect, style, value_offset_x, focused);
        } else {
            self.view
                .render(f, &self.field, rect, style, value_offset_x, focused);
        }
    }

    /// Render a pre-styled line ([`FieldView::render_line`]). A masked input
    /// ignores `line`, which holds the value, and draws its `•` text instead
    /// over the whole `rect`.
    pub fn render_line(
        &mut self,
        f: &mut Frame,
        rect: Rect,
        line: ratatui::text::Line<'static>,
        base_style: Style,
        focused: bool,
    ) {
        if self.masked {
            self.view
                .render_masked(f, &self.field, rect, base_style, 0, focused);
        } else {
            self.view
                .render_line(f, &self.field, rect, line, base_style, focused);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    fn k(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn new_is_empty_cursor_zero() {
        let i = SingleLineInput::new();
        assert!(i.is_empty());
        assert_eq!(i.cursor_char_offset(), 0);
    }

    #[test]
    fn with_value_places_cursor_at_end() {
        let i = SingleLineInput::with_value("hello");
        assert_eq!(i.value(), "hello");
        assert_eq!(i.cursor_char_offset(), 5);
    }

    #[test]
    fn typing_chars_appends_and_advances_cursor() {
        let mut i = SingleLineInput::new();
        assert_eq!(i.handle_key(&k(KeyCode::Char('a'))), InputOutcome::Changed);
        assert_eq!(i.handle_key(&k(KeyCode::Char('b'))), InputOutcome::Changed);
        assert_eq!(i.value(), "ab");
        assert_eq!(i.cursor_char_offset(), 2);
    }

    #[test]
    fn left_then_insert_inserts_mid_string() {
        let mut i = SingleLineInput::with_value("ac");
        i.handle_key(&k(KeyCode::Left));
        assert_eq!(i.cursor_char_offset(), 1);
        i.handle_key(&k(KeyCode::Char('b')));
        assert_eq!(i.value(), "abc");
        assert_eq!(i.cursor_char_offset(), 2);
    }

    #[test]
    fn backspace_at_start_is_noop() {
        let mut i = SingleLineInput::with_value("abc");
        i.handle_key(&k(KeyCode::Home));
        assert_eq!(i.handle_key(&k(KeyCode::Backspace)), InputOutcome::Consumed);
        assert_eq!(i.value(), "abc");
    }

    #[test]
    fn delete_at_end_is_noop() {
        let mut i = SingleLineInput::with_value("abc");
        assert_eq!(i.handle_key(&k(KeyCode::Delete)), InputOutcome::Consumed);
        assert_eq!(i.value(), "abc");
    }

    #[test]
    fn home_end_jump_cursor() {
        let mut i = SingleLineInput::with_value("abc");
        i.handle_key(&k(KeyCode::Home));
        assert_eq!(i.cursor_char_offset(), 0);
        i.handle_key(&k(KeyCode::End));
        assert_eq!(i.cursor_char_offset(), 3);
    }

    #[test]
    fn unicode_chars_count_by_codepoint_not_bytes() {
        let mut i = SingleLineInput::new();
        i.handle_key(&k(KeyCode::Char('あ')));
        i.handle_key(&k(KeyCode::Char('い')));
        assert_eq!(i.value(), "あい");
        assert_eq!(i.cursor_char_offset(), 2);
        i.handle_key(&k(KeyCode::Left));
        assert_eq!(i.cursor_char_offset(), 1);
        i.handle_key(&k(KeyCode::Backspace));
        assert_eq!(i.value(), "い");
    }

    #[test]
    fn enter_returns_submit_esc_returns_cancel() {
        let mut i = SingleLineInput::with_value("x");
        assert_eq!(i.handle_key(&k(KeyCode::Enter)), InputOutcome::Submit);
        assert_eq!(i.handle_key(&k(KeyCode::Esc)), InputOutcome::Cancel);
    }

    #[test]
    fn ctrl_char_is_not_consumed_as_text() {
        let mut i = SingleLineInput::new();
        let key = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        assert_eq!(i.handle_key(&key), InputOutcome::NotConsumed);
        assert!(i.is_empty());
    }

    #[test]
    fn alt_char_is_not_consumed_as_text() {
        let mut i = SingleLineInput::new();
        let key = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::ALT);
        assert_eq!(i.handle_key(&key), InputOutcome::NotConsumed);
        assert!(i.is_empty());
    }

    #[test]
    fn cjk_chars_count_two_display_cols_per_char() {
        let mut i = SingleLineInput::new();
        i.handle_key(&k(KeyCode::Char('あ')));
        i.handle_key(&k(KeyCode::Char('い')));
        // 2 codepoints, but each is 2 cells wide.
        assert_eq!(i.cursor_char_offset(), 2);
        assert_eq!(i.cursor_display_col(), 4);
        assert_eq!(i.display_width(), 4);
    }

    #[test]
    fn mixed_ascii_and_cjk_caret_column() {
        let mut i = SingleLineInput::with_value("ab猫");
        // Caret at end of "ab猫" → 1+1+2 display cols.
        assert_eq!(i.cursor_display_col(), 4);
        i.handle_key(&k(KeyCode::Left));
        // Caret moved before 猫 → 2 cells.
        assert_eq!(i.cursor_display_col(), 2);
    }

    #[test]
    fn shift_char_inserts() {
        let mut i = SingleLineInput::new();
        let key = KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT);
        assert_eq!(i.handle_key(&key), InputOutcome::Changed);
        assert_eq!(i.value(), "A");
    }

    #[test]
    fn set_value_resets_cursor_to_end() {
        let mut i = SingleLineInput::with_value("abc");
        i.handle_key(&k(KeyCode::Home));
        i.set_value("xyz!");
        assert_eq!(i.value(), "xyz!");
        assert_eq!(i.cursor_char_offset(), 4);
    }

    #[test]
    fn clear_resets_both() {
        let mut i = SingleLineInput::with_value("abc");
        i.clear();
        assert!(i.is_empty());
        assert_eq!(i.cursor_char_offset(), 0);
    }

    #[test]
    fn take_text_returns_value_and_empties_the_input() {
        let mut i = SingleLineInput::with_value("abc");
        assert_eq!(i.take_text(), "abc");
        assert!(i.is_empty());
        assert_eq!(i.cursor_char_offset(), 0);
    }

    mod rendering {
        use super::*;
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        fn draw(
            i: &mut SingleLineInput,
            width: u16,
        ) -> (Terminal<TestBackend>, Option<(u16, u16)>) {
            let mut terminal = Terminal::new(TestBackend::new(width, 1)).unwrap();
            terminal
                .draw(|f| {
                    i.render(f, Rect::new(0, 0, width, 1), Style::default(), 0, true);
                })
                .unwrap();
            let caret = i.last_caret_pos();
            (terminal, caret)
        }

        fn row(terminal: &Terminal<TestBackend>, width: u16) -> String {
            let buf = terminal.backend().buffer();
            (0..width).map(|x| buf[(x, 0)].symbol()).collect()
        }

        #[test]
        fn short_value_renders_from_start() {
            let mut i = SingleLineInput::with_value("abc");
            let (t, caret) = draw(&mut i, 10);
            assert_eq!(row(&t, 10), "abc       ");
            assert_eq!(caret, Some((3, 0)));
        }

        #[test]
        fn long_value_scrolls_to_keep_caret_visible() {
            // 15 chars in a 10-wide rect, cursor at end: scroll 6 cols so the
            // caret cell after the last char is the rightmost column.
            let mut i = SingleLineInput::with_value("abcdefghijklmno");
            let (t, caret) = draw(&mut i, 10);
            assert_eq!(row(&t, 10), "ghijklmno ");
            assert_eq!(caret, Some((9, 0)));
        }

        #[test]
        fn cursor_moves_inside_window_without_scrolling() {
            let mut i = SingleLineInput::with_value("abcdefghijklmno");
            draw(&mut i, 10); // establishes scroll = 6
            for _ in 0..3 {
                i.handle_key(&k(KeyCode::Left));
            }
            // Cursor col 12 still inside [6, 16) — window must not move.
            let (t, caret) = draw(&mut i, 10);
            assert_eq!(row(&t, 10), "ghijklmno ");
            assert_eq!(caret, Some((6, 0)));
        }

        #[test]
        fn cursor_past_left_edge_scrolls_back() {
            let mut i = SingleLineInput::with_value("abcdefghijklmno");
            draw(&mut i, 10); // scroll = 6
            i.handle_key(&k(KeyCode::Home));
            let (t, caret) = draw(&mut i, 10);
            assert_eq!(row(&t, 10), "abcdefghij");
            assert_eq!(caret, Some((0, 0)));
        }

        #[test]
        fn masked_draws_one_dot_per_char_never_the_value() {
            let mut i = SingleLineInput::masked();
            for c in "sk-あ1".chars() {
                i.handle_key(&k(KeyCode::Char(c)));
            }
            assert_eq!(i.value(), "sk-あ1", "editing is the same");
            let (t, caret) = draw(&mut i, 10);
            // The wide char is one `•`, so the caret sits after 5 columns.
            assert_eq!(row(&t, 10), "•••••     ");
            assert_eq!(caret, Some((5, 0)));
        }

        #[test]
        fn masked_ignores_a_styled_line_and_draws_dots() {
            let mut i = SingleLineInput::masked();
            i.insert_str("sk-1");
            let mut t = Terminal::new(TestBackend::new(10, 1)).unwrap();
            t.draw(|f| {
                let line = ratatui::text::Line::from("sk-1");
                i.render_line(f, Rect::new(0, 0, 10, 1), line, Style::default(), true);
            })
            .unwrap();
            assert_eq!(row(&t, 10), "••••      ");
        }

        #[test]
        fn masked_scrolls_and_moves_the_caret_on_the_dots() {
            let mut i = SingleLineInput::masked();
            i.insert_str("あいうえおかきくけこさしすせそ");
            let (t, caret) = draw(&mut i, 10);
            // 15 dots in 10 columns, caret at the end: scrolled by 6.
            assert_eq!(row(&t, 10), "••••••••• ");
            assert_eq!(caret, Some((9, 0)));
            i.handle_key(&k(KeyCode::Home));
            let (t, caret) = draw(&mut i, 10);
            assert_eq!(row(&t, 10), "••••••••••");
            assert_eq!(caret, Some((0, 0)));
            i.handle_key(&k(KeyCode::Right));
            let (_, caret) = draw(&mut i, 10);
            assert_eq!(caret, Some((1, 0)));
        }

        #[test]
        fn shrinking_value_clamps_scroll() {
            let mut i = SingleLineInput::with_value("abcdefghijklmno");
            draw(&mut i, 10); // scroll = 6
            i.set_value("abc");
            let (t, caret) = draw(&mut i, 10);
            assert_eq!(row(&t, 10), "abc       ");
            assert_eq!(caret, Some((3, 0)));
        }
    }
}
