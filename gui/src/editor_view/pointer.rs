//! Presses, drags, releases and wheel steps. A plain left press takes the
//! platform's click count: a double click selects a word, a triple click a
//! line. Only the primary-modifier click follows a link (ADR-0043, amended
//! 2026-12-10). It also drives the read-only drag and the release that
//! follows a link. The read-only press itself is in the
//! [`mod@super::read_only`] module.

use crate::clipboard::GpuiClipboard;
use gpui_kit::{
    Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollEvent, Window, point, px, size,
};
use kimun_notes::logic::editor::claim::FollowTarget;
use kimun_notes::logic::editor::find_bar::BarFocus;
use kimun_notes::logic::input::{Button, Key, KeyInput, PointerInput, PointerKind};
use kimun_notes::logic::message::AppMessage;

use super::follow_map::Follow;
use super::press::{PressFacts, PressOutcome};
use super::remote::PlaceholderPress;
use super::{EditorEvent, EditorView};
use crate::grid::CellMetrics;
use crate::input;
use crate::keymap;

impl EditorView {
    /// A press: gather its facts, ask the press classifier
    /// ([`super::press::PressState::press`]) and carry out the one outcome it gives.
    pub(crate) fn pointer_down(
        &mut self,
        event: &MouseDownEvent,
        origin: Point<Pixels>,
        cells: &CellMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_on_press(window, cx);
        // A press on the text (the popup's own rows never get here) dismisses
        // the popup.
        if let Some(engine) = self.autocomplete.as_mut() {
            engine.close();
        }
        // A button the editor ignores (back, forward): no press at all.
        let Some(pointer) = input::pointer_down(event, origin, cells) else {
            return;
        };
        let facts = self.press_facts(&pointer, event, cx);
        match self.press.press(&facts) {
            // The find bar and the mode line are not text: a left press on
            // them only focuses (and, on the bar's other field, moves the
            // keyboard there).
            PressOutcome::BarRow(Some(row)) => {
                self.focus_bar_row(row);
                self.settle(window, cx);
            }
            PressOutcome::BarRow(None) => {}
            // A placeholder button runs. It does not move the caret or
            // start a selection.
            PressOutcome::PlaceholderButton(press) => {
                if let PlaceholderPress::Button(url, host, action) = press {
                    self.run_remote_action(url, host, action, cx);
                }
                if !self.read_only {
                    self.settle(window, cx);
                }
            }
            // A press on a placeholder body in an editor that edits, or a
            // read-only press that is neither left nor a Link menu.
            PressOutcome::Swallowed => {
                if !self.read_only {
                    self.settle(window, cx);
                }
            }
            // The Link menu for the target the last frame drew under the
            // pointer. The caret stays.
            PressOutcome::LinkMenu(target) => {
                if !self.read_only {
                    // A right press is an action, as in `handle_pointer`: it
                    // ends the typing run.
                    self.editor.interrupt_typing();
                }
                cx.emit(EditorEvent::LinkMenu {
                    at: event.position,
                    target,
                });
                if !self.read_only {
                    self.settle(window, cx);
                }
            }
            // A read-only task box: the owner decides. In an editor that
            // edits, the flip is an edit of this buffer that one undo
            // reverts.
            PressOutcome::TaskToggle { row, line } => {
                if self.read_only {
                    cx.emit(EditorEvent::TaskToggle { row, line });
                } else if self.editor.toggle_task_box(row) {
                    self.settle(window, cx);
                }
            }
            // The primary modifier (Cmd on macOS, Ctrl elsewhere; Ctrl+click
            // is a right-click on a Mac) follows in one press: the caret
            // goes to the press, then what the last frame drew under the
            // pointer follows. Off every target it follows nothing. The
            // release still reaches the editor, to end the press
            // `handle_pointer` started.
            PressOutcome::FollowNow(follow) => {
                self.feed_pointer(&pointer, true, cx);
                if self.read_only {
                    if let Some(Follow::Target(target)) = follow {
                        cx.emit(EditorEvent::ReadOnlyFollow { target });
                    }
                } else if let Some(follow) = follow {
                    let anchor = self.cell_bounds(pointer.col, pointer.row);
                    self.follow_at(&follow, anchor, cx);
                }
                self.settle(window, cx);
            }
            // A plain left press: a double click selects the word under it,
            // a triple click the line, and a drag after either grows by
            // that unit.
            PressOutcome::Place { count } => {
                self.editor.press_with_count(
                    &pointer,
                    count,
                    &self.tx,
                    &mut GpuiClipboard::new(cx),
                );
                self.settle(window, cx);
            }
            PressOutcome::Feed { left } => {
                self.feed_pointer(&pointer, left, cx);
                self.settle(window, cx);
            }
        }
        self.report_selection(cx);
    }

    /// What the view knows about `pointer`'s press, for the classifier.
    fn press_facts(
        &self,
        pointer: &PointerInput,
        event: &MouseDownEvent,
        cx: &Context<Self>,
    ) -> PressFacts {
        let button = match pointer.kind {
            PointerKind::Down(button) => Some(button),
            _ => None,
        };
        let left = button == Some(Button::Left);
        let right = button == Some(Button::Right);
        // Below the last full row, with the find bar or the mode line drawn
        // there. Without either (plain mode) a press below the last full
        // row still reaches the editor, as in M1.
        let bar_row = self
            .painted
            .as_ref()
            .filter(|p| (p.mode_line.is_some() || p.find_bar.is_some()) && pointer.row >= p.rows)
            .map(|p| pointer.row - p.rows);
        let primary = keymap::is_primary(pointer.mods, cx);
        PressFacts {
            button,
            mods: pointer.mods,
            primary,
            click_count: event.click_count,
            at: event.position,
            read_only: self.read_only,
            find_bar_open: self.editor.find_bar().is_some(),
            has_selection: self.editor.has_selection(),
            bar_row,
            // Only a left or a right press acts on a placeholder.
            placeholder: (left || right)
                .then(|| self.placeholder_press(event.position, left))
                .flatten(),
            follow: self.follow_map.at(event.position).cloned(),
            link: self.follow_map.link_at(event.position).cloned(),
            // Read-only text toggles on a plain press, an editor that edits
            // on a primary press (rule 4).
            task_box: (self.read_only || primary)
                .then(|| self.editor.task_marker_at_screen(pointer.row, pointer.col))
                .flatten(),
        }
    }

    /// After a pointer action in a view that never takes the keyboard: send
    /// [`EditorEvent::SelectionShown`] when a selection appeared.
    fn report_selection(&mut self, cx: &mut Context<Self>) {
        if self.takes_focus {
            return;
        }
        let shown = self.editor.has_selection();
        if shown && !self.selection_shown {
            cx.emit(EditorEvent::SelectionShown);
        }
        self.selection_shown = shown;
    }

    /// Drop the selection, as a left press does: it ends vim's Visual mode
    /// and keeps Insert. The owner calls it when another view shows a
    /// selection ([`EditorEvent::SelectionShown`]).
    pub(crate) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selection_shown = false;
        if self.editor.clear_selection() {
            cx.notify();
        }
    }

    /// Whether the follow map of the last frame holds the armed read-only
    /// target at `at` (decision 1 of the press-classifier plan).
    fn on_armed_target(&self, at: Point<Pixels>) -> bool {
        self.press.armed().is_some_and(|armed| {
            matches!(self.follow_map.at(at), Some(Follow::Target(target)) if target == armed)
        })
    }

    /// Hand `pointer` to the editor, then settle the editor after it.
    /// `settle` is true for a left press: it ends vim's Visual mode.
    pub(super) fn feed_pointer(
        &mut self,
        pointer: &PointerInput,
        settle: bool,
        cx: &mut Context<Self>,
    ) {
        self.editor
            .handle_pointer(pointer, &self.tx, &mut GpuiClipboard::new(cx));
        self.editor.settle_pointer(settle);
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
        if !self.press.dragging() {
            return;
        }
        // The release happened where we could not see it (outside the window).
        if event.pressed_button != Some(MouseButton::Left) {
            self.press.lost();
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
        self.feed_pointer(&pointer, false, cx);
        // Off the armed target, or moved past the slop: a drag, not a
        // click.
        let on_target = self.on_armed_target(event.position);
        self.press.moved(event.position, on_target);
        self.settle(window, cx);
        self.report_selection(cx);
    }

    pub(crate) fn pointer_up(
        &mut self,
        event: &MouseUpEvent,
        origin: Point<Pixels>,
        cells: &CellMetrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.press.dragging() || event.button != MouseButton::Left {
            return;
        }
        if let Some(pointer) = input::pointer_up(event, origin, cells) {
            // A read-only click: released on the target it armed.
            let on_target = self.on_armed_target(event.position);
            let followed = self.press.released(on_target);
            self.feed_pointer(&pointer, false, cx);
            self.settle(window, cx);
            if let Some(target) = followed {
                cx.emit(EditorEvent::ReadOnlyFollow { target });
            }
        } else {
            self.press.lost();
        }
        // The keyboard left during the drag: what it selected is out of reach.
        self.drop_unreachable_selection(window, cx);
        self.report_selection(cx);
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
            self.editor
                .handle_pointer(step, &self.tx, &mut GpuiClipboard::new(cx));
        }
        self.editor.settle_pointer(false);
        self.settle(window, cx);
    }
}
