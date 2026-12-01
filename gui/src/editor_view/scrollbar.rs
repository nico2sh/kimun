//! The editor's scrollbar: the kit's overlay scrollbar over a pane that
//! paints its own rows.
//!
//! The editor has no GPUI scroll area. Its viewport is the shared editor's
//! (a top visual line over the laid-out note), so [`EditorScrollbar`] speaks
//! the kit's [`ScrollbarHandle`] in those terms: one visual line is one line
//! height. Each frame the element records where the viewport sits. A drag
//! or a press on the track leaves a pending top line, which the next frame
//! hands to the editor before it lays out, the way a wheel notch does.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::scroll::ScrollbarHandle;
use gpui_kit::{Bounds, Pixels, Point, Size, point, px, size};
use kimun_notes::logic::editor::display::ScrollExtent;

#[derive(Debug, Default)]
struct Frame {
    /// The pane the scrollbar lies over, in window coordinates.
    pane: Bounds<Pixels>,
    line_height: Pixels,
    extent: ScrollExtent,
    /// The top line a scrollbar gesture asked for, not yet laid out.
    pending: Option<usize>,
}

/// The editor's side of the kit scrollbar. Cheap to clone: the clones share
/// one frame.
#[derive(Debug, Clone, Default)]
pub(crate) struct EditorScrollbar(Rc<RefCell<Frame>>);

impl EditorScrollbar {
    /// Where the viewport sits this frame: over `pane`, with lines
    /// `line_height` tall.
    pub(crate) fn record(&self, pane: Bounds<Pixels>, line_height: Pixels, extent: ScrollExtent) {
        let mut frame = self.0.borrow_mut();
        frame.pane = pane;
        frame.line_height = line_height;
        frame.extent = extent;
    }

    /// The top line a scrollbar gesture asked for since the last frame.
    pub(crate) fn take_pending(&self) -> Option<usize> {
        self.0.borrow_mut().pending.take()
    }
}

impl Frame {
    /// The furthest the view scrolls: the last line on the bottom row.
    fn max_top(&self) -> usize {
        self.extent.lines.saturating_sub(self.extent.rows)
    }
}

impl ScrollbarHandle for EditorScrollbar {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.borrow().pane
    }

    fn offset(&self) -> Point<Pixels> {
        let frame = self.0.borrow();
        let top = frame.pending.unwrap_or(frame.extent.top);
        point(px(0.), -(frame.line_height * top as f32))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let mut frame = self.0.borrow_mut();
        if frame.line_height <= px(0.) {
            return;
        }
        let top = (-offset.y / frame.line_height).round().max(0.) as usize;
        frame.pending = Some(top.min(frame.max_top()));
    }

    fn content_size(&self) -> Size<Pixels> {
        let frame = self.0.borrow();
        size(
            frame.pane.size.width,
            frame.pane.size.height + frame.line_height * frame.max_top() as f32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(top: usize, rows: usize, lines: usize) -> EditorScrollbar {
        let bar = EditorScrollbar::default();
        let pane = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(220.)));
        bar.record(pane, px(20.), ScrollExtent { top, rows, lines });
        bar
    }

    #[test]
    fn the_offset_is_the_top_line_in_line_heights() {
        let bar = bar(7, 10, 100);
        assert_eq!(bar.offset(), point(px(0.), px(-140.)));
        // The scroll range is the lines past the last screenful.
        assert_eq!(bar.content_size(), size(px(300.), px(220. + 90. * 20.)));
    }

    #[test]
    fn a_gesture_asks_for_the_nearest_line_within_the_note() {
        let bar = bar(0, 10, 100);
        bar.set_offset(point(px(0.), px(-409.)));
        assert_eq!(bar.offset(), point(px(0.), px(-400.)), "shown at once");
        assert_eq!(bar.take_pending(), Some(20));
        assert_eq!(bar.take_pending(), None, "taken once");
        bar.set_offset(point(px(0.), px(-1e6)));
        assert_eq!(
            bar.take_pending(),
            Some(90),
            "the last line on the bottom row"
        );
        bar.set_offset(point(px(0.), px(50.)));
        assert_eq!(bar.take_pending(), Some(0));
    }

    #[test]
    fn a_note_that_fits_has_nothing_to_scroll() {
        let bar = bar(0, 10, 4);
        assert_eq!(bar.content_size().height, px(220.));
        bar.set_offset(point(px(0.), px(-100.)));
        assert_eq!(bar.take_pending(), Some(0));
    }
}
