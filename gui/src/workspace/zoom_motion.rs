//! Zoom as a motion (ADR-0060, amendment of 2026-12-06).
//!
//! A zoom that starts or ends moves the zoomed leaf's rectangle between
//! its cell in the arrangement and the area beside the rail. The presence
//! key [`MotionKey::Zoom`] drives it. Its frame value moves the rectangle,
//! and its content value fades the wide content in.
//!
//! One builder, [`Workspace::render_zoomed_view`], draws the zoomed view
//! at rest and in motion, always under [`ZOOM_VIEW_ID`].
//! [`Workspace::zoom_view`] says how, as a [`ZoomView`]. Rest is the
//! builder's end case: the whole area, the wide layout, opacity 1, and no
//! arrangement under it.
//!
//! While the motion runs, [`Workspace::render_tree`] draws the arrangement
//! at its true sizes, fading it out on enter and in on exit, under a cover
//! that takes the pointer. The zoomed leaf's cell in it is a blank frame
//! with ids of its own ([`Workspace::zoom_blank_id`]). The view is drawn
//! once, by the builder at the rectangle.
//!
//! The content keeps the reveal order. While the content value is 0, the
//! view is laid out at its cell size, pinned and clipped. Once it is above
//! 0, the view has its wide layout and fades in with it. A zoomed slot's
//! footer belongs to the wide content. Only the zoomed view's footer in
//! its wide layout carries the zoom segment. The arrangement's footer
//! under a moving zoom fades with the arrangement and carries none. The
//! editor takes its wide layout from the builder's flag. A slot reads the
//! draw plan's zoomed view (`DrawPlan::zoomed_view`), not the model.
//!
//! The rectangle comes from bounds as last painted: each leaf's cell, and
//! the tree's area. The drawing code records them, one frame behind, as
//! the divider cells are.
//!
//! This module draws. The rules (when the zoom snaps, which leaf moves,
//! where the rectangle starts) are in [`super::zoom_frame`], which gives
//! each frame one [`ZoomDraw`].
//!
//! [`MotionKey::Zoom`]: super::motion::MotionKey::Zoom

use std::collections::HashMap;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Bounds, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement,
    Pixels, Styled, Window, canvas, div, px,
};
use kimun_notes::logic::layout_tree::Leaf;

use super::Workspace;
use super::motion_box::MotionBox as _;
use super::tree_view::{LEAF_MARGIN, SlotPaint};
use super::zoom_frame::{self, RectStart, ZoomDraw};
use crate::theme;

/// The wrapper of the zoomed view, at rest and in motion. The view's
/// element path goes through it in both cases, so it does not change at
/// the end of a motion.
pub(crate) const ZOOM_VIEW_ID: &str = "zoom-view";

/// How the builder draws the zoomed view in one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ZoomView {
    /// Where the view sits, from the tree area's origin. `None` at rest:
    /// the view then fills the area in the layout flow, to the pixel, also
    /// on a first frame with no bounds painted yet.
    pub rect: Option<Bounds<Pixels>>,
    /// The size the view is laid out at: the cell's in the frame stage,
    /// the area's when wide.
    pub pinned: (f64, f64),
    /// The wide layout: the group alone, the side panes, and the footer's
    /// zoom segment.
    pub wide: bool,
    /// The view's opacity.
    pub opacity: f32,
}

/// What the drawing code last painted, for the zoom rectangle: each leaf's
/// cell in the arrangement, and the tree's area.
#[derive(Debug, Default)]
pub(super) struct ZoomBounds {
    cells: HashMap<Leaf, Bounds<Pixels>>,
    area: Option<Bounds<Pixels>>,
}

/// Where a zoom rectangle is this frame, and the two bounds it moves
/// between.
struct ZoomRect {
    rect: Bounds<Pixels>,
    cell: Bounds<Pixels>,
    area: Bounds<Pixels>,
}

impl Workspace {
    /// How the zoom is drawn this frame, from the draw plan that
    /// `Workspace::motion_frame` stored (`super::draw_plan`).
    pub(super) fn zoom_draw(&self) -> ZoomDraw {
        self.draw_plan.borrow().zoom()
    }

    /// The id of `leaf`'s blank cell while a zoom moves.
    pub(super) fn zoom_blank_id(leaf: Leaf) -> ElementId {
        match leaf {
            Leaf::Editor => "zoom-blank-editor".into(),
            Leaf::Slot(slot) => format!("zoom-blank-{slot:?}").into(),
        }
    }

    /// An invisible element over its parent that records the parent's
    /// bounds as `leaf`'s cell, or as the tree's area with `None`.
    pub(super) fn zoom_probe(&self, leaf: Option<Leaf>) -> impl IntoElement {
        let bounds = self.zoom_bounds.clone();
        canvas(
            move |rect, _, _| {
                let mut bounds = bounds.borrow_mut();
                match leaf {
                    Some(leaf) => {
                        bounds.cells.insert(leaf, rect);
                    }
                    None => bounds.area = Some(rect),
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// `leaf`'s cell in the arrangement while a zoom moves: an empty leaf
    /// frame with an id of its own, so the view is drawn once.
    pub(super) fn render_zoom_blank(&self, leaf: Leaf, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::current(cx);
        div()
            .id(Self::zoom_blank_id(leaf))
            .test_support()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .p(LEAF_MARGIN)
            .child(Self::leaf_surface(
                theme::panel_background(&t),
                theme::divider(&t),
            ))
            .child(self.zoom_probe(Some(leaf)))
            .into_any_element()
    }

    /// The zoom rectangle of a motion on `leaf`, `leaf`'s cell and the
    /// tree's area, the last two as last painted. A leaf with no cell yet
    /// starts from the area. `None` before the tree was painted once.
    fn zoom_rect(
        &self,
        leaf: Leaf,
        frame: f32,
        entering: bool,
        start: RectStart,
    ) -> Option<ZoomRect> {
        let bounds = self.zoom_bounds.borrow();
        let area = bounds.area?;
        let cell = bounds.cells.get(&leaf).copied().unwrap_or(area);
        Some(ZoomRect {
            rect: zoom_frame::zoom_rect(frame, entering, start, cell, area),
            cell,
            area,
        })
    }

    /// The zoomed view for this frame's stored draw, and how to draw it.
    /// At rest it fills the area in its wide layout. In motion it sits at
    /// the rectangle, which this reports with `ZoomFrame::drew`, so call it
    /// once per frame, from the render pass. It has its wide layout when
    /// `DrawPlan::zoomed_view` names its leaf, the same rule that a slot
    /// view reads. Then it shows at the content value's opacity. Else it
    /// keeps its cell size, pinned and clipped. `None` with no zoom, or in
    /// motion before the tree was painted once.
    pub(super) fn zoom_view(&self, window: &mut Window) -> Option<(Leaf, ZoomView)> {
        match self.zoom_draw() {
            ZoomDraw::Idle => None,
            ZoomDraw::Rest(leaf) => Some((
                leaf,
                ZoomView {
                    rect: None,
                    pinned: self.drawn_tree_area(window),
                    wide: true,
                    opacity: 1.0,
                },
            )),
            ZoomDraw::Moving {
                leaf,
                frame,
                content,
                entering,
                start,
            } => {
                let ZoomRect { rect, cell, area } = self.zoom_rect(leaf, frame, entering, start)?;
                self.zoom_frame.borrow_mut().drew(rect);
                let wide = self.draw_plan.borrow().zoomed_view() == Some(leaf);
                let size_of =
                    |b: Bounds<Pixels>| (f64::from(b.size.width), f64::from(b.size.height));
                let from_area = Bounds {
                    origin: gpui_kit::point(
                        rect.origin.x - area.origin.x,
                        rect.origin.y - area.origin.y,
                    ),
                    size: rect.size,
                };
                Some((
                    leaf,
                    ZoomView {
                        rect: Some(from_area),
                        pinned: if wide { size_of(area) } else { size_of(cell) },
                        wide,
                        opacity: if wide { content } else { 1.0 },
                    },
                ))
            }
        }
    }

    /// The zoomed `leaf` for `view`, always under [`ZOOM_VIEW_ID`]. A slot
    /// draws the footer under it when wide. The editor carries its own
    /// footer. Only this footer carries the zoom segment. `None` for a slot
    /// that shows no view.
    pub(super) fn render_zoomed_view(
        &self,
        leaf: Leaf,
        view: ZoomView,
        window: &mut Window,
        rem: f64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ZoomView {
            rect,
            pinned,
            wide,
            opacity,
        } = view;
        let content: AnyElement = match leaf {
            Leaf::Editor => {
                let editor = self.render_editor(pinned, wide, window, cx);
                div()
                    .flex()
                    .when(wide, |pin| pin.flex_1().min_w_0().min_h_0())
                    .when(!wide, |pin| {
                        pin.flex_none()
                            .w(px(pinned.0 as f32))
                            .h(px(pinned.1 as f32))
                    })
                    .child(editor)
                    .into_any_element()
            }
            Leaf::Slot(slot) => {
                let shown = self.layout.shown(slot)?;
                let paint = SlotPaint {
                    pinned,
                    content: 1.0,
                    pin: !wide,
                    leaving: false,
                    gone: false,
                };
                let slot = self.render_slot(slot, shown, false, paint, rem, cx);
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(div().flex().flex_1().min_h_0().child(slot))
                    .when(wide, |column| {
                        column.child(self.render_footer(false, true, window, cx))
                    })
                    .into_any_element()
            }
        };
        let wrapper = div()
            .id(ZOOM_VIEW_ID)
            .test_support()
            .flex()
            .overflow_hidden()
            .faded(opacity);
        let wrapper = match rect {
            Some(rect) => wrapper
                .absolute()
                .left(rect.origin.x)
                .top(rect.origin.y)
                .w(rect.size.width)
                .h(rect.size.height),
            None => wrapper.flex_1().min_w_0().min_h_0(),
        };
        Some(wrapper.child(content).into_any_element())
    }
}
