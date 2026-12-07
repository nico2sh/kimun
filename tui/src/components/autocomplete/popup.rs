use ratatui::Frame;
use ratatui::crossterm::event::{KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem};
use unicode_width::UnicodeWidthStr;

use crate::logic::autocomplete::{AutocompleteState, PopupCommand};
use crate::settings::themes::Theme;

/// Map a mouse event onto a popup command, given where the rows were last
/// drawn: the wheel over them moves the highlight, a left click on a row
/// highlights and accepts it. `None` for anything outside the rows
/// (including a press) — the host's own mouse handling then closes the popup.
pub fn mouse_command(m: &MouseEvent, rows_rect: Rect) -> Option<PopupCommand> {
    if !rows_rect.contains(Position::new(m.column, m.row)) {
        return None;
    }
    Some(match m.kind {
        MouseEventKind::ScrollUp => PopupCommand::Up,
        MouseEventKind::ScrollDown => PopupCommand::Down,
        MouseEventKind::Down(MouseButton::Left) => {
            PopupCommand::ClickRow((m.row - rows_rect.y) as usize)
        }
        // Moves, drags and other buttons over the popup do nothing, but
        // must not fall through and dismiss it.
        _ => PopupCommand::Swallow,
    })
}

/// Map a key onto the popup's input model, through the shared table
/// ([`crate::logic::autocomplete::key_command`]). Everything it does not map is
/// `None` so the host can process it as normal typing — the host then
/// recomputes the trigger context, which may close or refresh the popup
/// naturally. System-modifier chords (Ctrl, Alt, Cmd/SUPER, Win/META) are never
/// the popup's: otherwise macOS Cmd+Tab / Cmd+Esc / Cmd+arrows would be
/// swallowed as Accept/Dismiss/Navigate. Shift keeps its plain key's meaning.
pub fn key_command(key: KeyEvent) -> Option<PopupCommand> {
    crate::logic::autocomplete::key_command(crate::keys::crossterm_input::key_input(&key)?, true)
}

/// Render the popup as a floating layer over `screen`. Picks an anchor
/// position adjacent to `state.anchor`, flipping above the cursor when
/// there is no room below. Width grows to fit the longest visible row,
/// capped at a reasonable maximum and the available screen width. Height
/// is bounded by `state.max_visible_rows`; the popup never grows past it,
/// even when the screen has more room available — keeping it visually
/// subordinate to the editor.
/// Returns where the visible rows were drawn (inside the border) — what a
/// click is hit-tested against — or an empty rect when the popup could not
/// draw.
pub fn render(frame: &mut Frame, state: &AutocompleteState, screen: Rect, theme: &Theme) -> Rect {
    if state.items.is_empty() {
        return Rect::default();
    }

    const MAX_WIDTH: u16 = 60;
    const BORDERS: u16 = 2;

    // Below the minimum drawable size the popup can't render a
    // border + a row of content, so just bail. ratatui can render
    // smaller, but the result is uninterpretable to the user.
    if screen.width < BORDERS + 1 || screen.height < BORDERS + 1 {
        return Rect::default();
    }

    let (start, end) = state.visible_window();
    let visible_rows = (end - start) as u16;
    if visible_rows == 0 {
        return Rect::default();
    }

    let content_width = visible_content_width(state, start, end);
    let desired_width = (content_width as u16)
        .saturating_add(BORDERS)
        .min(MAX_WIDTH);
    let popup_width = desired_width.min(screen.width);
    let popup_height = visible_rows.saturating_add(BORDERS).min(screen.height);

    let area = anchored_rect(state.anchor, popup_width, popup_height, screen);
    let title = format!(" {} ", visible_title(state));
    let inner = draw_box(frame, area, theme, Some(title));

    let inner_width = inner.width as usize;

    let items: Vec<ListItem> = (start..end)
        .map(|idx| build_row(state, idx, inner_width, theme))
        .collect();
    let list = List::new(items);
    frame.render_widget(list, inner);

    // Overflow indicators on the popup's top and bottom border. We render
    // them as a single-cell overlay on top of the existing border so the
    // popup stays exactly `max_visible_rows + 2` tall.
    if state.has_more_above() {
        render_overflow_marker(frame, area, '▲', true, theme, state.hidden_above());
    }
    if state.has_more_below() {
        render_overflow_marker(frame, area, '▼', false, theme, state.hidden_below());
    }
    inner
}

fn visible_title(state: &AutocompleteState) -> String {
    let sigil = match state.kind {
        crate::logic::autocomplete::TriggerKind::Wikilink => "[[".to_string(),
        crate::logic::autocomplete::TriggerKind::Hashtag => "#".to_string(),
        // `LinkFilter` fires for `<`, `>`, and `=`; render the operator the
        // user actually typed rather than a hardcoded one.
        crate::logic::autocomplete::TriggerKind::LinkFilter => state
            .opener
            .map(|c| c.to_string())
            .unwrap_or_else(|| ">".to_string()),
        crate::logic::autocomplete::TriggerKind::SavedSearch => "?".to_string(),
    };
    if state.query.is_empty() {
        sigil
    } else {
        format!("{}{}", sigil, state.query)
    }
}

fn visible_content_width(state: &AutocompleteState, start: usize, end: usize) -> usize {
    // Measure display cells (handles CJK, emoji) — `chars().count()`
    // is wrong for any text wider than ASCII.
    let mut widest = visible_title(state).width();
    for item in &state.items[start..end] {
        let primary = item.shown().width();
        let secondary = item
            .secondary
            .as_deref()
            .map(|s| s.width() + 2)
            .unwrap_or(0);
        widest = widest.max(primary + secondary);
    }
    widest
}

fn build_row<'a>(
    state: &'a AutocompleteState,
    idx: usize,
    inner_width: usize,
    theme: &Theme,
) -> ListItem<'a> {
    let item = &state.items[idx];
    let is_highlighted = idx == state.highlighted;

    let row_style = if is_highlighted {
        Style::default()
            .bg(theme.selection_bg.to_ratatui())
            .fg(theme.selection_fg.to_ratatui())
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme.fg.to_ratatui())
    };
    let secondary_style = Style::default()
        .fg(theme.gray.to_ratatui())
        .add_modifier(Modifier::DIM);

    let primary_len = item.shown().width();
    let secondary_text = item.secondary.as_deref().unwrap_or("");
    let secondary_len = secondary_text.width();
    let separator = if secondary_text.is_empty() { 0 } else { 1 };

    let total = primary_len + separator + secondary_len;
    let pad = inner_width.saturating_sub(total);

    let mut spans = vec![Span::styled(item.shown().to_string(), row_style)];
    if separator > 0 {
        spans.push(Span::styled(" ".repeat(pad + separator), row_style));
        spans.push(Span::styled(secondary_text.to_string(), secondary_style));
    } else if pad > 0 {
        spans.push(Span::styled(" ".repeat(pad), row_style));
    }
    ListItem::new(Line::from(spans))
}

/// Where a floating box of `width` x `height` goes for a cursor at `anchor`
/// (col, row) inside `screen`: below the anchor row, or above it when there
/// is no room below, clamped to the right edge. Shared by the autocomplete
/// popup and the footnote peek.
pub(crate) fn anchored_rect(anchor: (u16, u16), width: u16, height: u16, screen: Rect) -> Rect {
    let (anchor_col, anchor_row) = anchor;
    let screen_right = screen.x.saturating_add(screen.width);
    let x = if anchor_col.saturating_add(width) > screen_right {
        screen_right.saturating_sub(width)
    } else {
        anchor_col.max(screen.x)
    };

    // Prefer below the anchor; flip above when there is no room.
    let screen_bottom = screen.y.saturating_add(screen.height);
    let space_below = screen_bottom.saturating_sub(anchor_row.saturating_add(1));
    let y = if space_below >= height {
        anchor_row.saturating_add(1)
    } else if anchor_row >= height.saturating_add(screen.y) {
        anchor_row.saturating_sub(height)
    } else {
        // Last resort: clamp inside the screen, accepting that the box may
        // cover the anchor line. Better than rendering off-screen.
        screen_bottom.saturating_sub(height).max(screen.y)
    };
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// Clear `area`, drop the click targets under it, and draw the floating
/// box border with an optional title. Returns the inner area.
pub(crate) fn draw_box(
    frame: &mut Frame,
    area: Rect,
    theme: &Theme,
    title: Option<String>,
) -> Rect {
    frame.render_widget(Clear, area);
    crate::components::clickable::occlude(area);
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.focus_border.to_ratatui()))
        .style(theme.panel_style());
    if let Some(title) = title {
        block = block.title(title);
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);
    inner
}

/// A `▲ N more` / `▼ N more` label on the top or bottom border of `area`,
/// for a floating box that holds more rows than it shows.
pub(crate) fn render_overflow_marker(
    frame: &mut Frame,
    area: Rect,
    glyph: char,
    on_top: bool,
    theme: &Theme,
    hidden_count: usize,
) {
    if area.width < 3 {
        return;
    }
    let y = if on_top {
        area.y
    } else {
        area.y + area.height - 1
    };
    let label = format!(" {} {} more ", glyph, hidden_count);
    let label_chars: Vec<char> = label.chars().collect();
    let label_width = label_chars.len() as u16;
    let max_label = area.width.saturating_sub(2);
    let label_width = label_width.min(max_label);
    let x = area.x + area.width - 1 - label_width;
    let marker = ratatui::widgets::Paragraph::new(
        label_chars
            .into_iter()
            .take(label_width as usize)
            .collect::<String>(),
    )
    .style(
        Style::default()
            .fg(theme.fg_secondary.to_ratatui())
            .add_modifier(Modifier::DIM),
    );
    let marker_area = Rect {
        x,
        y,
        width: label_width,
        height: 1,
    };
    frame.render_widget(marker, marker_area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::autocomplete::{
        PopupAction, PopupOutcome, Suggestion, TriggerKind, apply_command,
    };
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    fn sample_state(n: usize) -> AutocompleteState {
        let mut st = AutocompleteState::new(TriggerKind::Hashtag, (0, 0));
        st.set_items(
            (0..n)
                .map(|i| Suggestion {
                    display: format!("tag{i}"),
                    secondary: Some(format!("{i}")),
                    label: None,
                })
                .collect(),
        );
        st
    }

    /// The pipeline a host runs: map the key, apply it.
    fn handle_key(st: &mut AutocompleteState, key: KeyEvent) -> PopupOutcome {
        match key_command(key) {
            Some(c) => apply_command(st, c),
            None => PopupOutcome::NotHandled,
        }
    }

    fn handle_mouse(st: &mut AutocompleteState, rows: Rect, m: &MouseEvent) -> PopupOutcome {
        match mouse_command(m, rows) {
            Some(c) => apply_command(st, c),
            None => PopupOutcome::NotHandled,
        }
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn down_navigates_and_is_consumed() {
        let mut st = sample_state(5);
        let out = handle_key(&mut st, key(KeyCode::Down));
        assert_eq!(out, PopupOutcome::Consumed(PopupAction::None));
        assert_eq!(st.highlighted, 1);
    }

    #[test]
    fn tab_accepts_when_list_nonempty() {
        let mut st = sample_state(5);
        let out = handle_key(&mut st, key(KeyCode::Tab));
        assert_eq!(out, PopupOutcome::Consumed(PopupAction::Accept));
    }

    #[test]
    fn enter_accepts_when_list_nonempty() {
        let mut st = sample_state(5);
        let out = handle_key(&mut st, key(KeyCode::Enter));
        assert_eq!(out, PopupOutcome::Consumed(PopupAction::Accept));
    }

    #[test]
    fn esc_dismisses() {
        let mut st = sample_state(5);
        let out = handle_key(&mut st, key(KeyCode::Esc));
        assert_eq!(out, PopupOutcome::Consumed(PopupAction::Dismiss));
    }

    #[test]
    fn tab_with_empty_list_falls_through() {
        let mut st = sample_state(0);
        let out = handle_key(&mut st, key(KeyCode::Tab));
        assert_eq!(out, PopupOutcome::NotHandled);
    }

    #[test]
    fn typing_letter_is_not_handled() {
        let mut st = sample_state(5);
        let out = handle_key(&mut st, key(KeyCode::Char('x')));
        assert_eq!(out, PopupOutcome::NotHandled);
    }

    #[test]
    fn ctrl_modifier_falls_through() {
        let mut st = sample_state(5);
        let key = KeyEvent::new(KeyCode::Down, KeyModifiers::CONTROL);
        assert_eq!(handle_key(&mut st, key), PopupOutcome::NotHandled);
    }

    #[test]
    fn page_down_jumps() {
        let mut st = sample_state(30);
        handle_key(&mut st, key(KeyCode::PageDown));
        assert_eq!(st.highlighted, 8);
    }

    #[test]
    fn end_jumps_to_last() {
        let mut st = sample_state(30);
        handle_key(&mut st, key(KeyCode::End));
        assert_eq!(st.highlighted, 29);
    }

    // ---- Mouse ----

    fn press(
        kind: ratatui::crossterm::event::MouseEventKind,
        col: u16,
        row: u16,
    ) -> ratatui::crossterm::event::MouseEvent {
        ratatui::crossterm::event::MouseEvent {
            kind,
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    /// Render for real and return the rows rect it reports.
    fn draw_mut(st: &AutocompleteState) -> Rect {
        let theme = Theme::gruvbox_dark();
        let mut terminal = Terminal::new(TestBackend::new(60, 30)).unwrap();
        let mut rows = Rect::default();
        terminal
            .draw(|f| rows = render(f, st, f.area(), &theme))
            .unwrap();
        rows
    }

    #[test]
    fn clicking_a_row_highlights_and_accepts_it() {
        use ratatui::crossterm::event::{MouseButton, MouseEventKind};
        let mut st = sample_state(5);
        let r = draw_mut(&st);
        assert!(!r.is_empty(), "rows rect recorded");
        let out = handle_mouse(
            &mut st,
            r,
            &press(MouseEventKind::Down(MouseButton::Left), r.x, r.y + 2),
        );
        assert_eq!(out, PopupOutcome::Consumed(PopupAction::Accept));
        assert_eq!(st.highlighted, 2);
    }

    #[test]
    fn wheel_moves_the_highlight_and_outside_is_not_handled() {
        use ratatui::crossterm::event::{MouseButton, MouseEventKind};
        let mut st = sample_state(5);
        let r = draw_mut(&st);
        handle_mouse(&mut st, r, &press(MouseEventKind::ScrollDown, r.x, r.y));
        assert_eq!(st.highlighted, 1);
        let outside = press(MouseEventKind::Down(MouseButton::Left), r.right() + 5, r.y);
        assert_eq!(handle_mouse(&mut st, r, &outside), PopupOutcome::NotHandled);
    }

    // ---- Rendering smoke tests ----

    fn draw(state: &AutocompleteState, area: Rect) -> Terminal<TestBackend> {
        let theme = Theme::gruvbox_dark();
        let backend = TestBackend::new(area.width.max(40), area.height.max(20));
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| {
                render(f, state, f.area(), &theme);
            })
            .unwrap();
        terminal
    }

    #[test]
    fn render_does_not_panic_with_few_items() {
        let mut st = sample_state(3);
        st.anchor = (5, 5);
        draw(&st, Rect::new(0, 0, 80, 24));
    }

    #[test]
    fn render_caps_height_at_max_visible_rows() {
        let mut st = sample_state(30);
        st.anchor = (5, 5);
        st.max_visible_rows = 8;
        draw(&st, Rect::new(0, 0, 80, 24));
        // The popup occupies max_visible_rows + 2 (borders); not asserting
        // a specific cell layout here, just that render completes — the
        // height bound is enforced in the render function and tested
        // logically through state::visible_window.
        assert_eq!(st.visible_window(), (0, 8));
    }

    #[test]
    fn render_flips_above_when_no_room_below() {
        let mut st = sample_state(5);
        // Anchor near the bottom of a 10-row screen — popup must flip.
        st.anchor = (0, 9);
        draw(&st, Rect::new(0, 0, 40, 10));
        // No assertion on cell content; this just exercises the flip path
        // without panicking.
    }

    // ---- visible_title sigil ----

    #[test]
    fn title_uses_link_filter_opener_char() {
        // LinkFilter fires for `<`, `>`, and `=`; the title must reflect the
        // operator the user actually typed, not a hardcoded `>`.
        for opener in ['<', '>', '='] {
            let mut st = AutocompleteState::new(TriggerKind::LinkFilter, (0, 0));
            st.opener = Some(opener);
            st.query = "work".to_string();
            assert_eq!(visible_title(&st), format!("{opener}work"));

            st.query.clear();
            assert_eq!(visible_title(&st), opener.to_string());
        }
    }

    #[test]
    fn title_falls_back_when_link_filter_opener_missing() {
        let mut st = AutocompleteState::new(TriggerKind::LinkFilter, (0, 0));
        st.opener = None;
        assert_eq!(visible_title(&st), ">");
    }

    #[test]
    fn title_uses_fixed_sigils_for_hashtag_and_wikilink() {
        let mut st = AutocompleteState::new(TriggerKind::Hashtag, (0, 0));
        st.query = "tag".to_string();
        assert_eq!(visible_title(&st), "#tag");

        let mut st = AutocompleteState::new(TriggerKind::Wikilink, (0, 0));
        st.query = "note".to_string();
        assert_eq!(visible_title(&st), "[[note");
    }

    #[test]
    fn render_empty_state_is_noop() {
        let st = sample_state(0);
        let theme = Theme::gruvbox_dark();
        let backend = TestBackend::new(40, 10);
        let mut terminal = Terminal::new(backend).unwrap();
        // Should complete without rendering anything.
        terminal
            .draw(|f| {
                render(f, &st, f.area(), &theme);
            })
            .unwrap();
    }
}
