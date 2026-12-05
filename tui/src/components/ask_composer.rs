//! The Ask composer: a multi-line question box with paste chips (spec Q17,
//! CONTEXT.md: **Thread**).
//!
//! Enter sends. Shift+Enter adds a line, the same two keys as the note
//! editor; Alt+Enter adds a line too, for a terminal that cannot report
//! Shift+Enter. A paste keeps every line, its endings made LF
//! ([`paste::normalize`]). A paste of more than [`paste::INLINE_LIMIT`]
//! characters is held as a **pasted block**: the box shows its chip
//! `[pasted 2,400 characters]` in its place, the caret steps over the chip as
//! over one character, and one Backspace or Delete removes the whole block.
//!
//! Each chip sits in the text as one Unicode noncharacter (U+FDD0 to
//! U+FDEF), a code point reserved for internal use. Text that comes in (a
//! typed char, a short paste) has those code points dropped, so every one in
//! the text is a chip. The box grows with its text to [`MAX_ROWS`] lines and
//! then scrolls to keep the caret in view. Long lines wrap at the character.

use ratatui::Frame;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::ask::paste;
use crate::logic::input::Key;

/// The most text lines the box shows before it scrolls.
pub const MAX_ROWS: u16 = 6;

/// The first and last code point a chip can take: the noncharacters of the
/// Arabic Presentation Forms-A block, 32 of them.
const FIRST_MARK: u32 = 0xFDD0;
const LAST_MARK: u32 = 0xFDEF;

fn is_mark(c: char) -> bool {
    (FIRST_MARK..=LAST_MARK).contains(&(c as u32))
}

/// `text` without the code points a chip uses.
fn strip_marks(text: &str) -> String {
    text.chars().filter(|c| !is_mark(*c)).collect()
}

/// What [`AskComposer::handle_key`] did with a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerOutcome {
    /// Enter: send the question.
    Submit,
    /// The text changed.
    Changed,
    /// The key was taken but the text did not change (a caret move).
    Consumed,
    /// The key means nothing here.
    NotConsumed,
}

/// One drawn piece of a row: a run of text, or a chip.
enum Piece {
    Text(String),
    Chip(String),
}

/// The rows of the text at a width, and the caret's row and column.
struct Wrapped {
    rows: Vec<Vec<Piece>>,
    caret: (usize, u16),
}

/// The question box of the Ask panel. See the module docs.
#[derive(Debug, Default)]
pub struct AskComposer {
    /// The typed text with one mark per chip.
    text: String,
    /// Byte offset into `text`, always on a char boundary.
    cursor: usize,
    /// Each chip's mark and the full text of its block.
    chips: Vec<(char, String)>,
    /// The first text row drawn.
    scroll: u16,
}

impl AskComposer {
    pub fn new() -> Self {
        Self::default()
    }

    /// The typed text, without the chips. Where a chip sat between two
    /// spaces, one of them goes.
    pub fn value(&self) -> String {
        let chips: Vec<_> = self
            .text
            .char_indices()
            .filter(|(_, c)| is_mark(*c))
            .map(|(at, c)| at..at + c.len_utf8())
            .collect();
        paste::typed_text(&self.text, &chips)
    }

    /// Whether the box holds a pasted block.
    pub fn has_chips(&self) -> bool {
        !self.chips.is_empty()
    }

    /// The chip of each pasted block, in text order.
    pub fn chip_labels(&self) -> Vec<String> {
        self.blocks().iter().map(|t| paste::chip_label(t)).collect()
    }

    /// Nothing to send: no typed text but spaces, and no block.
    pub fn is_blank(&self) -> bool {
        self.chips.is_empty() && self.text.trim().is_empty()
    }

    /// Replace the typed text with `value`; the blocks stay, after it. The
    /// caret goes to the end of the typed text.
    pub fn set_value(&mut self, value: &str) {
        let mut text = strip_marks(value);
        let cursor = text.len();
        text.extend(self.chips.iter().map(|(mark, _)| *mark));
        self.text = text;
        self.cursor = cursor;
    }

    /// Empty the box, blocks too.
    pub fn clear(&mut self) {
        self.text.clear();
        self.chips.clear();
        self.cursor = 0;
        self.scroll = 0;
    }

    /// Take the typed text ([`Self::value`]) and the full text of each block
    /// in text order, leaving the box empty.
    pub fn take(&mut self) -> (String, Vec<String>) {
        let taken = (self.value(), self.blocks());
        self.clear();
        taken
    }

    /// Insert a paste at the caret: its endings made LF, as plain text when
    /// it is short, else as a chip. With all 32 chips taken a long paste
    /// goes in as plain text.
    pub fn insert_paste(&mut self, text: &str) {
        let text = paste::normalize(text);
        if paste::is_block(&text)
            && let Some(mark) = self.free_mark()
        {
            self.chips.push((mark, text));
            self.insert_char(mark);
            return;
        }
        self.insert_str(&strip_marks(&text));
    }

    /// Apply one key. See the module docs for Enter.
    pub fn handle_key(&mut self, key: &KeyEvent) -> ComposerOutcome {
        let Some(input) = crate::keys::crossterm_input::field_key_input(key) else {
            return ComposerOutcome::NotConsumed;
        };
        match input.key {
            Key::Enter if input.mods.shift || input.mods.alt => {
                self.insert_char('\n');
                ComposerOutcome::Changed
            }
            Key::Enter => ComposerOutcome::Submit,
            Key::Backspace => match self.text[..self.cursor].chars().next_back() {
                Some(c) => {
                    self.cursor -= c.len_utf8();
                    self.remove_at(self.cursor, c);
                    ComposerOutcome::Changed
                }
                None => ComposerOutcome::Consumed,
            },
            Key::Delete => match self.text[self.cursor..].chars().next() {
                Some(c) => {
                    self.remove_at(self.cursor, c);
                    ComposerOutcome::Changed
                }
                None => ComposerOutcome::Consumed,
            },
            Key::Left => {
                if let Some(c) = self.text[..self.cursor].chars().next_back() {
                    self.cursor -= c.len_utf8();
                }
                ComposerOutcome::Consumed
            }
            Key::Right => {
                if let Some(c) = self.text[self.cursor..].chars().next() {
                    self.cursor += c.len_utf8();
                }
                ComposerOutcome::Consumed
            }
            Key::Home => {
                self.cursor = self.line_start(self.cursor);
                ComposerOutcome::Consumed
            }
            Key::End => {
                self.cursor = self.line_end(self.cursor);
                ComposerOutcome::Consumed
            }
            Key::Up => self.move_line(false),
            Key::Down => self.move_line(true),
            Key::Char(c) if !input.mods.ctrl && !input.mods.alt => {
                if !is_mark(c) {
                    self.insert_char(c);
                }
                ComposerOutcome::Changed
            }
            _ => ComposerOutcome::NotConsumed,
        }
    }

    /// How many text lines the box takes at `width` columns: its wrapped
    /// rows, at least one and at most [`MAX_ROWS`].
    pub fn rows(&self, width: u16) -> u16 {
        let rows = self.wrap(width).rows.len();
        u16::try_from(rows).unwrap_or(u16::MAX).clamp(1, MAX_ROWS)
    }

    /// Draw the text in `rect`, the chips in `chip_style`, scrolled so the
    /// caret shows. Place the terminal cursor when `focused`.
    pub fn render(
        &mut self,
        f: &mut Frame,
        rect: Rect,
        style: Style,
        chip_style: Style,
        focused: bool,
    ) {
        let wrapped = self.wrap(rect.width);
        let height = usize::from(rect.height.max(1));
        let (caret_row, caret_col) = wrapped.caret;
        let max_scroll = wrapped.rows.len().saturating_sub(height);
        let mut scroll = usize::from(self.scroll).min(max_scroll);
        if caret_row < scroll {
            scroll = caret_row;
        } else if caret_row >= scroll + height {
            scroll = caret_row + 1 - height;
        }
        self.scroll = u16::try_from(scroll).unwrap_or(u16::MAX);
        let lines: Vec<Line<'static>> = wrapped
            .rows
            .into_iter()
            .skip(scroll)
            .take(height)
            .map(|row| {
                Line::from(
                    row.into_iter()
                        .map(|piece| match piece {
                            Piece::Text(text) => Span::styled(text, style),
                            Piece::Chip(label) => Span::styled(label, chip_style),
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        f.render_widget(Paragraph::new(lines).style(style), rect);
        if focused && rect.width > 0 && rect.height > 0 {
            let row = u16::try_from(caret_row - scroll).unwrap_or(0);
            f.set_cursor_position(Position {
                x: rect.x + caret_col.min(rect.width - 1),
                y: rect.y + row,
            });
        }
    }

    // ---- Editing ---------------------------------------------------------

    /// The full text of each block, in text order.
    fn blocks(&self) -> Vec<String> {
        self.text
            .chars()
            .filter_map(|c| self.chip_text(c))
            .map(str::to_string)
            .collect()
    }

    fn chip_text(&self, mark: char) -> Option<&str> {
        self.chips
            .iter()
            .find(|(m, _)| *m == mark)
            .map(|(_, text)| text.as_str())
    }

    /// The first mark no chip uses.
    fn free_mark(&self) -> Option<char> {
        (FIRST_MARK..=LAST_MARK)
            .filter_map(char::from_u32)
            .find(|mark| self.chips.iter().all(|(m, _)| m != mark))
    }

    fn insert_char(&mut self, c: char) {
        self.text.insert(self.cursor, c);
        self.cursor += c.len_utf8();
    }

    fn insert_str(&mut self, text: &str) {
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
    }

    /// Remove `c`, the char at byte `at`; a chip's mark takes its block.
    fn remove_at(&mut self, at: usize, c: char) {
        self.text.replace_range(at..at + c.len_utf8(), "");
        if is_mark(c) {
            self.chips.retain(|(m, _)| *m != c);
        }
    }

    fn line_start(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, at: usize) -> usize {
        self.text[at..]
            .find('\n')
            .map_or(self.text.len(), |i| at + i)
    }

    /// Move the caret to the same column of the next or the previous line.
    /// Not taken on the first line (Up) or the last (Down), so the key
    /// keeps the meaning it has around the box.
    fn move_line(&mut self, down: bool) -> ComposerOutcome {
        let start = self.line_start(self.cursor);
        let column = self.text[start..self.cursor].chars().count();
        let target = if down {
            let end = self.line_end(self.cursor);
            if end == self.text.len() {
                return ComposerOutcome::NotConsumed;
            }
            end + 1
        } else {
            if start == 0 {
                return ComposerOutcome::NotConsumed;
            }
            self.line_start(start - 1)
        };
        let end = self.line_end(target);
        self.cursor = self.text[target..end]
            .char_indices()
            .nth(column)
            .map_or(end, |(i, _)| target + i);
        ComposerOutcome::Consumed
    }

    // ---- Layout ----------------------------------------------------------

    /// The text wrapped at `width` columns, with the caret's place.
    fn wrap(&self, width: u16) -> Wrapped {
        let width = width.max(1);
        let mut rows: Vec<Vec<Piece>> = vec![Vec::new()];
        let mut col: u16 = 0;
        let mut caret = (0, 0);
        for (at, c) in self.text.char_indices() {
            if at == self.cursor {
                caret = (rows.len() - 1, col);
            }
            if c == '\n' {
                rows.push(Vec::new());
                col = 0;
                continue;
            }
            let (piece, w) = match self.chip_text(c) {
                Some(text) => {
                    let label = format!("[{}]", paste::chip_label(text));
                    let w = label.width();
                    (Piece::Chip(label), w)
                }
                None => (Piece::Text(c.to_string()), c.width().unwrap_or(0)),
            };
            let w = u16::try_from(w).unwrap_or(u16::MAX);
            if col > 0 && col.saturating_add(w) > width {
                rows.push(Vec::new());
                col = 0;
                if at == self.cursor {
                    caret = (rows.len() - 1, 0);
                }
            }
            let row = rows.last_mut().expect("one row at least");
            match (row.last_mut(), piece) {
                (Some(Piece::Text(run)), Piece::Text(more)) => run.push_str(&more),
                (_, piece) => row.push(piece),
            }
            col = col.saturating_add(w);
        }
        if self.cursor == self.text.len() {
            caret = (rows.len() - 1, col);
        }
        // A caret past a full row starts the next one.
        if caret.1 >= width {
            if caret.0 + 1 == rows.len() {
                rows.push(Vec::new());
            }
            caret = (caret.0 + 1, 0);
        }
        Wrapped { rows, caret }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    fn k(c: &mut AskComposer, code: KeyCode) -> ComposerOutcome {
        c.handle_key(&KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn up_and_down_keep_the_column_and_leave_the_edges_alone() {
        let mut c = AskComposer::new();
        c.insert_paste("abcd\nxy\nlonger");
        assert_eq!(k(&mut c, KeyCode::Down), ComposerOutcome::NotConsumed);
        assert_eq!(k(&mut c, KeyCode::Up), ComposerOutcome::Consumed);
        // Column 6 on a two-char line: the end of it.
        k(&mut c, KeyCode::Char('!'));
        assert_eq!(c.value(), "abcd\nxy!\nlonger");
        k(&mut c, KeyCode::Up);
        k(&mut c, KeyCode::Char('?'));
        assert_eq!(c.value(), "abc?d\nxy!\nlonger");
        assert_eq!(k(&mut c, KeyCode::Up), ComposerOutcome::NotConsumed);
    }

    #[test]
    fn a_typed_or_pasted_mark_is_dropped() {
        let mut c = AskComposer::new();
        k(&mut c, KeyCode::Char('\u{FDD0}'));
        c.insert_paste("a\u{FDD1}b");
        assert_eq!(c.value(), "ab");
        assert!(!c.has_chips());
    }

    #[test]
    fn set_value_keeps_the_blocks_and_take_empties_the_box() {
        let mut c = AskComposer::new();
        c.insert_paste(&"z".repeat(600));
        c.set_value("ingest ");
        assert_eq!(c.value(), "ingest ");
        assert_eq!(c.chip_labels(), ["pasted 600 characters"]);
        let (typed, blocks) = c.take();
        assert_eq!(typed, "ingest ");
        assert_eq!(blocks, ["z".repeat(600)]);
        assert!(c.is_blank());
    }

    #[test]
    fn a_chip_between_two_spaces_leaves_one() {
        let mut c = AskComposer::new();
        c.insert_paste("see ");
        c.insert_paste(&"z".repeat(600));
        c.insert_paste(" and that");
        assert_eq!(c.value(), "see and that");
    }

    #[test]
    fn long_lines_wrap_and_count_toward_the_rows() {
        let mut c = AskComposer::new();
        c.insert_paste(&"a".repeat(25));
        assert_eq!(c.rows(10), 3);
        assert_eq!(c.rows(30), 1);
        // The caret after a full row starts the next one.
        let mut c = AskComposer::new();
        c.insert_paste(&"a".repeat(10));
        assert_eq!(c.rows(10), 2);
    }
}
