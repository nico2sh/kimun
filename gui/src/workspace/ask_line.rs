//! A line of an Ask answer that the mouse can select ([`SelectableLine`]).
//!
//! The kit's window text selection (drag, double-click for a word,
//! triple-click for the line, Ctrl+C or Cmd+C to copy) works over any
//! element that registers its laid-out text with it. The kit's own
//! `SelectableText` cannot be used here: it draws a bare `StyledText`, and
//! an answer line with citations is an `InteractiveText`, so a click on
//! `[n]` opens that source. This element wraps the line as it is drawn
//! today and takes part in the selection beside it, as `SelectableText`
//! does.
//!
//! Each line is its own participant. The kit orders the participants of a
//! window by their document order and joins what each one copies with a
//! newline, so a drag over several lines copies them as lines.

use std::ops::Range;

use gpui_kit::base::{TextSelectionHandle, TextSelectionRegistration, TextSelectionRun};
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, LayoutId, Pixels, Point, SharedString, StyledText, Subscription,
    TextLayout, Window, fill,
};

/// One answer line that takes part in the window's text selection.
pub(crate) struct SelectableLine {
    id: ElementId,
    text: SharedString,
    layout: TextLayout,
    order: u64,
    selection: Hsla,
    line: AnyElement,
}

impl SelectableLine {
    /// The line `styled` draws, made selectable: `text` is its text, as the
    /// copy gives it. `draw` turns `styled` into the element the line shows
    /// (the text itself, or the text with its citations clickable). `order`
    /// places the line among every selectable line of the window, top to
    /// bottom. `selection` fills what is selected.
    pub(crate) fn new(
        id: impl Into<ElementId>,
        text: SharedString,
        styled: StyledText,
        order: u64,
        selection: Hsla,
        draw: impl FnOnce(StyledText) -> AnyElement,
    ) -> Self {
        let layout = styled.layout().clone();
        Self {
            id: id.into(),
            text,
            layout,
            order,
            selection,
            line: draw(styled),
        }
    }
}

/// What a line keeps between frames: its participant, and the subscription
/// that repaints the window when a drag changes what is selected (a drag
/// has no frame of its own).
struct Participant {
    handle: TextSelectionHandle,
    _refresh: Subscription,
}

impl Element for SelectableLine {
    type RequestLayoutState = TextSelectionHandle;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let handle = window.with_element_state(
            global_id.expect("a selectable line has an element id"),
            |kept: Option<Participant>, window| {
                let kept = kept.unwrap_or_else(|| {
                    let handle = TextSelectionHandle::new(self.text.to_string(), cx);
                    let refresh = handle.refresh_window_on_change(window, cx);
                    Participant {
                        handle,
                        _refresh: refresh,
                    }
                });
                (kept.handle.clone(), kept)
            },
        );
        (self.line.request_layout(window, cx), handle)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        handle: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.line.prepaint(window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let registration = TextSelectionRegistration::new(hitbox.clone(), bounds)
            .with_document_order(self.order)
            .with_text_bounds(vec![bounds])
            .with_rendered_element(handle, window, cx);
        handle.register(registration, window, cx);
        hitbox
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        handle: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let run = TextSelectionRun::new(self.text.clone(), self.layout.clone(), bounds)
            .with_document_order(self.order);
        let projection = handle.update_runs(&[run], cx);
        for range in projection.ranges().iter().flatten() {
            paint_selection(&self.layout, range.clone(), self.selection, window);
        }
        self.line.paint(window, cx);
    }
}

/// Fill `range` of the laid-out text: one box per visual line it covers.
fn paint_selection(layout: &TextLayout, range: Range<usize>, color: Hsla, window: &mut Window) {
    let (Some(start), Some(end)) = (
        layout.position_for_index(range.start),
        layout.position_for_index(range.end),
    ) else {
        return;
    };
    for bounds in selection_boxes(start, end, layout.bounds(), layout.line_height()) {
        window.paint_quad(fill(bounds, color));
    }
}

/// The boxes that cover the text from `start` to `end` (the top-left
/// corners of their characters) in a text box `text`: the rest of the first
/// line, any whole lines between, and the start of the last line.
fn selection_boxes(
    start: Point<Pixels>,
    end: Point<Pixels>,
    text: Bounds<Pixels>,
    line_height: Pixels,
) -> Vec<Bounds<Pixels>> {
    if start.y == end.y {
        return vec![Bounds::from_corners(
            start,
            Point::new(end.x, end.y + line_height),
        )];
    }
    let mut boxes = vec![Bounds::from_corners(
        start,
        Point::new(text.right(), start.y + line_height),
    )];
    if end.y > start.y + line_height {
        boxes.push(Bounds::from_corners(
            Point::new(text.left(), start.y + line_height),
            Point::new(text.right(), end.y),
        ));
    }
    boxes.push(Bounds::from_corners(
        Point::new(text.left(), end.y),
        Point::new(end.x, end.y + line_height),
    ));
    boxes
}

#[cfg(test)]
mod tests {
    use gpui_kit::{point, px, size};

    use super::*;

    #[test]
    fn a_selection_on_one_line_is_one_box() {
        let text = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(60.)));
        let boxes = selection_boxes(
            point(px(10.), px(20.)),
            point(px(50.), px(20.)),
            text,
            px(20.),
        );
        assert_eq!(
            boxes,
            vec![Bounds::from_corners(
                point(px(10.), px(20.)),
                point(px(50.), px(40.))
            )]
        );
    }

    #[test]
    fn a_selection_over_wrapped_lines_covers_the_middle_whole() {
        let text = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(60.)));
        let boxes = selection_boxes(
            point(px(10.), px(0.)),
            point(px(50.), px(40.)),
            text,
            px(20.),
        );
        assert_eq!(
            boxes,
            vec![
                Bounds::from_corners(point(px(10.), px(0.)), point(px(200.), px(20.))),
                Bounds::from_corners(point(px(0.), px(20.)), point(px(200.), px(40.))),
                Bounds::from_corners(point(px(0.), px(40.)), point(px(50.), px(60.))),
            ]
        );
    }
}
