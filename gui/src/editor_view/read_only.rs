//! How read-only text answers the pointer: a press places the caret, a
//! drag selects, a double press selects a word and a triple press a line
//! (a drag after either grows by that unit), a click on a follow target
//! follows at its release, and the copy chord copies. This module does not
//! own key input.

use std::time::{Duration, Instant};

use gpui_kit::{ClipboardItem, Context, Pixels, Point, Window};
use kimun_notes::logic::editor::claim::FollowTarget;
use kimun_notes::logic::input::{Button, Mods, PointerInput, PointerKind};

use super::follow_map::Follow;
use super::{EditorEvent, EditorView};
use crate::keymap;

/// How soon after a click that followed a press on the same cell counts as
/// part of that click's run, and so stays a plain press, when the platform
/// does not count it as such already (the TUI's `DOUBLE_CLICK`).
const FOLLOW_GUARD: Duration = Duration::from_millis(400);

/// How far, in pixels, the pointer may move from a press on a follow target
/// in read-only text and still click it. A longer drag selects text and
/// follows nothing, even inside the target.
const CLICK_SLOP: f32 = 4.0;

/// A read-only press on a follow target, waiting for its release.
#[derive(Debug)]
pub(super) struct PressedTarget {
    /// The pressed cell, and when.
    pub(super) col: u16,
    pub(super) row: u16,
    pub(super) at: Instant,
    /// The buffer row the target is on, and the target. The pointer stays
    /// on the target while the caret it drags stays on this row inside a
    /// span of this target.
    pub(super) buffer_row: usize,
    pub(super) target: FollowTarget,
}

/// The click state of a read-only surface: the press that waits for its
/// release, and the last click that followed.
#[derive(Debug, Default)]
pub(super) struct ReadOnlyClicks {
    /// A plain press on a follow target, until the release. A move that
    /// leaves the target's span (a drag) drops it.
    pub(super) pressed: Option<PressedTarget>,
    /// The last click that followed: its cell and when the last press of
    /// that run came. A press on the same cell within [`FOLLOW_GUARD`] of it
    /// is a plain press: no word, no second follow.
    followed: Option<(u16, u16, Instant)>,
}

impl ReadOnlyClicks {
    /// Forget the press and the last follow. New text has other targets.
    pub(super) fn reset(&mut self) {
        self.pressed = None;
        self.followed = None;
    }

    /// Whether a press on (`col`, `row`) at `now` comes right after a click
    /// that followed: the platform counts it in that click's run
    /// (`click_count` 2 or more), or it lands on the same cell within
    /// [`FOLLOW_GUARD`]. For such a press the run goes on from `now`. For
    /// any other press it ends.
    pub(super) fn press_after_follow(
        &mut self,
        col: u16,
        row: u16,
        now: Instant,
        click_count: usize,
    ) -> bool {
        let after_follow = self.followed.is_some_and(|(c, r, at)| {
            click_count >= 2
                || ((c, r) == (col, row) && now.saturating_duration_since(at) < FOLLOW_GUARD)
        });
        self.followed = after_follow.then_some((col, row, now));
        after_follow
    }

    /// Record a click that followed, on (`col`, `row`) pressed at `at`.
    pub(super) fn followed_at(&mut self, col: u16, row: u16, at: Instant) {
        self.followed = Some((col, row, at));
    }
}

impl EditorView {
    /// A press in read-only text. A left press places the caret, may start
    /// a drag selection and may arm a click on a follow target. A right
    /// press on a follow target asks for the Link menu
    /// ([`EditorEvent::LinkMenu`]); elsewhere it does nothing. On a drawn
    /// **Inline image** (or its failure note) no press reaches the link its
    /// embed line hides: it places the caret and selects only.
    pub(super) fn read_only_press(
        &mut self,
        pointer: PointerInput,
        left: bool,
        click_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Read-only text: a left press places the caret and may start a
        // drag selection. A double press selects a word and a triple press
        // a line, by the platform's `click_count`, and a drag after either
        // grows by that unit. A single plain press on a follow target arms
        // a click: its release on the
        // same target follows ([`Self::pointer_up`]), unless the pointer
        // moved more than [`CLICK_SLOP`] pixels. A primary press on
        // a target follows at once. Presses right after a click that
        // followed are plain presses. Never a follow on the channel or an
        // edit. A right press on a target, with nothing selected, asks for
        // the Link menu; any other right press does nothing.
        self.clicks_ro.pressed = None;
        // The map holds no target under a drawn image or its note.
        let right = pointer.kind == PointerKind::Down(Button::Right);
        if let Some(target) = self.link_menu_target(right, self.pressed_at) {
            self.plain_count(click_count, false);
            cx.emit(EditorEvent::LinkMenu {
                at: self.pressed_at,
                target,
            });
            return;
        }
        if left
            && pointer.mods == Mods::NONE
            && let Some((row, line)) = self.editor.task_marker_at_screen(pointer.row, pointer.col)
        {
            // A task's checkbox: a click toggles it, and the owner decides.
            self.plain_count(click_count, false);
            cx.emit(EditorEvent::TaskToggle { row, line });
            return;
        }
        if left {
            let now = (self.clock)();
            let after_follow =
                self.clicks_ro
                    .press_after_follow(pointer.col, pointer.row, now, click_count);
            if after_follow {
                // Part of the click that followed: a plain press, and the
                // presses after it count from 1 again.
                self.plain_count(click_count, false);
                self.feed_pointer(&pointer, true);
                self.dragging = true;
                self.settle(window, cx);
                return;
            }
            let plain = pointer.mods == Mods::NONE;
            let primary = pointer.mods == keymap::primary(cx);
            let count = self.plain_count(click_count, plain);
            if plain {
                self.editor.press_with_count(&pointer, count, &self.tx);
            } else {
                self.feed_pointer(&pointer, true);
            }
            // What the last frame drew under the pointer: a read-only map
            // holds text targets only, none under a drawn image.
            let target = match self.follow_map.at(self.pressed_at) {
                Some(Follow::Target(target)) => Some(target.clone()),
                _ => None,
            };
            if primary && let Some(target) = target {
                self.clicks_ro.followed_at(pointer.col, pointer.row, now);
                cx.emit(EditorEvent::ReadOnlyFollow { target });
            } else if plain && count < 2 {
                let buffer_row = self.editor.buffer().cursor().0;
                self.clicks_ro.pressed = target.map(|target| PressedTarget {
                    col: pointer.col,
                    row: pointer.row,
                    at: now,
                    buffer_row,
                    target,
                });
            }
            // Armed either way, so the release (or a drag) reaches the
            // editor, and a drag after a double or triple press grows by
            // words or lines.
            self.dragging = true;
            self.settle(window, cx);
        }
    }

    /// Whether `at` lies more than [`CLICK_SLOP`] pixels from the press.
    pub(super) fn moved_past_slop(&self, at: Point<Pixels>) -> bool {
        let dx = f32::from(at.x - self.pressed_at.x);
        let dy = f32::from(at.y - self.pressed_at.y);
        dx.hypot(dy) > CLICK_SLOP
    }

    /// Whether the pointer is still on the pressed follow target (true with
    /// none pressed).
    pub(super) fn on_pressed_target(&self) -> bool {
        self.clicks_ro
            .pressed
            .as_ref()
            .is_none_or(|pressed| self.caret_on(pressed))
    }

    /// Whether the caret, which the pointer drags, sits inside a span of
    /// `pressed`'s target on its row: a wobble across a cell edge inside
    /// the tag keeps it there.
    pub(super) fn caret_on(&self, pressed: &PressedTarget) -> bool {
        self.editor.buffer().cursor().0 == pressed.buffer_row
            && self.editor.follow_target_at_cursor().as_ref() == Some(&pressed.target)
    }

    /// A read-only surface without the keyboard drops its selection: the copy
    /// chord only reaches the surface that has the keyboard, so a selection
    /// left drawn elsewhere could not be copied. The caret stays where the
    /// selection ended and the text is untouched. Nothing while a drag is
    /// still selecting (its release checks again), nor in an editor that
    /// edits.
    pub(super) fn drop_unreachable_selection(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.read_only
            || self.dragging
            || self.focus_handle.contains_focused(window, cx)
            || self.editor.selection().is_none()
        {
            return;
        }
        self.editor.buffer_mut().cancel_selection();
        self.editor.sync_highlight();
        cx.notify();
    }

    /// Put the selected text on the clipboard (a read-only surface's copy
    /// chord). Nothing when nothing is selected.
    pub(super) fn copy_selection(&self, cx: &mut Context<Self>) {
        if let Some(text) = self.editor.buffer().selection_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }
}
