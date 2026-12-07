//! How each leaf is drawn in one frame (ADR-0060).
//!
//! [`DrawPlan`] is a plain value with no window. `Workspace::motion_frame`
//! builds it once per frame, after the zoom frame, from this frame's
//! [`ZoomDraw`] and one [`LeafFacts`] per leaf. It stores the plan, and the
//! render code reads it in place of separate checks. Commands, focus and
//! fit read the layout model, never the plan.
//!
//! A leaf is in one of five states ([`LeafDraw`]): absent, in the frame,
//! leaving (a slot whose frame closes), the zoom's blank cell, or zoomed.
//! A new widget whose drawing depends on several facts adds a state here,
//! not a new check in the render code.

use std::collections::HashMap;

use kimun_notes::logic::layout_tree::{Leaf, TreeShape};

use super::zoom_frame::ZoomDraw;

/// How one leaf is drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeafDraw {
    /// Not drawn.
    Absent,
    /// Drawn in the arrangement.
    InFrame,
    /// A slot that left the model and is drawn while its frame closes.
    Leaving,
    /// The zoomed leaf's cell in the arrangement while a zoom moves.
    ZoomBlank,
    /// Drawn by the zoomed-view builder at rest.
    Zoomed,
}

/// What the plan needs to know about one leaf, read from the model and
/// the presence store.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct LeafFacts {
    /// The model draws it (`Workspace::leaf_drawn`).
    pub drawn: bool,
    /// The window has no room for it (`Workspace::collapsed`).
    pub collapsed: bool,
    /// The slot's presence frame value. 1 for the editor.
    pub frame: f32,
    /// A `SlotSnapshot` is remembered for the slot. False for the editor.
    pub remembered: bool,
}

/// How each leaf is drawn this frame, and the zoom.
#[derive(Debug, Clone, Default)]
pub(super) struct DrawPlan {
    zoom: ZoomDraw,
    leaves: HashMap<Leaf, LeafDraw>,
}

impl DrawPlan {
    /// The plan for this frame's `zoom` and the facts of each leaf.
    pub(super) fn build(
        zoom: ZoomDraw,
        leaves: impl IntoIterator<Item = (Leaf, LeafFacts)>,
    ) -> Self {
        let leaves = leaves
            .into_iter()
            .map(|(leaf, facts)| (leaf, leaf_draw(zoom, leaf, facts)))
            .collect();
        Self { zoom, leaves }
    }

    /// How `leaf` is drawn. `Absent` for a leaf the plan does not hold.
    pub(super) fn leaf(&self, leaf: Leaf) -> LeafDraw {
        self.leaves.get(&leaf).copied().unwrap_or(LeafDraw::Absent)
    }

    /// This frame's zoom.
    pub(super) fn zoom(&self) -> ZoomDraw {
        self.zoom
    }

    /// The leaf drawn as the zoomed view in its wide layout: at rest, or
    /// in motion once the content value is above 0.
    pub(super) fn zoomed_view(&self) -> Option<Leaf> {
        match self.zoom {
            ZoomDraw::Rest(leaf) => Some(leaf),
            ZoomDraw::Moving { leaf, content, .. } if content > 0.0 => Some(leaf),
            _ => None,
        }
    }

    /// Whether any leaf of `shape` is in the frame: `InFrame` or
    /// `ZoomBlank`. These leaves keep their room once every motion ended.
    pub(super) fn shape_in_frame(&self, shape: &TreeShape) -> bool {
        self.any_leaf(shape, &|draw| {
            matches!(draw, LeafDraw::InFrame | LeafDraw::ZoomBlank)
        })
    }

    /// Whether any leaf of `shape` is drawn in the arrangement: `InFrame`,
    /// `ZoomBlank` or `Leaving`.
    pub(super) fn shape_present(&self, shape: &TreeShape) -> bool {
        self.any_leaf(shape, &|draw| {
            matches!(
                draw,
                LeafDraw::InFrame | LeafDraw::ZoomBlank | LeafDraw::Leaving
            )
        })
    }

    /// Whether any leaf of `shape` has a state that `wanted` accepts.
    fn any_leaf(&self, shape: &TreeShape, wanted: &impl Fn(LeafDraw) -> bool) -> bool {
        match shape {
            TreeShape::Leaf(leaf) => wanted(self.leaf(*leaf)),
            TreeShape::Split { children, .. } => children
                .iter()
                .any(|(_, child)| self.any_leaf(child, wanted)),
        }
    }
}

/// How `leaf` is drawn with `zoom`. At rest in a zoom, the arrangement is
/// not drawn: only the zoomed leaf. Otherwise a leaf that is drawn and not
/// collapsed is in the frame, or blank if a zoom moves it. A slot that is
/// remembered and still has some frame is leaving.
fn leaf_draw(zoom: ZoomDraw, leaf: Leaf, facts: LeafFacts) -> LeafDraw {
    let LeafFacts {
        drawn,
        collapsed,
        frame,
        remembered,
    } = facts;
    match zoom {
        ZoomDraw::Rest(zoomed) if leaf == zoomed && drawn => LeafDraw::Zoomed,
        ZoomDraw::Rest(_) => LeafDraw::Absent,
        ZoomDraw::Idle | ZoomDraw::Moving { .. } => {
            let moved = matches!(zoom, ZoomDraw::Moving { leaf: zoomed, .. } if zoomed == leaf);
            if drawn && !collapsed {
                if moved {
                    LeafDraw::ZoomBlank
                } else {
                    LeafDraw::InFrame
                }
            } else if matches!(leaf, Leaf::Slot(_)) && remembered && frame > 0.0 {
                LeafDraw::Leaving
            } else {
                LeafDraw::Absent
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use kimun_notes::logic::layout_tree::{Axis, LayoutTree};
    use kimun_notes::logic::nav::DrawerView;

    use super::super::zoom_frame::RectStart;
    use super::*;

    /// The default layout's two slots, left and right of the editor.
    fn slots() -> (Leaf, Leaf) {
        let tree = LayoutTree::default_layout(DrawerView::Files);
        let slots = tree.slots();
        (Leaf::Slot(slots[0]), Leaf::Slot(slots[1]))
    }

    /// Drawn, not collapsed, whole.
    fn shown() -> LeafFacts {
        LeafFacts {
            drawn: true,
            collapsed: false,
            frame: 1.0,
            remembered: true,
        }
    }

    /// Hidden in the model, its frame at `frame`.
    fn hidden(frame: f32) -> LeafFacts {
        LeafFacts {
            drawn: false,
            frame,
            ..shown()
        }
    }

    fn editor() -> LeafFacts {
        LeafFacts {
            remembered: false,
            ..shown()
        }
    }

    fn moving(leaf: Leaf, content: f32) -> ZoomDraw {
        ZoomDraw::Moving {
            leaf,
            frame: 0.5,
            content,
            entering: true,
            start: RectStart::Cell,
        }
    }

    #[test]
    fn idle_draws_the_visible_leaves_in_the_frame() {
        let (left, right) = slots();
        let plan = DrawPlan::build(
            ZoomDraw::Idle,
            [(left, shown()), (right, shown()), (Leaf::Editor, editor())],
        );
        for leaf in [left, right, Leaf::Editor] {
            assert_eq!(plan.leaf(leaf), LeafDraw::InFrame, "{leaf:?}");
        }
        assert_eq!(plan.zoom(), ZoomDraw::Idle);
        assert_eq!(plan.zoomed_view(), None);
    }

    #[test]
    fn a_collapsed_leaf_is_absent() {
        let (left, _) = slots();
        let collapsed = LeafFacts {
            collapsed: true,
            frame: 0.0,
            ..shown()
        };
        let plan = DrawPlan::build(ZoomDraw::Idle, [(left, collapsed)]);
        assert_eq!(plan.leaf(left), LeafDraw::Absent);
    }

    #[test]
    fn a_hidden_slot_with_a_closing_frame_is_leaving() {
        let (left, _) = slots();
        let plan = DrawPlan::build(ZoomDraw::Idle, [(left, hidden(0.4))]);
        assert_eq!(plan.leaf(left), LeafDraw::Leaving);
        // Nothing remembered: it never drew, so it cannot leave.
        let never = LeafFacts {
            remembered: false,
            ..hidden(0.4)
        };
        let plan = DrawPlan::build(ZoomDraw::Idle, [(left, never)]);
        assert_eq!(plan.leaf(left), LeafDraw::Absent);
    }

    #[test]
    fn a_hidden_slot_at_frame_zero_is_absent() {
        let (left, _) = slots();
        let plan = DrawPlan::build(ZoomDraw::Idle, [(left, hidden(0.0))]);
        assert_eq!(plan.leaf(left), LeafDraw::Absent);
    }

    #[test]
    fn the_editor_is_never_leaving() {
        let gone = LeafFacts {
            remembered: true,
            ..hidden(0.5)
        };
        let plan = DrawPlan::build(ZoomDraw::Idle, [(Leaf::Editor, gone)]);
        assert_eq!(plan.leaf(Leaf::Editor), LeafDraw::Absent);
    }

    #[test]
    fn rest_draws_the_zoomed_leaf_alone() {
        let (left, right) = slots();
        let plan = DrawPlan::build(
            ZoomDraw::Rest(left),
            [(left, shown()), (right, shown()), (Leaf::Editor, editor())],
        );
        assert_eq!(plan.leaf(left), LeafDraw::Zoomed);
        assert_eq!(plan.leaf(right), LeafDraw::Absent);
        assert_eq!(plan.leaf(Leaf::Editor), LeafDraw::Absent);
        // A zoomed leaf the model does not draw is absent too.
        let plan = DrawPlan::build(ZoomDraw::Rest(left), [(left, hidden(1.0))]);
        assert_eq!(plan.leaf(left), LeafDraw::Absent);
    }

    #[test]
    fn a_moving_zoom_blanks_its_cell_and_keeps_the_arrangement() {
        let (left, right) = slots();
        let plan = DrawPlan::build(
            moving(left, 0.0),
            [(left, shown()), (right, shown()), (Leaf::Editor, editor())],
        );
        assert_eq!(plan.leaf(left), LeafDraw::ZoomBlank);
        assert_eq!(plan.leaf(right), LeafDraw::InFrame);
        assert_eq!(plan.leaf(Leaf::Editor), LeafDraw::InFrame);
    }

    #[test]
    fn a_hidden_slot_during_a_moving_zoom_is_leaving() {
        let (left, right) = slots();
        let plan = DrawPlan::build(
            moving(Leaf::Editor, 0.5),
            [
                (left, shown()),
                (right, hidden(0.3)),
                (Leaf::Editor, editor()),
            ],
        );
        assert_eq!(plan.leaf(right), LeafDraw::Leaving);
        assert_eq!(plan.leaf(Leaf::Editor), LeafDraw::ZoomBlank);
    }

    #[test]
    fn zoomed_view_follows_the_content_stage() {
        let (left, _) = slots();
        let at = |zoom| DrawPlan::build(zoom, [(left, shown())]).zoomed_view();
        assert_eq!(at(moving(left, 0.0)), None, "the frame stage");
        assert_eq!(at(moving(left, 0.1)), Some(left), "the content stage");
        assert_eq!(at(ZoomDraw::Rest(left)), Some(left));
        assert_eq!(at(ZoomDraw::Idle), None);
    }

    #[test]
    fn shape_in_frame_and_shape_present_walk_the_shape() {
        let (left, right) = slots();
        let plan = DrawPlan::build(ZoomDraw::Idle, [(left, hidden(0.5)), (right, hidden(0.0))]);
        let split = TreeShape::Split {
            axis: Axis::Vertical,
            children: vec![(0.5, TreeShape::Leaf(left)), (0.5, TreeShape::Leaf(right))],
        };
        assert!(plan.shape_present(&split), "the leaving child is present");
        assert!(!plan.shape_in_frame(&split), "but not in the frame");
        assert!(!plan.shape_present(&TreeShape::Leaf(right)));
        // A blank cell counts as in the frame.
        let plan = DrawPlan::build(moving(left, 0.0), [(left, shown())]);
        assert!(plan.shape_in_frame(&TreeShape::Leaf(left)));
    }

    #[test]
    fn an_unknown_leaf_is_absent() {
        let (left, right) = slots();
        let plan = DrawPlan::build(ZoomDraw::Idle, [(left, shown())]);
        assert_eq!(plan.leaf(right), LeafDraw::Absent);
        assert_eq!(DrawPlan::default().leaf(Leaf::Editor), LeafDraw::Absent);
    }
}
