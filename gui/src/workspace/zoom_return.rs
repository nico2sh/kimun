//! The way back to a zoomed ASK (ADR-0053, amendment of 2026-12-06).
//!
//! An open in the editor ends a zoom on ASK. The workspace then keeps a
//! [`ZoomReturn`] record, and the footer shows a `Back to Ask` button in
//! the place of the zoom restore button. A click zooms ASK again.
//!
//! One place sets the record: [`Workspace::end_zoom_for_editor`]. Every
//! zoom end that comes from the keyboard going to the editor region calls
//! it. That is a note open, a picker open, a search result open and the
//! `FocusEditor` command alike. [`Workspace::settle_zoom_return`] runs on
//! each frame and clears the record when it no longer holds. The record is
//! session only.

use gpui_kit::{Context, Window};
use kimun_notes::logic::editor_region::TabId;
use kimun_notes::logic::layout_tree::{Axis, Focus, Leaf, SlotId, TreeShape};
use kimun_notes::logic::nav::DrawerView;

use super::Workspace;

/// Session only. Set when the keyboard went to the editor region and that
/// ended a zoom on ASK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ZoomReturn {
    /// ASK's slot when the zoom ended.
    slot: SlotId,
    /// The tab shown right after the open. The open can switch tabs.
    tab: TabId,
    /// The drawn slots, in reading order, right after the open.
    drawn: Vec<SlotId>,
    /// The tree's shape without weights, right after the open.
    skeleton: Skeleton,
}

/// A [`TreeShape`] without its weights. It tells a slot move from a resize:
/// a divider drag changes only the weights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Skeleton {
    Leaf(Leaf),
    Split(Axis, Vec<Skeleton>),
}

/// The skeleton of `shape`.
pub(super) fn skeleton(shape: &TreeShape) -> Skeleton {
    match shape {
        TreeShape::Leaf(leaf) => Skeleton::Leaf(*leaf),
        TreeShape::Split { axis, children } => Skeleton::Split(
            *axis,
            children.iter().map(|(_, child)| skeleton(child)).collect(),
        ),
    }
}

impl Workspace {
    /// End the zoom because the keyboard goes to the editor region. If ASK
    /// was the zoomed leaf, record a [`ZoomReturn`]. Call it after any tab
    /// switch that the open makes, so the record holds the tab that the
    /// open shows.
    pub(super) fn end_zoom_for_editor(&mut self) {
        let zoomed = self.layout.zoomed();
        self.layout.zoom(None);
        if let Some(Leaf::Slot(slot)) = zoomed
            && self.layout.view_slot(&DrawerView::Ask) == Some(slot)
        {
            self.zoom_return = Some(self.zoom_return_now(slot));
        }
    }

    /// The record for ASK in `slot`, as the layout is now.
    fn zoom_return_now(&self, slot: SlotId) -> ZoomReturn {
        ZoomReturn {
            slot,
            tab: self.layout.region().shown(),
            drawn: self.drawn_slots(),
            skeleton: skeleton(&self.layout.shape()),
        }
    }

    /// The drawn slots in reading order. A slot that collapsed in a small
    /// window still counts: a resize does not open or close a slot.
    pub(super) fn drawn_slots(&self) -> Vec<SlotId> {
        self.layout
            .slots()
            .into_iter()
            .filter(|slot| self.slot_drawn(*slot))
            .collect()
    }

    /// Clear `zoom_return` when it no longer holds: a zoom is on, ASK
    /// moved or is hidden, another tab shows, or a slot opened, closed or
    /// moved.
    pub(super) fn settle_zoom_return(&mut self) {
        let Some(back) = &self.zoom_return else {
            return;
        };
        let holds = self.layout.zoomed().is_none()
            && self.layout.view_slot(&DrawerView::Ask) == Some(back.slot)
            && self.layout.shown(back.slot) == Some(DrawerView::Ask)
            && self.layout.region().shown() == back.tab
            && self.drawn_slots() == back.drawn
            && skeleton(&self.layout.shape()) == back.skeleton;
        if !holds {
            self.zoom_return = None;
        }
    }

    /// The `Back to Ask` click: zoom ASK again and give it the keyboard.
    /// ASK keeps its turn, its scroll and its reader, and its own focus
    /// handle gives the keyboard to the part that had it last.
    pub(super) fn back_to_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(back) = self.zoom_return.take() else {
            return;
        };
        let leaf = Leaf::Slot(back.slot);
        // Focus first: a zoom whose leaf lacks the keyboard ends at the
        // next frame.
        self.layout.focus(Focus::Leaf(leaf));
        self.layout.zoom(Some(leaf));
        self.apply_focus(window, cx);
        cx.notify();
    }
}
