//! The zoom key's life in each frame (ADR-0060, amendment of 2026-12-06).
//!
//! [`ZoomFrame`] holds what the zoom motion needs from one frame to the
//! next: the leaf it moves, the shown tab, and where the rectangle starts.
//! It holds no window and draws nothing. The drawing is in
//! `super::zoom_motion`.
//!
//! `Workspace::motion_frame` asks it twice in each frame. Before the
//! presence store samples, [`ZoomFrame::before_sample`] says whether the
//! zoom key snaps alone. After the sample, [`ZoomFrame::after_sample`] gives
//! this frame's [`ZoomDraw`] and stores it. The render code reads the stored
//! value and reports the rectangle it drew with [`ZoomFrame::drew`].
//!
//! A leaf change in the middle of a motion starts the rectangle from where
//! it is on screen ([`RectStart::Captured`]). The view in it changes to the
//! new leaf at once, because a crossfade draws two views.

use gpui_kit::{Bounds, Pixels};
use kimun_notes::logic::editor_region::TabId;
use kimun_notes::logic::layout_tree::Leaf;

use super::motion::{Enter, MotionKey, Presence, Spec};
use crate::motion::Speed;

/// How the zoom is drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) enum ZoomDraw {
    /// No zoom, and no zoom motion.
    #[default]
    Idle,
    /// The zoomed leaf alone, as before the motion existed.
    Rest(Leaf),
    /// A zoom enters or leaves: `frame` and `content` from
    /// `MotionKey::Zoom`. `entering` is true while the model zooms `leaf`.
    /// `start` says where the rectangle starts.
    Moving {
        leaf: Leaf,
        frame: f32,
        content: f32,
        entering: bool,
        start: RectStart,
    },
}

/// Where the rectangle of a moving zoom starts.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) enum RectStart {
    /// The leaf's cell: the rectangle is `lerp(cell, area, frame)`.
    #[default]
    Cell,
    /// The rectangle on screen when the leaf changed, or when the motion
    /// reversed after a capture, and the frame value then.
    Captured { rect: Bounds<Pixels>, at: f32 },
}

/// The zoom key's state from one frame to the next.
#[derive(Debug, Default)]
pub(super) struct ZoomFrame {
    /// The leaf of the last frame's zoom, at rest or moving.
    leaf: Option<Leaf>,
    /// Whether the last frame's motion entered.
    entering: bool,
    /// The tab the last frame showed.
    last_tab: Option<TabId>,
    /// Where the rectangle of the current motion starts.
    start: RectStart,
    /// The rectangle the render code drew last, for a capture.
    last_drawn: Option<Bounds<Pixels>>,
    /// This frame's draw.
    draw: ZoomDraw,
}

impl ZoomFrame {
    /// The spec of `MotionKey::Zoom` for this frame: present while the
    /// model zooms a leaf.
    pub(super) fn spec(model: Option<Leaf>) -> Spec {
        Spec {
            key: MotionKey::Zoom,
            present: model.is_some(),
            speed: Speed::Standard,
            enter: Enter::AtRest,
        }
    }

    /// Before the store samples: whether the zoom key must snap alone. It
    /// snaps when the shown tab changed, or when the zoom's leaf (the
    /// model's, else the last one) is not drawn in the arrangement. An exit
    /// then has no cell to shrink into. A snap also drops the capture.
    /// Remembers the tab.
    pub(super) fn before_sample(
        &mut self,
        model: Option<Leaf>,
        tab: TabId,
        visible: impl Fn(Leaf) -> bool,
    ) -> bool {
        let tab_changed = self.last_tab.is_some_and(|last| last != tab);
        self.last_tab = Some(tab);
        let leaf = model.or(self.leaf);
        let snap = tab_changed || leaf.is_some_and(|leaf| !visible(leaf));
        if snap {
            self.start = RectStart::Cell;
            self.last_drawn = None;
        }
        snap
    }

    /// After the store sampled: this frame's draw, from the model zoom and
    /// the zoom key's presence. Stores and returns it.
    pub(super) fn after_sample(
        &mut self,
        model: Option<Leaf>,
        presence: Presence,
        visible: impl Fn(Leaf) -> bool,
    ) -> ZoomDraw {
        let Presence { frame, content } = presence;
        // The moving leaf and whether it enters, if a motion runs.
        let motion = match model {
            Some(_) if frame >= 1.0 && content >= 1.0 => None,
            Some(leaf) => Some((leaf, true)),
            None => self
                .leaf
                .filter(|leaf| (frame > 0.0 || content > 0.0) && visible(*leaf))
                .map(|leaf| (leaf, false)),
        };
        let draw = match (model, motion) {
            (_, Some((leaf, entering))) => {
                let leaf_changed = self.leaf.is_some_and(|last| last != leaf);
                let captured = matches!(self.start, RectStart::Captured { .. });
                let reversed = captured && entering != self.entering;
                if leaf_changed || reversed {
                    self.start = match self.last_drawn {
                        Some(rect) => RectStart::Captured { rect, at: frame },
                        None => RectStart::Cell,
                    };
                }
                self.leaf = Some(leaf);
                self.entering = entering;
                ZoomDraw::Moving {
                    leaf,
                    frame,
                    content,
                    entering,
                    start: self.start,
                }
            }
            (Some(leaf), None) => {
                self.rest(Some(leaf));
                ZoomDraw::Rest(leaf)
            }
            (None, None) => {
                self.rest(None);
                ZoomDraw::Idle
            }
        };
        self.draw = draw;
        draw
    }

    /// No motion: keep `leaf`, and drop the capture and the drawn
    /// rectangle.
    fn rest(&mut self, leaf: Option<Leaf>) {
        self.leaf = leaf;
        self.entering = leaf.is_some();
        self.start = RectStart::Cell;
        self.last_drawn = None;
    }

    /// This frame's draw.
    pub(super) fn draw(&self) -> ZoomDraw {
        self.draw
    }

    /// The render code reports the rectangle it drew, for a later capture.
    pub(super) fn drew(&mut self, rect: Bounds<Pixels>) {
        self.last_drawn = Some(rect);
    }
}

/// The rectangle of a moving zoom between `cell` and `area`, both as last
/// painted. From a capture, it moves from the captured rectangle to the
/// end of the motion: the area on an enter, the cell on an exit.
pub(super) fn zoom_rect(
    frame: f32,
    entering: bool,
    start: RectStart,
    cell: Bounds<Pixels>,
    area: Bounds<Pixels>,
) -> Bounds<Pixels> {
    match start {
        RectStart::Cell => lerp(cell, area, frame),
        RectStart::Captured { rect, at } => {
            let (end, target) = if entering { (area, 1.0) } else { (cell, 0.0) };
            let t = if target == at {
                1.0
            } else {
                ((frame - at) / (target - at)).clamp(0.0, 1.0)
            };
            lerp(rect, end, t)
        }
    }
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

#[cfg(test)]
mod tests {
    use gpui_kit::{point, px, size};
    use kimun_notes::logic::layout_tree::LayoutTree;
    use kimun_notes::logic::nav::DrawerView;

    use super::*;

    /// A slot leaf and two tabs, from a real tree.
    fn fixture() -> (Leaf, TabId, TabId) {
        let mut tree = LayoutTree::default_layout(DrawerView::Files);
        let slot = tree
            .view_slot(&DrawerView::Files)
            .expect("FILES has a slot");
        let one = tree.region().shown();
        let (two, _) = tree.region_mut().new_tab();
        (Leaf::Slot(slot), one, two)
    }

    fn p(frame: f32, content: f32) -> Presence {
        Presence { frame, content }
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        }
    }

    fn all(_: Leaf) -> bool {
        true
    }

    fn moving(draw: ZoomDraw) -> (Leaf, bool, RectStart) {
        match draw {
            ZoomDraw::Moving {
                leaf,
                entering,
                start,
                ..
            } => (leaf, entering, start),
            other => panic!("not moving: {other:?}"),
        }
    }

    /// A slot exit at frame 0.4 with `drawn` on screen, then the model
    /// zooms the editor.
    fn leaf_change(drawn: Bounds<Pixels>) -> (ZoomFrame, Leaf) {
        let (slot, ..) = fixture();
        let mut zoom = ZoomFrame::default();
        zoom.after_sample(Some(slot), p(1.0, 1.0), all);
        zoom.after_sample(None, p(0.4, 0.0), all);
        zoom.drew(drawn);
        zoom.after_sample(Some(Leaf::Editor), p(0.4, 0.0), all);
        (zoom, slot)
    }

    #[test]
    fn no_zoom_and_no_presence_is_idle() {
        let mut zoom = ZoomFrame::default();
        assert_eq!(zoom.after_sample(None, p(0.0, 0.0), all), ZoomDraw::Idle);
        assert_eq!(zoom.draw(), ZoomDraw::Idle);
    }

    #[test]
    fn a_zoom_at_full_presence_is_at_rest() {
        let (slot, ..) = fixture();
        let mut zoom = ZoomFrame::default();
        assert_eq!(
            zoom.after_sample(Some(slot), p(1.0, 1.0), all),
            ZoomDraw::Rest(slot)
        );
        assert_eq!(zoom.draw(), ZoomDraw::Rest(slot));
    }

    #[test]
    fn a_zoom_below_full_presence_enters() {
        let (slot, ..) = fixture();
        let mut zoom = ZoomFrame::default();
        assert_eq!(
            zoom.after_sample(Some(slot), p(0.3, 0.0), all),
            ZoomDraw::Moving {
                leaf: slot,
                frame: 0.3,
                content: 0.0,
                entering: true,
                start: RectStart::Cell,
            }
        );
    }

    #[test]
    fn an_exit_keeps_the_last_leaf() {
        let (slot, ..) = fixture();
        let mut zoom = ZoomFrame::default();
        zoom.after_sample(Some(slot), p(1.0, 1.0), all);
        let draw = zoom.after_sample(None, p(0.5, 0.0), all);
        assert_eq!(moving(draw), (slot, false, RectStart::Cell));
    }

    #[test]
    fn an_exit_whose_leaf_is_not_drawn_is_idle() {
        let (slot, ..) = fixture();
        let mut zoom = ZoomFrame::default();
        zoom.after_sample(Some(slot), p(1.0, 1.0), all);
        assert_eq!(
            zoom.after_sample(None, p(0.5, 0.0), |_| false),
            ZoomDraw::Idle
        );
        // The leaf is gone: a later frame with presence does not move it.
        assert_eq!(zoom.after_sample(None, p(0.5, 0.0), all), ZoomDraw::Idle);
    }

    #[test]
    fn a_tab_change_snaps_the_zoom() {
        let (_, one, two) = fixture();
        let mut zoom = ZoomFrame::default();
        assert!(!zoom.before_sample(None, one, all), "the first tab");
        assert!(!zoom.before_sample(None, one, all));
        assert!(zoom.before_sample(None, two, all), "another tab shows");
        assert!(!zoom.before_sample(None, two, all));
    }

    #[test]
    fn a_leaf_not_drawn_snaps_the_zoom() {
        let (slot, one, _) = fixture();
        let mut zoom = ZoomFrame::default();
        assert!(
            zoom.before_sample(Some(slot), one, |_| false),
            "the model's leaf"
        );
        zoom.after_sample(Some(slot), p(1.0, 1.0), all);
        assert!(
            zoom.before_sample(None, one, |leaf| leaf != slot),
            "the last leaf, on an exit"
        );
        assert!(!zoom.before_sample(None, one, all));
    }

    #[test]
    fn a_leaf_change_captures_the_rectangle_on_screen() {
        let drawn = rect(10.0, 20.0, 300.0, 400.0);
        let (mut zoom, _) = leaf_change(drawn);
        let captured = (
            Leaf::Editor,
            true,
            RectStart::Captured {
                rect: drawn,
                at: 0.4,
            },
        );
        assert_eq!(moving(zoom.draw()), captured);
        // The next frame keeps the capture: same leaf, same direction.
        zoom.drew(rect(5.0, 10.0, 500.0, 600.0));
        let draw = zoom.after_sample(Some(Leaf::Editor), p(0.6, 0.0), all);
        assert_eq!(moving(draw), captured);
    }

    #[test]
    fn a_reverse_after_a_leaf_change_captures_again() {
        let (mut zoom, _) = leaf_change(rect(10.0, 20.0, 300.0, 400.0));
        let again = rect(5.0, 10.0, 500.0, 600.0);
        zoom.drew(again);
        let draw = zoom.after_sample(None, p(0.5, 0.0), all);
        assert_eq!(
            moving(draw),
            (
                Leaf::Editor,
                false,
                RectStart::Captured {
                    rect: again,
                    at: 0.5
                }
            )
        );
    }

    #[test]
    fn a_plain_reverse_keeps_the_cell_rule() {
        let (slot, ..) = fixture();
        let mut zoom = ZoomFrame::default();
        zoom.after_sample(Some(slot), p(0.3, 0.0), all);
        zoom.drew(rect(10.0, 20.0, 300.0, 400.0));
        let draw = zoom.after_sample(None, p(0.3, 0.0), all);
        assert_eq!(moving(draw), (slot, false, RectStart::Cell));
    }

    #[test]
    fn a_snap_drops_the_capture() {
        let (_, one, two) = fixture();
        let (mut zoom, _) = leaf_change(rect(10.0, 20.0, 300.0, 400.0));
        zoom.before_sample(Some(Leaf::Editor), one, all);
        assert!(zoom.before_sample(Some(Leaf::Editor), two, all));
        let draw = zoom.after_sample(Some(Leaf::Editor), p(0.5, 0.0), all);
        assert_eq!(moving(draw), (Leaf::Editor, true, RectStart::Cell));
    }

    #[test]
    fn rest_drops_the_capture() {
        let (mut zoom, _) = leaf_change(rect(10.0, 20.0, 300.0, 400.0));
        assert_eq!(
            zoom.after_sample(Some(Leaf::Editor), p(1.0, 1.0), all),
            ZoomDraw::Rest(Leaf::Editor)
        );
        let draw = zoom.after_sample(None, p(0.6, 0.5), all);
        assert_eq!(moving(draw), (Leaf::Editor, false, RectStart::Cell));
        // Rest dropped the drawn rectangle too: a leaf change before the
        // next report has nothing to capture.
        let (slot, ..) = fixture();
        let draw = zoom.after_sample(Some(slot), p(0.6, 0.5), all);
        assert_eq!(moving(draw), (slot, true, RectStart::Cell));
    }

    #[test]
    fn a_leaf_change_with_nothing_drawn_uses_the_cell() {
        let (slot, ..) = fixture();
        let mut zoom = ZoomFrame::default();
        zoom.after_sample(Some(slot), p(1.0, 1.0), all);
        zoom.after_sample(None, p(0.4, 0.0), all);
        let draw = zoom.after_sample(Some(Leaf::Editor), p(0.4, 0.0), all);
        assert_eq!(moving(draw), (Leaf::Editor, true, RectStart::Cell));
    }

    #[test]
    fn a_leaf_change_at_rest_stays_at_rest() {
        let (slot, ..) = fixture();
        let mut zoom = ZoomFrame::default();
        zoom.after_sample(Some(slot), p(1.0, 1.0), all);
        assert_eq!(
            zoom.after_sample(Some(Leaf::Editor), p(1.0, 1.0), all),
            ZoomDraw::Rest(Leaf::Editor)
        );
        let draw = zoom.after_sample(None, p(0.9, 0.5), all);
        assert_eq!(moving(draw), (Leaf::Editor, false, RectStart::Cell));
    }

    #[test]
    fn zoom_rect_follows_the_cell_rule() {
        let cell = rect(0.0, 0.0, 200.0, 400.0);
        let area = rect(0.0, 0.0, 1000.0, 800.0);
        for entering in [true, false] {
            let at = |frame| zoom_rect(frame, entering, RectStart::Cell, cell, area);
            assert_eq!(at(0.0), cell);
            assert_eq!(at(1.0), area);
            assert_eq!(at(0.5), rect(0.0, 0.0, 600.0, 600.0));
        }
    }

    #[test]
    fn zoom_rect_moves_from_a_capture_to_the_end() {
        let cell = rect(0.0, 0.0, 200.0, 400.0);
        let area = rect(0.0, 0.0, 1000.0, 800.0);
        let shown = rect(100.0, 100.0, 400.0, 400.0);
        let near = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
            let d = |x: Pixels, y: Pixels| (f32::from(x) - f32::from(y)).abs() < 0.01;
            d(a.origin.x, b.origin.x)
                && d(a.origin.y, b.origin.y)
                && d(a.size.width, b.size.width)
                && d(a.size.height, b.size.height)
        };
        let start = RectStart::Captured {
            rect: shown,
            at: 0.4,
        };
        // An enter ends on the area at 1.
        let enter = |frame| zoom_rect(frame, true, start, cell, area);
        assert!(near(enter(0.4), shown));
        assert!(near(enter(1.0), area));
        assert!(near(enter(0.7), lerp(shown, area, 0.5)), "{:?}", enter(0.7));
        // An exit ends on the cell at 0.
        let exit = |frame| zoom_rect(frame, false, start, cell, area);
        assert!(near(exit(0.4), shown));
        assert!(near(exit(0.0), cell));
        assert!(near(exit(0.2), lerp(shown, cell, 0.5)), "{:?}", exit(0.2));
        // A capture at the target is already at the end.
        let done = RectStart::Captured {
            rect: shown,
            at: 1.0,
        };
        assert!(near(zoom_rect(1.0, true, done, cell, area), area));
    }
}
