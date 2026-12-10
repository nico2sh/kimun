//! Two duties of read-only text outside the pointer: its selection goes
//! when the keyboard leaves it, and its copy chord copies the selection.
//! Its presses, drags and releases go through the press classifier
//! ([`mod@super::press`]).

use gpui_kit::{ClipboardItem, Context, Window};

use super::EditorView;

impl EditorView {
    /// A read-only surface without the keyboard drops its selection: the copy
    /// chord only reaches the surface that has the keyboard, so a selection
    /// left drawn elsewhere could not be copied. The caret stays where the
    /// selection ended and the text is untouched. Nothing while a drag is
    /// still selecting (its release checks again), nor in an editor that
    /// edits.
    pub(super) fn drop_unreachable_selection(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.read_only
            || self.press.dragging()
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
