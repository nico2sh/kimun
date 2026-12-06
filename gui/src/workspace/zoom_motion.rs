//! Zoom as a motion (ADR-0060, amendment of 2026-12-06).
//!
//! A zoom that starts or ends moves the zoomed leaf's rectangle between
//! its cell in the arrangement and the area beside the rail. The presence
//! key [`MotionKey::Zoom`] drives it. Its frame value moves the rectangle,
//! and its content value fades the wide content in.
//!
//! While the motion runs, [`Workspace::render_tree`] draws the arrangement
//! at its true sizes, fading it out on enter and in on exit, under a cover
//! that takes the pointer. The zoomed leaf's cell in it is a blank frame
//! with ids of its own ([`Workspace::zoom_blank_id`]). The view is drawn
//! once, in a layer at the rectangle.
//!
//! The content keeps the reveal order. While the content value is 0, the
//! view is laid out at its cell size, pinned and clipped. Once it is above
//! 0, the view has its wide layout and fades in with it. A zoomed slot's
//! footer belongs to the wide content. Views that pick their layout by
//! zoom read [`Workspace::zoom_as_drawn`], not the model.
//!
//! The rectangle comes from bounds as last painted: each leaf's cell, and
//! the tree's area. The drawing code records them, one frame behind, as
//! the divider cells are.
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
use super::motion::{MotionKey, ZoomSnapshot};
use super::motion_box::MotionBox as _;
use super::tree_view::{LEAF_MARGIN, SlotPaint};
use crate::theme;

/// The layer that draws the zoomed view while a zoom moves.
pub(crate) const ZOOM_LAYER_ID: &str = "zoom-layer";

/// How the zoom is drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ZoomDraw {
    /// No zoom, and no zoom motion.
    Idle,
    /// The zoomed leaf alone, as before the motion existed.
    Rest(Leaf),
    /// A zoom enters or leaves: `frame` and `content` from
    /// `MotionKey::Zoom`.
    Moving {
        leaf: Leaf,
        frame: f32,
        content: f32,
    },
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

/// `from` moved `t` of the way to `to`.
fn lerp(from: Bounds<Pixels>, to: Bounds<Pixels>, t: f32) -> Bounds<Pixels> {
    let mix = |a: Pixels, b: Pixels| a + (b - a) * t;
    Bounds {
        origin: gpui_kit::point(
            mix(from.origin.x, to.origin.x),
            mix(from.origin.y, to.origin.y),
        ),
        size: gpui_kit::size(
            mix(from.size.width, to.size.width),
            mix(from.size.height, to.size.height),
        ),
    }
}

impl Workspace {
    /// How the zoom is drawn this frame, from the model and the zoom key.
    /// An exit moves only while its leaf is still drawn in the arrangement:
    /// otherwise the key snapped (`Workspace::motion_frame`).
    pub(super) fn zoom_draw(&self) -> ZoomDraw {
        let motion = self.motion.borrow();
        let p = motion.presence(MotionKey::Zoom);
        match self.layout.zoomed() {
            Some(leaf) if p.frame >= 1.0 && p.content >= 1.0 => ZoomDraw::Rest(leaf),
            Some(leaf) => ZoomDraw::Moving {
                leaf,
                frame: p.frame,
                content: p.content,
            },
            None => match motion.recall::<ZoomSnapshot>(MotionKey::Zoom) {
                Some(ZoomSnapshot { leaf })
                    if (p.frame > 0.0 || p.content > 0.0) && self.arrangement_visible(leaf) =>
                {
                    ZoomDraw::Moving {
                        leaf,
                        frame: p.frame,
                        content: p.content,
                    }
                }
                _ => ZoomDraw::Idle,
            },
        }
    }

    /// The leaf the drawing code treats as zoomed: the zoom's leaf while
    /// its content value is above 0. Views pick their layout by it.
    pub(super) fn zoom_as_drawn(&self) -> Option<Leaf> {
        match self.zoom_draw() {
            ZoomDraw::Rest(leaf) => Some(leaf),
            ZoomDraw::Moving { leaf, content, .. } if content > 0.0 => Some(leaf),
            _ => None,
        }
    }

    /// The id of `leaf`'s blank cell while a zoom moves.
    pub(super) fn zoom_blank_id(leaf: Leaf) -> ElementId {
        match leaf {
            Leaf::Editor => "zoom-blank-editor".into(),
            Leaf::Slot(slot) => format!("zoom-blank-{slot:?}").into(),
        }
    }

    /// Whether `leaf` is drawn in this frame's layout pass. At rest in a
    /// zoom, only the zoomed leaf. Otherwise, also while a zoom moves, the
    /// leaves of the arrangement.
    pub(super) fn leaf_in_frame(&self, leaf: Leaf) -> bool {
        match self.zoom_draw() {
            ZoomDraw::Rest(zoomed) => leaf == zoomed && self.leaf_drawn(leaf),
            ZoomDraw::Idle | ZoomDraw::Moving { .. } => self.arrangement_visible(leaf),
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

    /// The zoom rectangle for `leaf` at `frame`, `leaf`'s cell and the
    /// tree's area, the last two as last painted. A leaf with no cell yet
    /// starts from the area. `None` before the tree was painted once.
    fn zoom_rect(&self, leaf: Leaf, frame: f32) -> Option<ZoomRect> {
        let bounds = self.zoom_bounds.borrow();
        let area = bounds.area?;
        let cell = bounds.cells.get(&leaf).copied().unwrap_or(area);
        Some(ZoomRect {
            rect: lerp(cell, area, frame),
            cell,
            area,
        })
    }

    /// The layer over the arrangement while a zoom moves: the view at the
    /// rectangle. With content at 0 the view keeps its cell size, pinned
    /// and clipped. Above 0 it has its wide layout at that opacity, and a
    /// zoomed slot has the footer under it.
    pub(super) fn render_zoom_layer(
        &self,
        leaf: Leaf,
        frame: f32,
        content: f32,
        window: &mut Window,
        rem: f64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ZoomRect { rect, cell, area } = self.zoom_rect(leaf, frame)?;
        let wide = content > 0.0;
        let size_of = |b: Bounds<Pixels>| (f64::from(b.size.width), f64::from(b.size.height));
        let pinned = if wide { size_of(area) } else { size_of(cell) };
        let view: AnyElement = match leaf {
            Leaf::Editor => {
                let editor = self.render_editor(pinned, window, cx);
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
                        column.child(self.render_footer(false, window, cx))
                    })
                    .into_any_element()
            }
        };
        Some(
            div()
                .id(ZOOM_LAYER_ID)
                .test_support()
                .absolute()
                .left(rect.origin.x - area.origin.x)
                .top(rect.origin.y - area.origin.y)
                .w(rect.size.width)
                .h(rect.size.height)
                .flex()
                .overflow_hidden()
                .faded(if wide { content } else { 1.0 })
                .child(view)
                .into_any_element(),
        )
    }
}
