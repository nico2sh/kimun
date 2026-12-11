//! Two duties of read-only text outside the pointer: its selection goes
//! when the keyboard leaves it, and its copy chord gives the selected text
//! to the owner, which copies it.
//! Its presses, drags and releases go through the press classifier
//! ([`mod@super::press`]).

use gpui_kit::{Context, Window};

use super::EditorView;

impl EditorView {
    /// A read-only surface without the keyboard drops its selection: the copy
    /// chord only reaches the surface that has the keyboard, so a selection
    /// left drawn elsewhere could not be copied. The caret stays where the
    /// selection ended and the text is untouched. Nothing while a drag is
    /// still selecting (its release checks again), nor in an editor that
    /// edits. Nothing in a view that never takes the keyboard (the footnote
    /// peek's body): it could never have it, and its owner copies for it.
    pub(super) fn drop_unreachable_selection(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.read_only
            || !self.takes_focus
            || self.press.dragging()
            || self.focus_handle.contains_focused(window, cx)
        {
            return;
        }
        if self.editor.clear_selection() {
            cx.notify();
        }
    }

    /// The selected text that the copy chord copies. `None` when nothing
    /// or an empty range is selected: the chord then copies nothing.
    pub(crate) fn selected_text(&self) -> Option<String> {
        if !self.editor.has_selection() {
            return None;
        }
        self.editor.buffer().selection_text()
    }
}
