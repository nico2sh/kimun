//! Presses, drags, releases and wheel steps. A plain left press takes the
//! platform's click count: a double click selects a word, a triple click a
//! line. Only the primary-modifier click follows a link (ADR-0043, amended
//! 2026-12-10). It also drives the read-only drag and the release that
//! follows a link. The read-only press itself is in the
//! [`mod@super::read_only`] module.

use gpui_kit::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollEvent, Window, point, px, size,
};
use kimun_notes::logic::editor::claim::FollowTarget;
use kimun_notes::logic::editor::find_bar::BarFocus;
use kimun_notes::logic::input::{Button, Key, KeyInput, Mods, PointerInput, PointerKind};
use kimun_notes::logic::message::AppMessage;

use super::follow_map::Follow;
use super::remote::PlaceholderPress;
use super::{EditorEvent, EditorView};
use crate::editor_element::hand_over_targets;
use crate::grid::CellMetrics;
use crate::input;
use crate::keymap;

/// A clock that never moves (tests): every press happens at the same instant.
#[cfg(test)]
pub(crate) fn frozen_clock() -> std::time::Instant {
    static AT: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *AT.get_or_init(std::time::Instant::now)
}

impl EditorView {
    /// Run the read-only follow guard on `clock` instead of the real one
    /// (tests).
    #[cfg(test)]
    pub(crate) fn set_clock(&mut self, clock: fn() -> std::time::Instant) {
        self.clock = clock;
    }

    pub(crate) fn pointer_down(
        &mut self,
        event: &MouseDownEvent,
        origin: Point<Pixels>,
        cells: &CellMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_on_press(window, cx);
        self.pressed_at = event.position;
        // A press on the text (the popup's own rows never get here) dismisses
        // the popup.
        if let Some(engine) = self.autocomplete.as_mut() {
            engine.close();
        }
        let Some(pointer) = input::pointer_down(event, origin, cells) else {
            return;
        };
        // The find bar and the mode line are not text: a press on them only
        // focuses (and, on the bar's other field, moves the keyboard there).
        // Without either (plain mode) a press below the last full row still
        // reaches the editor, as in M1.
        let bar_row = self
            .painted
            .as_ref()
            .filter(|p| (p.mode_line.is_some() || p.find_bar.is_some()) && pointer.row >= p.rows)
            .map(|p| pointer.row - p.rows);
        if let Some(bar_row) = bar_row {
            self.plain_count(event.click_count, false);
            if pointer.kind == PointerKind::Down(Button::Left) {
                self.focus_bar_row(bar_row);
                self.settle(window, cx);
            }
            return;
        }
        let left = pointer.kind == PointerKind::Down(Button::Left);
        if self.read_only {
            // A left press on a remote placeholder's button runs it, as in
            // an editor that edits. It does not move the caret or start a
            // selection. Any other press keeps its read-only meaning.
            if left
                && let Some(PlaceholderPress::Button(url, host, action)) =
                    self.placeholder_press(event.position, true)
            {
                self.plain_count(event.click_count, false);
                self.clicks_ro.pressed = None;
                self.dragging = false;
                self.run_remote_action(url, host, action, cx);
                return;
            }
            self.read_only_press(pointer, left, event.click_count, window, cx);
            return;
        }
        // A press on a remote placeholder's button runs it, and a right
        // press on a placeholder opens nothing. Neither moves the caret.
        let right = pointer.kind == PointerKind::Down(Button::Right);
        if (left || right)
            && let Some(press) = self.placeholder_press(event.position, left)
        {
            self.plain_count(event.click_count, false);
            self.dragging = false;
            if let PlaceholderPress::Button(url, host, action) = press {
                self.run_remote_action(url, host, action, cx);
            }
            self.settle(window, cx);
            return;
        }
        // A right press with no selection on a follow target asks for the
        // Link menu instead of the note menu. The caret stays: the target is
        // what the last frame drew under the pointer (the follow map), not
        // what lies under the caret. With a selection, or off any target,
        // the editor handles it below (copy, or the note menu).
        if let Some(target) = self.link_menu_target(right, event.position) {
            self.plain_count(event.click_count, false);
            // A right press is an action, as in `handle_pointer`: it ends
            // the typing run.
            self.editor.interrupt_typing();
            self.dragging = false;
            cx.emit(EditorEvent::LinkMenu {
                at: event.position,
                target,
            });
            self.settle(window, cx);
            return;
        }
        // The primary modifier (Cmd on macOS, Ctrl elsewhere, as the keymap's
        // `primary`; Ctrl+click is a right-click on a Mac) follows in one
        // press: it reads what the last frame drew under the pointer (the
        // follow map, the frame the hand came from), places the caret, then
        // follows what it read. Off every target it follows nothing. It is the
        // only mouse follow: a plain press never follows, whatever its count.
        // The find bar owns the pointer while open, so there it is an
        // ordinary press.
        // The same rule decides where the hand shows over a target.
        if left
            && hand_over_targets(
                false,
                pointer.mods == keymap::primary(cx),
                self.editor.find_bar().is_some(),
            )
        {
            self.plain_count(event.click_count, false);
            // What the last frame drew under the pointer, the frame the hand
            // came from: off every target, the press follows nothing.
            let follow = self.follow_map.at(event.position).cloned();
            self.feed_pointer(&pointer, true);
            // Stay armed even when it follows: the release must still reach
            // the editor to end the press `handle_pointer` started.
            let anchor = self.cell_bounds(pointer.col, pointer.row);
            if let Some(follow) = follow {
                self.follow_at(&follow, anchor, cx);
            }
            self.dragging = true;
            self.settle(window, cx);
            return;
        }
        // A plain left press counts: a double click selects the word under
        // it, a triple click the line, and a drag after either grows by that
        // unit. Any other press starts a new count for the plain presses
        // after it.
        if left && pointer.mods == Mods::NONE {
            let count = self.plain_count(event.click_count, true);
            self.editor.press_with_count(&pointer, count, &self.tx);
            self.dragging = true;
            self.settle(window, cx);
            return;
        }
        self.plain_count(event.click_count, false);
        self.feed_pointer(&pointer, left);
        self.dragging = left;
        self.settle(window, cx);
    }

    /// The count of a press among the plain left presses, from the
    /// platform's `click_count`. A press that is not `plain` (a modifier
    /// held, a right press, a placeholder button) starts a new count, so a
    /// plain press right after a Cmd+click is a single click.
    pub(super) fn plain_count(&mut self, click_count: usize, plain: bool) -> usize {
        count_after(&mut self.count_base, click_count, plain)
    }

    /// Hand `pointer` to the editor, then settle the editor after it.
    /// `settle` is true for a left press: it ends vim's Visual mode.
    pub(super) fn feed_pointer(&mut self, pointer: &PointerInput, settle: bool) {
        self.editor.handle_pointer(pointer, &self.tx);
        self.editor.settle_pointer(settle);
    }

    /// The target a right press asks the Link menu for: the one under the
    /// pointer, when the press is a right press and nothing is selected (an
    /// empty selection counts as none, as in `Editor::handle_pointer`). The
    /// find bar owns the pointer while open, so there a press never acts on
    /// a link: no target, and the right press asks for the note menu.
    /// The target comes from the last frame's follow map at `at`, a window
    /// point: a link, a label, a footnote, or the link of an image embed's
    /// text. A drawn picture offers none.
    pub(super) fn link_menu_target(&self, right: bool, at: Point<Pixels>) -> Option<FollowTarget> {
        if !right || self.has_selection() || self.editor.find_bar().is_some() {
            return None;
        }
        self.follow_map.link_at(at).cloned()
    }

    /// Follow `follow`, what a primary press found in the follow map: an
    /// **Inline image** opens in the Attachment view (a bare `![[name]]` by
    /// the file it draws, found by the closest-file rule), a **Remote
    /// image** in the browser, a link or a label through the window's
    /// owner, and a **footnote** asks for the peek or the jump
    /// ([`EditorEvent::FootnoteFollow`]) at `anchor`, the pressed cell. A
    /// follow on a link or a label forgets the footnote jump back. False
    /// when nothing followed: a footnote with no anchor. The `FollowLink`
    /// chord acts on the caret instead, in `Workspace::follow_at_cursor`.
    pub(super) fn follow_at(
        &mut self,
        follow: &Follow,
        anchor: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) -> bool {
        let target = match follow {
            Follow::Image { path, .. } => {
                self.tx.send(AppMessage::OpenAttachment(path.clone())).ok();
                return true;
            }
            Follow::Remote { url, .. } => {
                cx.emit(EditorEvent::OpenRemoteImage { url: url.clone() });
                return true;
            }
            Follow::Target(target) => target,
        };
        // A link or a label follows, and forgets the footnote jump back.
        if let Some(message) = AppMessage::follow(target) {
            self.editor.forget_footnote_trail();
            self.tx.send(message).ok();
            return true;
        }
        let Some(anchor) = anchor else {
            return false;
        };
        cx.emit(EditorEvent::FootnoteFollow {
            target: target.clone(),
            anchor,
        });
        true
    }

    /// The first cell of `target` on the row under `at` (window
    /// coordinates), in the last frame: the cell under `at`, moved left
    /// while the cell before it shows the same target. `None` when `at`
    /// is not on `target`.
    pub(crate) fn target_start_bounds(
        &self,
        at: Point<Pixels>,
        target: &FollowTarget,
    ) -> Option<Bounds<Pixels>> {
        let painted = self.painted.as_ref()?;
        let c = painted.cells;
        let row = c.row_at(f32::from(at.y - painted.origin.y));
        let mut col = c.col_at(f32::from(at.x - painted.origin.x));
        if self.editor.follow_target_at_screen(row, col).as_ref() != Some(target) {
            return None;
        }
        while col > 0 && self.editor.follow_target_at_screen(row, col - 1).as_ref() == Some(target)
        {
            col -= 1;
        }
        self.cell_bounds(col, row)
    }

    /// The bounds of grid cell (`col`, `row`) in the last frame, in window
    /// coordinates. `None` before the first frame.
    fn cell_bounds(&self, col: u16, row: u16) -> Option<Bounds<Pixels>> {
        let painted = self.painted.as_ref()?;
        let c = painted.cells;
        Some(Bounds::new(
            point(
                painted.origin.x + px(c.x_of(col)),
                painted.origin.y + px(c.y_of(row)),
            ),
            size(px(c.width()), px(c.height())),
        ))
    }

    /// A press on find bar row `row` (0 the query, 1 the replacement) gives
    /// that field the keyboard. The bar's own Tab is the one way it moves
    /// focus, so the press uses it.
    fn focus_bar_row(&mut self, row: u16) {
        let Some(bar) = self.editor.find_bar() else {
            return;
        };
        let want = match row {
            0 => BarFocus::Find,
            1 if bar.is_replacing() => BarFocus::Replace,
            _ => return,
        };
        if bar.focus() != want {
            self.preedit = None;
            self.editor.handle_find_key(KeyInput::plain(Key::Tab));
        }
    }

    pub(crate) fn pointer_move(
        &mut self,
        event: &MouseMoveEvent,
        origin: Point<Pixels>,
        cells: &CellMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging {
            return;
        }
        // The release happened where we could not see it (outside the window).
        if event.pressed_button != Some(MouseButton::Left) {
            self.dragging = false;
            self.clicks_ro.pressed = None;
            // The press held the table reveal: the next frame reveals the
            // table under the cursor (rule 13a).
            self.editor.session_mut().display.hold_table_reveal(false);
            cx.notify();
            self.drop_unreachable_selection(window, cx);
            return;
        }
        let Some(pointer) = input::pointer_move(event, origin, cells) else {
            return;
        };
        self.feed_pointer(&pointer, false);
        // Off the pressed target, or moved past the slop: a drag, not a
        // click.
        if !self.on_pressed_target() || self.moved_past_slop(event.position) {
            self.clicks_ro.pressed = None;
        }
        self.settle(window, cx);
    }

    pub(crate) fn pointer_up(
        &mut self,
        event: &MouseUpEvent,
        origin: Point<Pixels>,
        cells: &CellMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging || event.button != MouseButton::Left {
            return;
        }
        self.dragging = false;
        let pressed = self.clicks_ro.pressed.take();
        if let Some(pointer) = input::pointer_up(event, origin, cells) {
            self.feed_pointer(&pointer, false);
            self.settle(window, cx);
            // A read-only click: released on the target it pressed.
            if let Some(pressed) = pressed
                && self.caret_on(&pressed)
            {
                self.clicks_ro
                    .followed_at(pressed.col, pressed.row, pressed.at);
                cx.emit(EditorEvent::ReadOnlyFollow {
                    target: pressed.target,
                });
            }
        }
        // The keyboard left during the drag: what it selected is out of reach.
        self.drop_unreachable_selection(window, cx);
    }

    pub(crate) fn scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        origin: Point<Pixels>,
        cells: &CellMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let steps = input::pointer_scroll(event, origin, cells, &mut self.scroll);
        self.feed_scroll(&steps, window, cx);
    }

    /// A read-only view (a facet chunk) takes a scroll over a table grid
    /// wider than the pane when the scroll is mostly sideways, or when Shift
    /// is held (rule 17). `false` leaves the event to the column the view
    /// sits in.
    pub(crate) fn scroll_table_sideways(
        &mut self,
        event: &ScrollEvent,
        origin: Point<Pixels>,
        cells: &CellMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (col, row) = input::cell_at(event.position, origin, cells);
        let wanted = event.modifiers.shift || input::sideways_dominant(event, cells);
        if !wanted
            || !self
                .editor
                .session()
                .display
                .table_scrollable_at(usize::from(row), usize::from(col))
        {
            return false;
        }
        let steps = input::pointer_scroll(event, origin, cells, &mut self.scroll);
        self.feed_scroll(&steps, window, cx);
        true
    }

    /// Feed the wheel steps of one event to the editor and redraw.
    fn feed_scroll(&mut self, steps: &[PointerInput], window: &mut Window, cx: &mut Context<Self>) {
        if steps.is_empty() {
            return;
        }
        for step in steps {
            self.editor.handle_pointer(step, &self.tx);
        }
        self.editor.settle_pointer(false);
        self.settle(window, cx);
    }
}

/// The rule of [`EditorView::plain_count`] over `base`, the platform count
/// of the last press that was not plain. A press that is not `plain` sets
/// the base and keeps its count. A plain press counts from the base. A
/// plain press the platform counts at or below the base began a new run,
/// which drops the base.
fn count_after(base: &mut usize, click_count: usize, plain: bool) -> usize {
    if !plain {
        *base = click_count;
        click_count
    } else if click_count > *base {
        click_count - *base
    } else {
        *base = 0;
        click_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_presses_take_the_platform_count() {
        let mut base = 0;
        assert_eq!(count_after(&mut base, 1, true), 1);
        assert_eq!(count_after(&mut base, 2, true), 2);
        assert_eq!(count_after(&mut base, 3, true), 3);
    }

    #[test]
    fn a_plain_press_after_another_press_counts_from_one() {
        let mut base = 0;
        assert_eq!(count_after(&mut base, 1, false), 1, "a Cmd+click");
        assert_eq!(count_after(&mut base, 2, true), 1, "then a single click");
        assert_eq!(count_after(&mut base, 3, true), 2, "then a double click");
    }

    #[test]
    fn a_new_run_after_another_press_drops_the_base() {
        let mut base = 0;
        count_after(&mut base, 2, false);
        assert_eq!(count_after(&mut base, 1, true), 1, "a new run");
        assert_eq!(base, 0);
        assert_eq!(count_after(&mut base, 2, true), 2, "its double click");
    }
}
